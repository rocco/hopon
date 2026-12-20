mod common;

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use anyhow::Result;
use async_trait::async_trait;
use axum::{
    body::Body,
    http::{Request, StatusCode},
};
use common::Fixture;
use hopon::{
    domain::Clock,
    email::{self, Mailer, QueuedEmail},
    subscriptions,
};
use http_body_util::BodyExt;
use serde_json::json;
use tower::ServiceExt;

#[tokio::test]
async fn signup_requires_explicit_confirmation_and_tokens_are_single_use() {
    let fixture = Fixture::new().await;
    assert_eq!(
        fixture.signup("Alice+News@example.com").await.0,
        StatusCode::ACCEPTED
    );
    assert_eq!(fixture.status().await, "pending");
    let token = fixture.confirmation_token().await;
    let hash: String = sqlx::query_scalar("SELECT token_hash FROM subscription_tokens")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_ne!(hash, token);
    let (status, page) = fixture
        .request("GET", &format!("/confirm?token={token}"), None)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.as_str().unwrap().contains("method=\"post\""));
    assert_eq!(fixture.status().await, "pending");
    let body = Some(json!({"token": token}));
    assert_eq!(
        fixture
            .request("POST", "/v1/subscriptions/confirm", body.clone())
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(fixture.status().await, "subscribed");
    assert_eq!(
        fixture
            .request("POST", "/v1/subscriptions/confirm", body)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(
        fixture.signup("alice+news@EXAMPLE.com").await.0,
        StatusCode::ACCEPTED
    );
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM subscribers")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
}

#[tokio::test]
async fn expired_confirmation_does_not_activate_subscription() {
    let fixture = Fixture::new().await;
    fixture.signup("a@example.com").await;
    let token = fixture.confirmation_token().await;
    fixture.clock.advance(24 * 3600);
    assert_eq!(
        fixture
            .request(
                "POST",
                "/v1/subscriptions/confirm",
                Some(json!({"token": token}))
            )
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(fixture.status().await, "pending");
}

#[tokio::test]
async fn unconfirmed_link_still_works_after_twelve_hours() {
    let fixture = Fixture::new().await;
    assert_eq!(
        fixture.signup("overnight@example.com").await.0,
        StatusCode::ACCEPTED
    );
    let token = fixture.confirmation_token().await;
    fixture.clock.advance(12 * 3600);
    assert_eq!(
        fixture
            .request(
                "POST",
                "/v1/subscriptions/confirm",
                Some(json!({"token": token}))
            )
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(fixture.status().await, "subscribed");
}

#[tokio::test]
async fn pending_signup_resends_to_same_email_after_overnight_and_new_link_confirms() {
    let fixture = Fixture::new().await;
    let mailer = FakeMailer(Arc::new(AtomicBool::new(true)));
    let email = "overnight-resend@example.com";
    assert_eq!(fixture.signup(email).await.0, StatusCode::ACCEPTED);
    let original = fixture.confirmation_token().await;
    assert!(
        email::deliver_one(&fixture.pool, &fixture.config, &mailer, fixture.clock.now())
            .await
            .unwrap()
    );
    fixture.clock.advance(12 * 3600);
    assert_eq!(fixture.signup(email).await.0, StatusCode::ACCEPTED);
    let fresh = fixture.confirmation_token().await;
    assert_ne!(original, fresh);
    assert!(
        email::deliver_one(&fixture.pool, &fixture.config, &mailer, fixture.clock.now())
            .await
            .unwrap()
    );
    let sent: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM email_outbox WHERE status = 'sent'")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(sent, 2);
    assert_eq!(
        fixture
            .request(
                "POST",
                "/v1/subscriptions/confirm",
                Some(json!({"token": fresh}))
            )
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(fixture.status().await, "subscribed");
}

#[tokio::test]
async fn expired_signup_resends_to_same_email_and_delivers_a_working_fresh_link() {
    let fixture = Fixture::new().await;
    let mailer = FakeMailer(Arc::new(AtomicBool::new(true)));
    let email = "expired-resend@example.com";
    assert_eq!(fixture.signup(email).await.0, StatusCode::ACCEPTED);
    let expired = fixture.confirmation_token().await;
    assert!(
        email::deliver_one(&fixture.pool, &fixture.config, &mailer, fixture.clock.now())
            .await
            .unwrap()
    );
    fixture
        .clock
        .advance(fixture.config.confirmation_ttl_hours * 3600 + 1);
    assert_eq!(
        fixture
            .request(
                "POST",
                "/v1/subscriptions/confirm",
                Some(json!({"token": expired}))
            )
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(fixture.status().await, "pending");
    assert_eq!(fixture.signup(email).await.0, StatusCode::ACCEPTED);
    let fresh = fixture.confirmation_token().await;
    assert_ne!(expired, fresh);
    assert!(
        email::deliver_one(&fixture.pool, &fixture.config, &mailer, fixture.clock.now())
            .await
            .unwrap()
    );
    assert_eq!(
        fixture
            .request(
                "POST",
                "/v1/subscriptions/confirm",
                Some(json!({"token": fresh}))
            )
            .await
            .0,
        StatusCode::OK
    );
    let subscribers: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM subscribers")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(subscribers, 1);
    assert_eq!(fixture.status().await, "subscribed");
}

#[tokio::test]
async fn repeated_confirmation_next_morning_explains_active_subscription_and_does_not_resend() {
    let fixture = Fixture::new().await;
    let accepted = fixture.signup("already-confirmed@example.com").await;
    let token = fixture.confirmation_token().await;
    let mailer = FakeMailer(Arc::new(AtomicBool::new(true)));
    assert!(
        email::deliver_one(&fixture.pool, &fixture.config, &mailer, fixture.clock.now())
            .await
            .unwrap()
    );
    let confirmed_at = fixture.clock.now();
    for repeated in [false, true] {
        if repeated {
            fixture.clock.advance(7 * 3600);
        }
        let response = fixture
            .app
            .clone()
            .oneshot(
                Request::builder()
                    .method("POST")
                    .uri("/confirm")
                    .header("origin", "null")
                    .header("content-type", "application/x-www-form-urlencoded")
                    .body(Body::from(format!("token={token}")))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let html = response.into_body().collect().await.unwrap().to_bytes();
        let html = std::str::from_utf8(&html).unwrap();
        assert!(html.contains(if repeated {
            "Subscription already confirmed"
        } else {
            "Subscription confirmed"
        }));
        assert!(!html.contains("Invalid link"));
    }
    assert_eq!(fixture.status().await, "subscribed");
    let stored: i64 = sqlx::query_scalar("SELECT confirmed_at FROM subscribers")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(
        stored, confirmed_at,
        "Repeated clicks must not renew consent"
    );
    assert_eq!(
        fixture.signup("already-confirmed@example.com").await,
        accepted
    );
    assert!(
        !email::deliver_one(&fixture.pool, &fixture.config, &mailer, fixture.clock.now())
            .await
            .unwrap()
    );
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM email_outbox")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(
        count, 1,
        "Active subscribers must not receive another opt-in"
    );
}

#[tokio::test]
async fn html_routes_use_custom_page_templates_and_escape_site_names() {
    let mut config = common::config();
    let directory = tempfile::tempdir().unwrap();
    for entry in std::fs::read_dir(&config.page_template_dir).unwrap() {
        let entry = entry.unwrap();
        std::fs::copy(entry.path(), directory.path().join(entry.file_name())).unwrap();
    }
    config.page_template_dir = directory.path().to_owned();
    config.site_name = "<script>alert(1)</script>".into();
    let layout = directory.path().join("page.html");
    let custom = std::fs::read_to_string(&layout)
        .unwrap()
        .replace("<main>", "<main><p>Custom newsletter branding</p>");
    std::fs::write(&layout, custom).unwrap();
    let fixture = Fixture::with_config(config).await;
    // Templates are a validated startup snapshot. Editing them takes effect on restart.
    std::fs::write(&layout, "{{ invalid syntax").unwrap();
    fixture.signup("subscribed@example.com").await;
    let first = fixture.confirmation_token().await;
    assert!(
        subscriptions::confirm(&fixture.pool, &first, fixture.clock.now())
            .await
            .unwrap()
    );
    let unsubscribe = fixture.unsubscribe_token().await;
    fixture.signup("pending@example.com").await;
    let token = fixture.confirmation_token().await;
    for (path, expected, content) in [
        (
            format!("/confirm?token={token}"),
            StatusCode::OK,
            "action=\"/confirm\"",
        ),
        (
            format!("/unsubscribe?token={unsubscribe}"),
            StatusCode::OK,
            "action=\"/unsubscribe\"",
        ),
        (
            "/confirm?token=invalid".into(),
            StatusCode::BAD_REQUEST,
            "Please use the complete link from your email.",
        ),
    ] {
        let (status, body) = fixture.request("GET", &path, None).await;
        assert_eq!(status, expected);
        let html = body.as_str().unwrap();
        assert!(html.contains("Custom newsletter branding"));
        assert!(html.contains(content));
        assert!(html.contains("&lt;script&gt;"));
        assert!(!html.contains("<script>"));
        if status == StatusCode::OK {
            assert!(html.contains("method=\"post\""));
            let expected = if path.starts_with("/unsubscribe") {
                &unsubscribe
            } else {
                &token
            };
            assert!(html.contains(&format!("name=\"token\" value=\"{expected}\"")));
        }
    }
}

#[tokio::test]
async fn cooldown_is_generic_and_resends_do_not_invalidate_earlier_links() {
    let fixture = Fixture::new().await;
    let first = fixture.signup("a@example.com").await;
    let token = fixture.confirmation_token().await;
    assert_eq!(fixture.signup("a@example.com").await, first);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM email_outbox")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    fixture.clock.advance(301);
    fixture.signup("a@example.com").await;
    let newer = fixture.confirmation_token().await;
    assert_ne!(newer, token);
    assert!(
        subscriptions::confirm(&fixture.pool, &token, fixture.clock.now())
            .await
            .unwrap()
    );
    assert!(
        !subscriptions::confirm(&fixture.pool, &newer, fixture.clock.now())
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn unsubscribe_and_resubscribe_revoke_previous_lifecycle_links() {
    let fixture = Fixture::new().await;
    fixture.signup("a@example.com").await;
    let confirm = fixture.confirmation_token().await;
    assert!(
        subscriptions::confirm(&fixture.pool, &confirm, fixture.clock.now())
            .await
            .unwrap()
    );
    let mut csv = Vec::new();
    subscriptions::export_csv(
        &fixture.pool,
        &fixture.config,
        fixture.clock.now(),
        &mut csv,
    )
    .await
    .unwrap();
    let mut reader = csv::Reader::from_reader(csv.as_slice());
    let record = reader.records().next().unwrap().unwrap();
    let link = url::Url::parse(&record[3]).unwrap();
    let unsub = link
        .query_pairs()
        .find(|(key, _)| key == "token")
        .unwrap()
        .1
        .into_owned();
    assert_eq!(
        fixture
            .request("GET", &format!("/unsubscribe?token={unsub}"), None)
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(fixture.status().await, "subscribed");
    assert_eq!(
        fixture
            .request(
                "POST",
                "/v1/subscriptions/unsubscribe",
                Some(json!({"token": unsub}))
            )
            .await
            .0,
        StatusCode::OK
    );
    assert_eq!(fixture.status().await, "unsubscribed");
    assert!(
        !subscriptions::confirmation_already_complete(&fixture.pool, &confirm)
            .await
            .unwrap()
    );
    assert!(
        !subscriptions::confirm(&fixture.pool, &confirm, fixture.clock.now())
            .await
            .unwrap()
    );
    fixture.clock.advance(301);
    fixture.signup("a@example.com").await;
    assert_eq!(fixture.status().await, "unsubscribed");
    let old_link = fixture
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/confirm")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(format!("token={confirm}")))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(old_link.status(), StatusCode::BAD_REQUEST);
    assert_eq!(fixture.status().await, "unsubscribed");
    let new_confirm = fixture.confirmation_token().await;
    assert!(
        subscriptions::confirm(&fixture.pool, &new_confirm, fixture.clock.now())
            .await
            .unwrap()
    );
    assert!(
        !subscriptions::unsubscribe(&fixture.pool, &unsub, fixture.clock.now())
            .await
            .unwrap()
    );
    assert_eq!(fixture.status().await, "subscribed");
}

#[tokio::test]
async fn invalid_inputs_and_verification_failures_never_store_an_email() {
    let fixture = Fixture::new().await;
    for (email, token, expected) in [
        ("invalid", "valid", StatusCode::BAD_REQUEST),
        ("a@example.com", "invalid", StatusCode::BAD_REQUEST),
        ("a@example.com", "", StatusCode::BAD_REQUEST),
        (
            "a@example.com",
            "unavailable",
            StatusCode::SERVICE_UNAVAILABLE,
        ),
    ] {
        assert_eq!(
            fixture
                .request(
                    "POST",
                    "/v1/subscriptions",
                    Some(json!({"email": email, "turnstileToken": token}))
                )
                .await
                .0,
            expected
        );
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM subscribers")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
    assert_eq!(
        fixture
            .request(
                "POST",
                "/v1/subscriptions/confirm",
                Some(json!({"token": "bad"}))
            )
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn cors_restricts_websites_and_responses_do_not_cache_token_pages() {
    let fixture = Fixture::new().await;
    let origin = fixture.config.website_url.origin().ascii_serialization();
    let response = fixture
        .app
        .clone()
        .oneshot(
            Request::builder()
                .uri("/health/live")
                .header("origin", origin.as_str())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(
        response.headers()["access-control-allow-origin"],
        origin.as_str()
    );
    assert_eq!(response.headers()["cache-control"], "no-store");
    assert_eq!(response.headers()["referrer-policy"], "no-referrer");
    let response = fixture
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/subscriptions")
                .header("origin", "https://evil.example")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    assert!(
        !response
            .headers()
            .contains_key("access-control-allow-origin")
    );
}

#[tokio::test]
async fn no_referrer_form_posts_accept_browser_null_origin_but_signup_rejects_it() {
    let fixture = Fixture::new().await;
    fixture.signup("form@example.com").await;
    let token = fixture.confirmation_token().await;
    let response = fixture
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/confirm")
                .header("origin", "null")
                .header("content-type", "application/x-www-form-urlencoded")
                .body(Body::from(format!("token={token}")))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(fixture.status().await, "subscribed");
    let response = fixture
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/subscriptions")
                .header("origin", "null")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn concurrent_duplicate_requests_queue_only_one_email_and_confirm_once() {
    let fixture = Fixture::new().await;
    let (a, b) = tokio::join!(
        fixture.signup("a@example.com"),
        fixture.signup("A@example.com")
    );
    assert_eq!(a.0, StatusCode::ACCEPTED);
    assert_eq!(b.0, StatusCode::ACCEPTED);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM email_outbox")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(count, 1);
    let token = fixture.confirmation_token().await;
    let now = fixture.clock.now();
    let (a, b) = tokio::join!(
        subscriptions::confirm(&fixture.pool, &token, now),
        subscriptions::confirm(&fixture.pool, &token, now)
    );
    assert_ne!(a.unwrap(), b.unwrap());
}

struct FakeMailer(Arc<AtomicBool>);
#[async_trait]
impl Mailer for FakeMailer {
    async fn send(&self, _: &QueuedEmail) -> Result<()> {
        anyhow::ensure!(self.0.load(Ordering::SeqCst), "Unavailable");
        Ok(())
    }
}

#[tokio::test]
async fn failed_email_survives_restart_is_retried_and_payload_is_scrubbed() {
    let fixture = Fixture::new().await;
    fixture.signup("a@example.com").await;
    let mailer = FakeMailer(Arc::new(AtomicBool::new(false)));
    assert!(
        email::deliver_one(&fixture.pool, &fixture.config, &mailer, fixture.clock.now())
            .await
            .unwrap()
    );
    let (status, attempts): (String, i64) =
        sqlx::query_as("SELECT status, attempts FROM email_outbox")
            .fetch_one(&fixture.pool)
            .await
            .unwrap();
    assert_eq!((status, attempts), ("pending".into(), 1));
    assert!(
        !email::deliver_one(&fixture.pool, &fixture.config, &mailer, fixture.clock.now())
            .await
            .unwrap()
    );
    let reopened = hopon::db::connect(&fixture.config.database_path)
        .await
        .unwrap();
    fixture.clock.advance(61);
    mailer.0.store(true, Ordering::SeqCst);
    assert!(
        email::deliver_one(&reopened, &fixture.config, &mailer, fixture.clock.now())
            .await
            .unwrap()
    );
    let (status, payload): (String, Option<String>) =
        sqlx::query_as("SELECT status, text_body FROM email_outbox")
            .fetch_one(&reopened)
            .await
            .unwrap();
    assert_eq!(status, "sent");
    assert!(payload.is_none());
}

#[tokio::test]
async fn expiry_cleanup_removes_queued_payloads_and_abandoned_pending_signups() {
    let fixture = Fixture::new().await;
    fixture.signup("a@example.com").await;
    fixture.clock.advance(86401);
    email::cleanup(&fixture.pool, &fixture.config, fixture.clock.now())
        .await
        .unwrap();
    let payload: Option<String> = sqlx::query_scalar("SELECT html_body FROM email_outbox")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert!(payload.is_none());
    fixture.clock.advance(7 * 86400);
    email::cleanup(&fixture.pool, &fixture.config, fixture.clock.now())
        .await
        .unwrap();
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM subscribers")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[tokio::test]
async fn per_address_daily_limit_does_not_reveal_status() {
    let fixture = Fixture::new().await;
    let accepted = fixture.signup("a@example.com").await;
    for _ in 0..6 {
        fixture.clock.advance(301);
        assert_eq!(fixture.signup("a@example.com").await, accepted);
    }
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM email_outbox")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(count, 5);
}

#[tokio::test]
async fn global_quota_response_does_not_depend_on_subscription_status() {
    let mut config = common::config();
    config.global_email_limit_per_hour = 1;
    let fixture = Fixture::with_config(config).await;
    fixture.signup("subscribed@example.com").await;
    let token = fixture.confirmation_token().await;
    assert!(
        subscriptions::confirm(&fixture.pool, &token, fixture.clock.now())
            .await
            .unwrap()
    );
    let existing = fixture.signup("subscribed@example.com").await;
    let unknown = fixture.signup("unknown@example.com").await;
    assert_eq!(existing, unknown);
    assert_eq!(existing.0, StatusCode::SERVICE_UNAVAILABLE);
    let count: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM subscribers")
        .fetch_one(&fixture.pool)
        .await
        .unwrap();
    assert_eq!(
        count, 1,
        "A rejected signup must roll back its subscriber record"
    );
}

#[tokio::test]
async fn ip_request_limits_expire_and_reject_spoofed_forwarding_headers() {
    let mut config = common::config();
    config.ip_limit_per_minute = 1;
    let fixture = Fixture::with_config(config).await;
    assert_eq!(
        fixture.signup("a@example.com").await.0,
        StatusCode::ACCEPTED
    );
    let response = fixture
        .app
        .clone()
        .oneshot(
            Request::builder()
                .method("POST")
                .uri("/v1/subscriptions")
                .header("content-type", "application/json")
                .header("x-forwarded-for", "203.0.113.42")
                .body(Body::from(
                    json!({"email":"b@example.com","turnstileToken":"valid"}).to_string(),
                ))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(response.headers()["retry-after"], "60");
    fixture.clock.advance(61);
    assert_eq!(
        fixture.signup("b@example.com").await.0,
        StatusCode::ACCEPTED
    );
}

#[tokio::test]
async fn exhausted_mail_retries_are_visible_without_retaining_bearer_urls() {
    let fixture = Fixture::new().await;
    let mut config = fixture.config.clone();
    config.outbox_max_attempts = 1;
    fixture.signup("a@example.com").await;
    let mailer = FakeMailer(Arc::new(AtomicBool::new(false)));
    assert!(
        email::deliver_one(&fixture.pool, &config, &mailer, fixture.clock.now())
            .await
            .unwrap()
    );
    let (status, recipient, body): (String, Option<String>, Option<String>) =
        sqlx::query_as("SELECT status, recipient, text_body FROM email_outbox")
            .fetch_one(&fixture.pool)
            .await
            .unwrap();
    assert_eq!(status, "failed");
    assert!(recipient.is_none() && body.is_none());
    assert!(
        !email::deliver_one(&fixture.pool, &config, &mailer, fixture.clock.now())
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn live_backup_restores_a_separate_consistent_database_and_never_overwrites() {
    let fixture = Fixture::new().await;
    fixture.signup("backup@example.com").await;
    let token = fixture.confirmation_token().await;
    let destination = fixture._dir.path().join("backups/snapshot.sqlite");
    hopon::db::backup(&fixture.pool, &destination)
        .await
        .unwrap();
    assert!(
        subscriptions::confirm(&fixture.pool, &token, fixture.clock.now())
            .await
            .unwrap()
    );
    let restored = hopon::db::connect(&destination).await.unwrap();
    let status: String = sqlx::query_scalar("SELECT status FROM subscribers")
        .fetch_one(&restored)
        .await
        .unwrap();
    assert_eq!(status, "pending");
    assert_eq!(fixture.status().await, "subscribed");
    assert!(
        hopon::db::backup(&fixture.pool, &destination)
            .await
            .is_err()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&destination)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
    }
}

#[tokio::test]
async fn public_widget_configuration_exposes_only_the_site_key() {
    let fixture = Fixture::new().await;
    let (status, body) = fixture.request("GET", "/v1/widget-config", None).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        body,
        json!({"turnstileSiteKey": fixture.config.turnstile_site_key})
    );
}
