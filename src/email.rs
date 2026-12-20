use std::time::Duration;

use anyhow::{Result, anyhow};
use async_trait::async_trait;
use lettre::{
    AsyncSmtpTransport, AsyncTransport, Message, Tokio1Executor, message::MultiPart,
    transport::smtp::authentication::Credentials,
};
use sqlx::{FromRow, SqlitePool};

use crate::config::Config;

#[derive(FromRow)]
pub struct QueuedEmail {
    pub id: i64,
    pub recipient: String,
    pub subject: String,
    pub html_body: String,
    pub text_body: String,
    pub attempts: i64,
}

#[async_trait]
pub trait Mailer: Send + Sync {
    async fn send(&self, email: &QueuedEmail) -> Result<()>;
}

pub struct SmtpMailer {
    transport: AsyncSmtpTransport<Tokio1Executor>,
    config: Config,
}

impl SmtpMailer {
    pub fn new(config: Config) -> Result<Self> {
        let builder = match config.smtp_security.as_str() {
            "tls" => AsyncSmtpTransport::<Tokio1Executor>::relay(&config.smtp_host)?,
            "starttls" => AsyncSmtpTransport::<Tokio1Executor>::starttls_relay(&config.smtp_host)?,
            _ => AsyncSmtpTransport::<Tokio1Executor>::builder_dangerous(&config.smtp_host),
        };
        let mut builder = builder
            .port(config.smtp_port)
            .timeout(Some(Duration::from_secs(15)));
        if !config.smtp_username.is_empty() {
            builder = builder.credentials(Credentials::new(
                config.smtp_username.clone(),
                config.smtp_password.clone(),
            ));
        }
        Ok(Self {
            transport: builder.build(),
            config,
        })
    }
}

#[async_trait]
impl Mailer for SmtpMailer {
    async fn send(&self, email: &QueuedEmail) -> Result<()> {
        let message = Message::builder()
            .from(self.config.email_from.clone())
            .reply_to(self.config.email_reply_to.clone())
            .to(email.recipient.parse()?)
            .subject(&email.subject)
            .multipart(MultiPart::alternative_plain_html(
                email.text_body.clone(),
                email.html_body.clone(),
            ))?;
        self.transport
            .send(message)
            .await
            .map_err(|_| anyhow!("SMTP delivery failed"))?;
        Ok(())
    }
}

/// Single worker per application instance. Durable rows are retried after a restart.
/// SMTP cannot guarantee exactly-once delivery; a retry may send the same link twice.
pub async fn deliver_one(
    pool: &SqlitePool,
    config: &Config,
    mailer: &dyn Mailer,
    now: i64,
) -> Result<bool> {
    let _delivery_guard = crate::db::delivery_guard(&config.database_path).await?;
    let email: Option<QueuedEmail> = sqlx::query_as("SELECT id, recipient, subject, html_body, text_body, attempts FROM email_outbox WHERE status = 'pending' AND next_attempt_at <= ? AND expires_at > ? ORDER BY id LIMIT 1")
        .bind(now).bind(now).fetch_optional(pool).await?;
    let Some(email) = email else {
        return Ok(false);
    };
    if mailer.send(&email).await.is_ok() {
        sqlx::query("UPDATE email_outbox SET status = 'sent', attempts = attempts + 1, recipient = NULL, subject = NULL, html_body = NULL, text_body = NULL WHERE id = ? AND status = 'pending'")
            .bind(email.id).execute(pool).await?;
        tracing::info!(outbox_id = email.id, "Confirmation email sent");
    } else {
        let attempts = email.attempts + 1;
        if attempts >= config.outbox_max_attempts {
            sqlx::query("UPDATE email_outbox SET status = 'failed', attempts = ?, recipient = NULL, subject = NULL, html_body = NULL, text_body = NULL WHERE id = ? AND status = 'pending'")
                .bind(attempts).bind(email.id).execute(pool).await?;
            tracing::error!(outbox_id = email.id, "Confirmation email exhausted retries");
        } else {
            let delay = (30_i64 * 2_i64.pow(attempts.min(7) as u32)).min(3600);
            sqlx::query("UPDATE email_outbox SET attempts = ?, next_attempt_at = ? WHERE id = ? AND status = 'pending'")
                .bind(attempts).bind(now + delay).bind(email.id).execute(pool).await?;
            tracing::warn!(
                outbox_id = email.id,
                attempts,
                "Confirmation email scheduled for retry"
            );
        }
    }
    Ok(true)
}

pub async fn cleanup(pool: &SqlitePool, config: &Config, now: i64) -> Result<()> {
    sqlx::query("UPDATE email_outbox SET status = 'cancelled', recipient = NULL, subject = NULL, html_body = NULL, text_body = NULL WHERE status = 'pending' AND expires_at <= ?")
        .bind(now).execute(pool).await?;
    sqlx::query("DELETE FROM subscribers WHERE status = 'pending' AND requested_at < ?")
        .bind(now - config.pending_retention_days * 86400)
        .execute(pool)
        .await?;
    sqlx::query("DELETE FROM subscription_tokens WHERE purpose = 'confirm' AND expires_at < ? AND (consumed_at IS NULL OR revoked_at IS NOT NULL)")
        .bind(now - 86400)
        .execute(pool)
        .await?;
    // Keep metadata for at least an hour, since it implements the global sending limit.
    sqlx::query("DELETE FROM email_outbox WHERE status != 'pending' AND created_at < ?")
        .bind(now - 7 * 86400)
        .execute(pool)
        .await?;
    Ok(())
}
