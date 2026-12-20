mod common;

use axum::http::StatusCode;
use common::Fixture;
use hopon::{
    domain::Clock,
    subscriptions::{self, LinkState},
};
use serde_json::json;

#[tokio::test]
async fn link_pages_inspect_state_without_mutating_consent_and_repeated_actions_are_safe() {
    let fixture = Fixture::new().await;
    fixture.signup("reader@example.com").await;
    let confirm = fixture.confirmation_token().await;
    let before: i64 = sqlx::query_scalar("SELECT total_changes()")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    let (status, html) = fixture
        .request("GET", &format!("/confirm?token={confirm}"), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.as_str().unwrap().contains("<form"));
    let after: i64 = sqlx::query_scalar("SELECT total_changes()")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(before, after);
    assert!(
        subscriptions::confirm(&fixture.pool, &confirm, fixture.clock.now())
            .await
            .unwrap()
    );
    let consumed_at = fixture.clock.now();
    fixture.clock.advance(10);
    let (_, html) = fixture
        .request("GET", &format!("/confirm?token={confirm}"), None)
        .await;
    assert!(
        html.as_str()
            .unwrap()
            .contains("Subscription already confirmed")
    );
    assert!(!html.as_str().unwrap().contains("<form"));
    let unsub = fixture.unsubscribe_token().await;
    let (a, b) = tokio::join!(
        subscriptions::unsubscribe(&fixture.pool, &unsub, fixture.clock.now()),
        subscriptions::unsubscribe(&fixture.pool, &unsub, fixture.clock.now())
    );
    assert_ne!(a.unwrap(), b.unwrap());
    let (status, html) = fixture
        .request("GET", &format!("/unsubscribe?token={unsub}"), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(html.as_str().unwrap().contains("Already unsubscribed"));
    assert!(!html.as_str().unwrap().contains("<form"));
    fixture.clock.advance(20);
    assert_eq!(
        fixture
            .request(
                "POST",
                "/v1/subscriptions/unsubscribe",
                Some(json!({"token":unsub}))
            )
            .await
            .0,
        StatusCode::OK
    );
    let times: (i64, i64) = sqlx::query_as("SELECT confirmed_at, unsubscribed_at FROM subscribers")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(times, (consumed_at, consumed_at + 10));
}

#[tokio::test]
async fn expired_unknown_wrong_purpose_and_revoked_links_show_no_form() {
    let fixture = Fixture::new().await;
    fixture.signup("reader@example.com").await;
    let confirm = fixture.confirmation_token().await;
    fixture.clock.advance(24 * 3600);
    for (path, heading) in [
        (format!("/confirm?token={confirm}"), "Link expired"),
        (format!("/unsubscribe?token={confirm}"), "Invalid link"),
        (format!("/confirm?token={}", "f".repeat(64)), "Invalid link"),
    ] {
        let (status, html) = fixture.request("GET", &path, None).await;
        assert_eq!(status, StatusCode::BAD_REQUEST);
        assert!(html.as_str().unwrap().contains(heading));
        assert!(!html.as_str().unwrap().contains("<form"));
    }
    assert_eq!(fixture.status().await, "pending");
    fixture.signup("reader@example.com").await;
    let new = fixture.confirmation_token().await;
    assert!(
        subscriptions::confirm(&fixture.pool, &new, fixture.clock.now())
            .await
            .unwrap()
    );
    assert_eq!(
        subscriptions::link_state(&fixture.pool, &confirm, true, fixture.clock.now())
            .await
            .unwrap(),
        LinkState::Invalid
    );
}

#[tokio::test]
async fn old_links_cannot_touch_a_new_lifecycle_even_with_identical_timestamps() {
    let mut config = common::config();
    config.resend_cooldown_seconds = 1;
    let fixture = Fixture::with_config(config).await;
    fixture.signup("reader@example.com").await;
    let first = fixture.confirmation_token().await;
    fixture.clock.advance(2);
    assert!(
        subscriptions::confirm(&fixture.pool, &first, fixture.clock.now())
            .await
            .unwrap()
    );
    let unsub = fixture.unsubscribe_token().await;
    let other = fixture.unsubscribe_token().await;
    assert!(
        subscriptions::unsubscribe(&fixture.pool, &unsub, fixture.clock.now())
            .await
            .unwrap()
    );
    fixture.signup("reader@example.com").await;
    let fresh = fixture.confirmation_token().await;
    assert!(
        subscriptions::confirm(&fixture.pool, &fresh, fixture.clock.now())
            .await
            .unwrap()
    );
    for (token, confirmation) in [(&first, true), (&unsub, false), (&other, false)] {
        assert_eq!(
            subscriptions::link_state(&fixture.pool, token, confirmation, fixture.clock.now())
                .await
                .unwrap(),
            LinkState::Invalid
        );
    }
    assert!(
        !subscriptions::unsubscribe(&fixture.pool, &unsub, fixture.clock.now())
            .await
            .unwrap()
    );
    assert!(
        !subscriptions::confirm(&fixture.pool, &first, fixture.clock.now())
            .await
            .unwrap()
    );
    assert_eq!(fixture.status().await, "subscribed");
}

#[tokio::test]
async fn migration_keeps_legacy_active_links_and_never_reuses_spent_links() {
    use sqlx::sqlite::{SqliteConnectOptions, SqlitePoolOptions};
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("legacy.sqlite");
    let pool = SqlitePoolOptions::new()
        .max_connections(1)
        .connect_with(
            SqliteConnectOptions::new()
                .filename(&path)
                .create_if_missing(true),
        )
        .await
        .unwrap();
    // Record the original migration with SQLx, then upgrade through the normal connector.
    let mut migrator = sqlx::migrate!("./migrations");
    migrator.migrations = std::borrow::Cow::Owned(
        migrator
            .migrations
            .iter()
            .filter(|m| m.version == 1)
            .cloned()
            .collect(),
    );
    migrator.run(&pool).await.unwrap();
    sqlx::query("INSERT INTO subscribers (email,email_key,status,requested_at,consent_version,email_window_started_at) VALUES ('legacy@example.com','legacy@example.com','pending',1,'v1',1)").execute(&pool).await.unwrap();
    let token = "a".repeat(64);
    sqlx::query("INSERT INTO subscription_tokens (subscriber_id,token_hash,purpose,consent_version,created_at,expires_at) VALUES (1,?,'confirm','v1',1,100)").bind(hopon::domain::token_hash(&token).unwrap()).execute(&pool).await.unwrap();
    let snapshot = directory.path().join("legacy-backup.sqlite");
    hopon::db::backup(&pool, &snapshot).await.unwrap();
    let report = hopon::db::verify_backup(&snapshot).await.unwrap();
    assert_eq!(report.source_schema_version, 1);
    assert_eq!(report.restored_schema_version, 2);
    pool.close().await;
    let pool = hopon::db::connect(&path).await.unwrap();
    assert_eq!(
        subscriptions::link_state(&pool, &token, true, 2)
            .await
            .unwrap(),
        LinkState::Valid
    );
    assert!(subscriptions::confirm(&pool, &token, 2).await.unwrap());
    assert!(!subscriptions::confirm(&pool, &token, 3).await.unwrap());
}
