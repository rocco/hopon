use anyhow::Result;
use sqlx::{FromRow, SqlitePool};

use crate::{
    config::Config,
    domain::{new_token, token_hash},
    templates::Templates,
};

#[derive(FromRow)]
struct Subscriber {
    id: i64,
    status: String,
    last_email_at: Option<i64>,
    email_window_started_at: i64,
    email_count: i64,
    lifecycle: i64,
}

pub enum SignupOutcome {
    Accepted,
    GlobalLimit,
}

pub async fn signup(
    pool: &SqlitePool,
    config: &Config,
    templates: &Templates,
    email: &str,
    email_key: &str,
    now: i64,
) -> Result<SignupOutcome> {
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    sqlx::query("INSERT INTO subscribers (email, email_key, status, requested_at, consent_version, email_window_started_at) VALUES (?, ?, 'pending', ?, ?, ?) ON CONFLICT(email_key) DO NOTHING")
        .bind(email).bind(email_key).bind(now).bind(&config.consent_version).bind(now).execute(&mut *tx).await?;
    // Check the instance quota before address-specific branches to keep its response
    // independent of whether this address is already subscribed or resend-limited.
    let recent: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM email_outbox WHERE created_at > ?")
        .bind(now - 3600)
        .fetch_one(&mut *tx)
        .await?;
    if recent >= config.global_email_limit_per_hour {
        tx.rollback().await?;
        return Ok(SignupOutcome::GlobalLimit);
    }
    let subscriber: Subscriber = sqlx::query_as("SELECT id, status, last_email_at, email_window_started_at, email_count, lifecycle FROM subscribers WHERE email_key = ?")
        .bind(email_key).fetch_one(&mut *tx).await?;
    let in_window = now < subscriber.email_window_started_at + 86400;
    if subscriber.status == "subscribed"
        || subscriber
            .last_email_at
            .is_some_and(|last| now < last + config.resend_cooldown_seconds)
        || (in_window && subscriber.email_count >= config.email_limit_per_day)
    {
        tx.commit().await?;
        return Ok(SignupOutcome::Accepted);
    }
    let token = new_token();
    let hash = token_hash(&token).expect("Generated token is valid");
    let expires = now + config.confirmation_ttl_hours * 3600;
    let token_id = sqlx::query("INSERT INTO subscription_tokens (subscriber_id, token_hash, purpose, consent_version, created_at, expires_at, lifecycle) VALUES (?, ?, 'confirm', ?, ?, ?, ?)")
        .bind(subscriber.id).bind(hash).bind(&config.consent_version).bind(now).bind(expires).bind(subscriber.lifecycle + 1).execute(&mut *tx).await?.last_insert_rowid();
    let mut link = config.public_base_url.join("confirm")?;
    link.query_pairs_mut().append_pair("token", &token);
    let rendered = templates.render(config, link.as_str())?;
    sqlx::query("INSERT INTO email_outbox (subscriber_id, token_id, recipient, subject, html_body, text_body, created_at, expires_at, next_attempt_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)")
        .bind(subscriber.id).bind(token_id).bind(email).bind(&config.confirmation_subject).bind(rendered.html).bind(rendered.text)
        .bind(now).bind(expires).bind(now).execute(&mut *tx).await?;
    sqlx::query("UPDATE subscribers SET email = ?, requested_at = ?, last_email_at = ?, email_window_started_at = ?, email_count = ? WHERE id = ?")
        .bind(email).bind(now).bind(now).bind(if in_window {subscriber.email_window_started_at} else {now})
        .bind(if in_window {subscriber.email_count + 1} else {1}).bind(subscriber.id).execute(&mut *tx).await?;
    tx.commit().await?;
    Ok(SignupOutcome::Accepted)
}

#[derive(FromRow)]
struct Confirmation {
    id: i64,
    subscriber_id: i64,
    consent_version: String,
    created_at: i64,
    lifecycle: i64,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LinkState {
    Valid,
    Expired,
    AlreadyConfirmed,
    AlreadyUnsubscribed,
    Invalid,
    Malformed,
}

#[derive(FromRow)]
struct Link {
    purpose: String,
    consumed_at: Option<i64>,
    revoked_at: Option<i64>,
    expires_at: Option<i64>,
    lifecycle: i64,
    subscriber_lifecycle: i64,
    status: String,
}

/// Read-only inspection. Possession of a matching bearer token is required;
/// no endpoint can look up public subscription state by email address.
pub async fn link_state(
    pool: &SqlitePool,
    token: &str,
    confirmation: bool,
    now: i64,
) -> Result<LinkState> {
    let Some(hash) = token_hash(token) else {
        return Ok(LinkState::Malformed);
    };
    let found: Option<Link> = sqlx::query_as("SELECT t.purpose, t.consumed_at, t.revoked_at, t.expires_at, t.lifecycle, s.lifecycle AS subscriber_lifecycle, s.status FROM subscription_tokens t JOIN subscribers s ON s.id = t.subscriber_id WHERE t.token_hash = ?")
        .bind(hash).fetch_optional(pool).await?;
    let Some(link) = found else {
        return Ok(LinkState::Invalid);
    };
    if link.purpose
        != if confirmation {
            "confirm"
        } else {
            "unsubscribe"
        }
        || link.revoked_at.is_some()
    {
        return Ok(LinkState::Invalid);
    }
    if link.consumed_at.is_some() {
        return Ok(if link.lifecycle != link.subscriber_lifecycle {
            LinkState::Invalid
        } else if confirmation && link.status == "subscribed" {
            LinkState::AlreadyConfirmed
        } else if !confirmation && link.status == "unsubscribed" {
            LinkState::AlreadyUnsubscribed
        } else {
            LinkState::Invalid
        });
    }
    let expected = link.subscriber_lifecycle + i64::from(confirmation);
    if link.lifecycle != expected || (!confirmation && link.status != "subscribed") {
        return Ok(LinkState::Invalid);
    }
    if link.expires_at.is_some_and(|expires| expires <= now) {
        return Ok(LinkState::Expired);
    }
    Ok(LinkState::Valid)
}

pub async fn confirm(pool: &SqlitePool, token: &str, now: i64) -> Result<bool> {
    let Some(hash) = token_hash(token) else {
        return Ok(false);
    };
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    // Consume first, in the same transaction as activation. Concurrent clicks have one winner.
    let found: Option<Confirmation> = sqlx::query_as("UPDATE subscription_tokens SET consumed_at = ? WHERE token_hash = ? AND purpose = 'confirm' AND consumed_at IS NULL AND revoked_at IS NULL AND expires_at > ? AND lifecycle = (SELECT lifecycle + 1 FROM subscribers WHERE id = subscriber_id) RETURNING id, subscriber_id, consent_version, created_at, lifecycle")
        .bind(now).bind(hash).bind(now).fetch_optional(&mut *tx).await?;
    let Some(found) = found else {
        tx.rollback().await?;
        return Ok(false);
    };
    sqlx::query("UPDATE subscribers SET status = 'subscribed', confirmed_at = ?, requested_at = ?, consent_version = ?, unsubscribed_at = NULL, lifecycle = ? WHERE id = ?")
        .bind(now).bind(found.created_at).bind(found.consent_version).bind(found.lifecycle).bind(found.subscriber_id).execute(&mut *tx).await?;
    // Revoke previous confirmation and unsubscribe links, including links from an earlier lifecycle.
    sqlx::query("UPDATE subscription_tokens SET revoked_at = ? WHERE subscriber_id = ? AND id != ? AND revoked_at IS NULL")
        .bind(now).bind(found.subscriber_id).bind(found.id).execute(&mut *tx).await?;
    cancel_mail(&mut tx, found.subscriber_id).await?;
    tx.commit().await?;
    Ok(true)
}

/// Let the HTML result explain a repeated click without reusing the token to
/// change consent. Links revoked by unsubscribe cannot report an active signup.
pub async fn confirmation_already_complete(pool: &SqlitePool, token: &str) -> Result<bool> {
    Ok(link_state(pool, token, true, 0).await? == LinkState::AlreadyConfirmed)
}

pub async fn unsubscribe(pool: &SqlitePool, token: &str, now: i64) -> Result<bool> {
    let Some(hash) = token_hash(token) else {
        return Ok(false);
    };
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let found: Option<(i64, i64)> = sqlx::query_as("UPDATE subscription_tokens SET consumed_at = ? WHERE token_hash = ? AND purpose = 'unsubscribe' AND consumed_at IS NULL AND revoked_at IS NULL AND lifecycle = (SELECT lifecycle FROM subscribers WHERE id = subscriber_id AND status = 'subscribed') RETURNING id, subscriber_id")
        .bind(now).bind(hash).fetch_optional(&mut *tx).await?;
    let Some((token_id, id)) = found else {
        tx.rollback().await?;
        return Ok(false);
    };
    sqlx::query("UPDATE subscribers SET status = 'unsubscribed', unsubscribed_at = ? WHERE id = ?")
        .bind(now)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE subscription_tokens SET revoked_at = ? WHERE subscriber_id = ? AND id != ? AND revoked_at IS NULL")
        .bind(now).bind(id).bind(token_id).execute(&mut *tx).await?;
    cancel_mail(&mut tx, id).await?;
    tx.commit().await?;
    Ok(true)
}

async fn cancel_mail(
    tx: &mut sqlx::Transaction<'_, sqlx::Sqlite>,
    subscriber_id: i64,
) -> Result<()> {
    sqlx::query("UPDATE email_outbox SET status = 'cancelled', recipient = NULL, subject = NULL, html_body = NULL, text_body = NULL WHERE subscriber_id = ? AND status = 'pending'")
        .bind(subscriber_id).execute(&mut **tx).await?;
    Ok(())
}

/// Each export issues unsubscribe links. Previous exports remain valid until the lifecycle changes.
pub async fn export_csv(
    pool: &SqlitePool,
    config: &Config,
    now: i64,
    writer: impl std::io::Write,
) -> Result<()> {
    let mut csv = csv::Writer::from_writer(writer);
    csv.write_record([
        "email",
        "confirmed_at",
        "consent_version",
        "unsubscribe_url",
    ])?;
    let mut tx = pool.begin_with("BEGIN IMMEDIATE").await?;
    let rows: Vec<(i64, String, i64, String, i64)> = sqlx::query_as("SELECT id, email, confirmed_at, consent_version, lifecycle FROM subscribers WHERE status = 'subscribed' ORDER BY id")
        .fetch_all(&mut *tx).await?;
    for (id, email, confirmed_at, consent_version, lifecycle) in rows {
        let token = new_token();
        sqlx::query("INSERT INTO subscription_tokens (subscriber_id, token_hash, purpose, consent_version, created_at, lifecycle) VALUES (?, ?, 'unsubscribe', '', ?, ?)")
            .bind(id).bind(token_hash(&token).expect("Generated token is valid")).bind(now).bind(lifecycle).execute(&mut *tx).await?;
        let mut link = config.public_base_url.join("unsubscribe")?;
        link.query_pairs_mut().append_pair("token", &token);
        csv.write_record([
            email,
            confirmed_at.to_string(),
            consent_version,
            link.to_string(),
        ])?;
    }
    tx.commit().await?;
    csv.flush()?;
    Ok(())
}
