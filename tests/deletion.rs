mod common;
use anyhow::Result;
use async_trait::async_trait;
use common::Fixture;
use hopon::{
    admin, db,
    domain::Clock,
    email::{self, Mailer, QueuedEmail},
    subscriptions,
};
use serde_json::Value;
use std::sync::Arc;
use tokio::sync::Notify;

fn cli(fixture: &Fixture, args: &[&str]) -> std::process::Command {
    let mut command = std::process::Command::new(env!("CARGO_BIN_EXE_hopon"));
    command
        .args([
            "--env-file",
            concat!(env!("CARGO_MANIFEST_DIR"), "/.env.example"),
        ])
        .args(args)
        .env("DATABASE_PATH", &fixture.config.database_path)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped());
    command
}

#[tokio::test]
async fn preview_is_default_and_execute_removes_only_the_selected_subscriber_and_related_data() {
    let fixture = Fixture::new().await;
    fixture.signup("Delete+News@example.com").await;
    let original = fixture.confirmation_token().await;
    fixture.signup("keep@example.com").await;
    let kept = fixture.confirmation_token().await;
    let output = cli(
        &fixture,
        &[
            "delete-subscriber",
            "--email",
            "delete+news@EXAMPLE.com",
            "--json",
        ],
    )
    .output()
    .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let preview: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(preview["executed"], false);
    assert_eq!(preview["deleted"], false);
    assert_eq!(preview["tokens"], 1);
    assert_eq!(preview["pending_emails"], 1);
    let report = admin::delete_subscriber(
        &fixture.pool,
        &fixture.config,
        "delete+news@example.com",
        true,
    )
    .await
    .unwrap();
    assert!(report.deleted);
    let counts:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT COUNT(*) FROM subscribers), (SELECT COUNT(*) FROM subscription_tokens), (SELECT COUNT(*) FROM email_outbox)").fetch_one(&fixture.pool).await.unwrap();
    assert_eq!(counts, (1, 1, 1));
    assert!(
        !subscriptions::confirm(&fixture.pool, &original, fixture.clock.now())
            .await
            .unwrap()
    );
    assert!(
        subscriptions::confirm(&fixture.pool, &kept, fixture.clock.now())
            .await
            .unwrap()
    );
    let report = admin::delete_subscriber(
        &fixture.pool,
        &fixture.config,
        "delete+news@example.com",
        true,
    )
    .await
    .unwrap();
    assert!(!report.found);
    assert!(!report.deleted);
    assert!(
        !cli(
            &fixture,
            &[
                "delete-subscriber",
                "--email",
                "keep@example.com",
                "--execute",
                "--dry-run"
            ]
        )
        .output()
        .unwrap()
        .status
        .success()
    );
    assert!(
        admin::inspect_subscriber(
            &fixture.pool,
            &fixture.config,
            "keep@example.com",
            fixture.clock.now()
        )
        .await
        .unwrap()
        .is_some()
    );
}

#[tokio::test]
async fn a_delete_failure_rolls_back_subscriber_tokens_and_outbox_together() {
    let fixture = Fixture::new().await;
    fixture.signup("reader@example.com").await;
    sqlx::query("CREATE TRIGGER block_deletion BEFORE DELETE ON email_outbox BEGIN SELECT RAISE(ABORT, 'test refusal'); END").execute(&fixture.pool).await.unwrap();
    assert!(
        admin::delete_subscriber(&fixture.pool, &fixture.config, "reader@example.com", true)
            .await
            .is_err()
    );
    let counts:(i64,i64,i64)=sqlx::query_as("SELECT (SELECT COUNT(*) FROM subscribers), (SELECT COUNT(*) FROM subscription_tokens), (SELECT COUNT(*) FROM email_outbox)").fetch_one(&fixture.pool).await.unwrap();
    assert_eq!(counts, (1, 1, 1));
}

#[derive(Clone)]
struct PausedMailer {
    entered: Arc<Notify>,
    release: Arc<Notify>,
}
#[async_trait]
impl Mailer for PausedMailer {
    async fn send(&self, _: &QueuedEmail) -> Result<()> {
        self.entered.notify_one();
        self.release.notified().await;
        Ok(())
    }
}

#[tokio::test]
async fn separate_cli_process_waits_for_in_flight_delivery_then_removes_the_remaining_queue() {
    let fixture = Fixture::new().await;
    fixture.signup("reader@example.com").await;
    fixture.clock.advance(301);
    fixture.signup("reader@example.com").await;
    let entered = Arc::new(Notify::new());
    let release = Arc::new(Notify::new());
    let mailer = PausedMailer {
        entered: entered.clone(),
        release: release.clone(),
    };
    let pool = fixture.pool.clone();
    let config = fixture.config.clone();
    let now = fixture.clock.now();
    let delivery_mailer = mailer.clone();
    let delivery = tokio::spawn(async move {
        email::deliver_one(&pool, &config, &delivery_mailer, now)
            .await
            .unwrap()
    });
    tokio::time::timeout(std::time::Duration::from_secs(3), entered.notified())
        .await
        .unwrap();
    let mut child = cli(
        &fixture,
        &[
            "delete-subscriber",
            "--email",
            "reader@example.com",
            "--execute",
            "--json",
        ],
    )
    .spawn()
    .unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(150)).await;
    assert!(
        child.try_wait().unwrap().is_none(),
        "Deletion must wait for the worker's cross-process lock"
    );
    release.notify_one();
    assert!(delivery.await.unwrap());
    let output = tokio::task::spawn_blocking(move || child.wait_with_output().unwrap())
        .await
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let report: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(report["deleted"], true);
    assert_eq!(report["pending_emails"], 1);
    let readonly = db::open_read_only(&fixture.config.database_path)
        .await
        .unwrap();
    assert_eq!(
        admin::status(&readonly, now).await.unwrap().pending_emails,
        0
    );
    assert!(
        !email::deliver_one(&fixture.pool, &fixture.config, &mailer, now)
            .await
            .unwrap()
    );
}
