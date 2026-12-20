use anyhow::{Context, Result};
use serde::Serialize;
use sqlx::{FromRow, SqlitePool};

use crate::{config::Config, db, domain::email_address};

#[derive(Debug, Serialize, FromRow)]
pub struct Status {
    pub generated_at: i64,
    pub pending_subscribers: i64,
    pub subscribed: i64,
    pub unsubscribed: i64,
    pub pending_emails: i64,
    pub due_emails: i64,
    pub failed_emails: i64,
    pub sent_emails: i64,
    pub cancelled_emails: i64,
    pub oldest_pending_created_at: Option<i64>,
    pub oldest_pending_age_seconds: Option<i64>,
}

pub async fn status(pool: &SqlitePool, now: i64) -> Result<Status> {
    let mut report: Status = sqlx::query_as("SELECT ? AS generated_at,
        (SELECT COUNT(*) FROM subscribers WHERE status = 'pending') AS pending_subscribers,
        (SELECT COUNT(*) FROM subscribers WHERE status = 'subscribed') AS subscribed,
        (SELECT COUNT(*) FROM subscribers WHERE status = 'unsubscribed') AS unsubscribed,
        (SELECT COUNT(*) FROM email_outbox WHERE status = 'pending') AS pending_emails,
        (SELECT COUNT(*) FROM email_outbox WHERE status = 'pending' AND next_attempt_at <= ? AND expires_at > ?) AS due_emails,
        (SELECT COUNT(*) FROM email_outbox WHERE status = 'failed') AS failed_emails,
        (SELECT COUNT(*) FROM email_outbox WHERE status = 'sent') AS sent_emails,
        (SELECT COUNT(*) FROM email_outbox WHERE status = 'cancelled') AS cancelled_emails,
        (SELECT MIN(created_at) FROM email_outbox WHERE status = 'pending') AS oldest_pending_created_at,
        NULL AS oldest_pending_age_seconds")
        .bind(now).bind(now).bind(now).fetch_one(pool).await?;
    report.oldest_pending_age_seconds = report
        .oldest_pending_created_at
        .map(|created| (now - created).max(0));
    Ok(report)
}

#[derive(Debug, Serialize, FromRow)]
pub struct Confirmation {
    pub created_at: i64,
    pub expires_at: Option<i64>,
    pub consumed_at: Option<i64>,
    pub revoked_at: Option<i64>,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Delivery {
    pub id: i64,
    pub status: String,
    pub attempts: i64,
    pub created_at: i64,
    pub expires_at: i64,
    pub next_attempt_at: i64,
}

#[derive(Debug, Serialize, FromRow)]
pub struct Subscriber {
    #[serde(skip)]
    id: i64,
    pub email: String,
    pub status: String,
    pub requested_at: i64,
    pub confirmed_at: Option<i64>,
    pub unsubscribed_at: Option<i64>,
    pub consent_version: String,
    pub last_email_at: Option<i64>,
    pub email_window_started_at: i64,
    pub email_count: i64,
}

#[derive(Debug, Serialize)]
pub struct Inspection {
    pub generated_at: i64,
    pub subscriber: Subscriber,
    pub address_resend_eligible_at: Option<i64>,
    pub can_request_email_now: bool,
    pub blocked_by: Vec<&'static str>,
    pub emails_in_current_address_window: i64,
    pub address_daily_limit: i64,
    pub instance_emails_in_last_hour: i64,
    pub instance_hourly_limit: i64,
    pub latest_confirmation: Option<Confirmation>,
    pub recent_deliveries: Vec<Delivery>,
}

pub async fn inspect_subscriber(
    pool: &SqlitePool,
    config: &Config,
    email: &str,
    now: i64,
) -> Result<Option<Inspection>> {
    let (_, key) = email_address(email).context("Invalid email address")?;
    let mut tx = pool.begin().await?;
    let subscriber: Option<Subscriber> = sqlx::query_as("SELECT id, email, status, requested_at, confirmed_at, unsubscribed_at, consent_version, last_email_at, email_window_started_at, email_count FROM subscribers WHERE email_key = ?")
        .bind(key).fetch_optional(&mut *tx).await?;
    let Some(subscriber) = subscriber else {
        return Ok(None);
    };
    let latest_confirmation = sqlx::query_as("SELECT created_at, expires_at, consumed_at, revoked_at FROM subscription_tokens WHERE subscriber_id = ? AND purpose = 'confirm' ORDER BY id DESC LIMIT 1")
        .bind(subscriber.id).fetch_optional(&mut *tx).await?;
    let recent_deliveries = sqlx::query_as("SELECT id, status, attempts, created_at, expires_at, next_attempt_at FROM email_outbox WHERE subscriber_id = ? ORDER BY id DESC LIMIT 20")
        .bind(subscriber.id).fetch_all(&mut *tx).await?;
    let instance_emails_in_last_hour: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM email_outbox WHERE created_at > ?")
            .bind(now - 3600)
            .fetch_one(&mut *tx)
            .await?;
    tx.commit().await?;
    let mut blocked_by = Vec::new();
    let mut eligible_at = now;
    if subscriber.status == "subscribed" {
        blocked_by.push("already_subscribed");
    }
    if let Some(last) = subscriber.last_email_at
        && last + config.resend_cooldown_seconds > now
    {
        eligible_at = eligible_at.max(last + config.resend_cooldown_seconds);
        blocked_by.push("resend_cooldown");
    }
    let count = if now < subscriber.email_window_started_at + 86400 {
        subscriber.email_count
    } else {
        0
    };
    if count >= config.email_limit_per_day {
        eligible_at = eligible_at.max(subscriber.email_window_started_at + 86400);
        blocked_by.push("address_daily_limit");
    }
    if instance_emails_in_last_hour >= config.global_email_limit_per_hour {
        blocked_by.push("instance_hourly_limit");
    }
    Ok(Some(Inspection {
        generated_at: now,
        address_resend_eligible_at: if subscriber.status == "subscribed" {
            None
        } else {
            Some(eligible_at)
        },
        can_request_email_now: blocked_by.is_empty(),
        blocked_by,
        emails_in_current_address_window: count,
        address_daily_limit: config.email_limit_per_day,
        instance_emails_in_last_hour,
        instance_hourly_limit: config.global_email_limit_per_hour,
        latest_confirmation,
        recent_deliveries,
        subscriber,
    }))
}

#[derive(Debug, Serialize)]
pub struct Deletion {
    pub email: String,
    pub found: bool,
    pub status: Option<String>,
    pub tokens: i64,
    pub pending_emails: i64,
    pub outbox_records: i64,
    pub executed: bool,
    pub deleted: bool,
}

/// Deletion waits for any SMTP send already in progress. Once it commits, no
/// queued email for this record can be selected by a cooperating delivery worker.
pub async fn delete_subscriber(
    pool: &SqlitePool,
    config: &Config,
    email: &str,
    execute: bool,
) -> Result<Deletion> {
    let (email, key) = email_address(email).context("Invalid email address")?;
    let _guard = if execute {
        Some(db::delivery_guard(&config.database_path).await?)
    } else {
        None
    };
    let mut tx = pool
        .begin_with(if execute { "BEGIN IMMEDIATE" } else { "BEGIN" })
        .await?;
    let found: Option<(i64, String)> =
        sqlx::query_as("SELECT id, status FROM subscribers WHERE email_key = ?")
            .bind(key)
            .fetch_optional(&mut *tx)
            .await?;
    let mut report = Deletion {
        email,
        found: found.is_some(),
        status: None,
        tokens: 0,
        pending_emails: 0,
        outbox_records: 0,
        executed: execute,
        deleted: false,
    };
    if let Some((id, status)) = found {
        report.status = Some(status);
        report.tokens =
            sqlx::query_scalar("SELECT COUNT(*) FROM subscription_tokens WHERE subscriber_id = ?")
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
        report.pending_emails = sqlx::query_scalar(
            "SELECT COUNT(*) FROM email_outbox WHERE subscriber_id = ? AND status = 'pending'",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        report.outbox_records =
            sqlx::query_scalar("SELECT COUNT(*) FROM email_outbox WHERE subscriber_id = ?")
                .bind(id)
                .fetch_one(&mut *tx)
                .await?;
        if execute {
            sqlx::query("DELETE FROM subscribers WHERE id = ?")
                .bind(id)
                .execute(&mut *tx)
                .await?;
            report.deleted = true;
        }
    }
    tx.commit().await?;
    Ok(report)
}
