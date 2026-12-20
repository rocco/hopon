mod common;
use axum::http::StatusCode;
use common::Fixture;
use hopon::{admin, db, domain::Clock, subscriptions};
use serde_json::Value;

#[tokio::test]
async fn private_reports_explain_cooldowns_limits_expiry_and_delivery_failures_without_tokens() {
    let mut config = common::config();
    config.email_limit_per_day = 1;
    config.global_email_limit_per_hour = 1;
    let fixture = Fixture::with_config(config).await;
    assert_eq!(
        fixture.signup("Reader+News@example.com").await.0,
        StatusCode::ACCEPTED
    );
    let token = fixture.confirmation_token().await;
    let readonly = db::open_read_only(&fixture.config.database_path)
        .await
        .unwrap();
    let report = admin::inspect_subscriber(
        &readonly,
        &fixture.config,
        "reader+news@EXAMPLE.COM",
        fixture.clock.now(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(report.subscriber.status, "pending");
    assert!(!report.can_request_email_now);
    assert_eq!(
        report.blocked_by,
        vec![
            "resend_cooldown",
            "address_daily_limit",
            "instance_hourly_limit"
        ]
    );
    assert_eq!(
        report.address_resend_eligible_at,
        Some(fixture.clock.now() + 86400)
    );
    assert_eq!(
        report.latest_confirmation.as_ref().unwrap().expires_at,
        Some(fixture.clock.now() + 86400)
    );
    let encoded = serde_json::to_string(&report).unwrap();
    assert!(!encoded.contains(&token));
    assert!(!encoded.contains(&hopon::domain::token_hash(&token).unwrap()));
    assert!(!encoded.contains("text_body"));
    let status = admin::status(&readonly, fixture.clock.now()).await.unwrap();
    assert_eq!(status.pending_subscribers, 1);
    assert_eq!(status.due_emails, 1);
    fixture.clock.advance(86401);
    let report = admin::inspect_subscriber(
        &readonly,
        &fixture.config,
        "reader+news@example.com",
        fixture.clock.now(),
    )
    .await
    .unwrap()
    .unwrap();
    assert!(report.can_request_email_now);
    assert_eq!(report.emails_in_current_address_window, 0);
    assert!(report.latest_confirmation.unwrap().expires_at.unwrap() < fixture.clock.now());
    sqlx::query("UPDATE email_outbox SET status='failed',attempts=8,recipient=NULL,subject=NULL,html_body=NULL,text_body=NULL").execute(&fixture.pool).await.unwrap();
    let status = admin::status(&readonly, fixture.clock.now()).await.unwrap();
    assert_eq!(status.failed_emails, 1);
    assert_eq!(status.pending_emails, 0);
    assert_eq!(status.oldest_pending_age_seconds, None);
    assert!(
        admin::inspect_subscriber(
            &readonly,
            &fixture.config,
            "unknown@example.com",
            fixture.clock.now()
        )
        .await
        .unwrap()
        .is_none()
    );
}

#[tokio::test]
async fn diagnostics_cover_subscribed_and_unsubscribed_states_and_cli_is_read_only() {
    let fixture = Fixture::new().await;
    fixture.signup("reader@example.com").await;
    let token = fixture.confirmation_token().await;
    assert!(
        subscriptions::confirm(&fixture.pool, &token, fixture.clock.now())
            .await
            .unwrap()
    );
    let report = admin::inspect_subscriber(
        &fixture.pool,
        &fixture.config,
        "reader@example.com",
        fixture.clock.now(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(report.address_resend_eligible_at, None);
    assert!(report.blocked_by.contains(&"already_subscribed"));
    let unsub = fixture.unsubscribe_token().await;
    assert!(
        subscriptions::unsubscribe(&fixture.pool, &unsub, fixture.clock.now())
            .await
            .unwrap()
    );
    fixture.clock.advance(301);
    let report = admin::inspect_subscriber(
        &fixture.pool,
        &fixture.config,
        "reader@example.com",
        fixture.clock.now(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(report.subscriber.status, "unsubscribed");
    assert!(report.can_request_email_now);
    let run = |args: &[&str], database: &std::path::Path| {
        std::process::Command::new(env!("CARGO_BIN_EXE_hopon"))
            .args([
                "--env-file",
                concat!(env!("CARGO_MANIFEST_DIR"), "/.env.example"),
            ])
            .args(args)
            .env("DATABASE_PATH", database)
            .env("PAGE_TEMPLATE_DIR", "/nonexistent/templates")
            .output()
            .unwrap()
    };
    let output = run(&["status", "--json"], &fixture.config.database_path);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["unsubscribed"], 1);
    let output = run(
        &[
            "inspect-subscriber",
            "--email",
            "reader@example.com",
            "--json",
        ],
        &fixture.config.database_path,
    );
    assert!(output.status.success());
    let value: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(value["details"]["subscriber"]["status"], "unsubscribed");
    let missing = fixture._dir.path().join("must-not-be-created.sqlite");
    assert!(!run(&["status", "--json"], &missing).status.success());
    assert!(!missing.exists());
}
