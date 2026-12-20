mod common;

use axum::{Json, Router, routing::post};
use hopon::turnstile::{CloudflareVerifier, TurnstileVerifier, VerificationError};
use serde_json::json;

#[tokio::test]
async fn provider_adapter_requires_success_hostname_and_action() {
    for (payload, expected) in [
        (
            json!({"success":true,"hostname":"localhost","action":"newsletter_signup"}),
            Ok(()),
        ),
        (json!({"success":false}), Err(VerificationError::Rejected)),
        (
            json!({"success":true,"hostname":"evil.example","action":"newsletter_signup"}),
            Err(VerificationError::Rejected),
        ),
        (
            json!({"success":true,"hostname":"localhost","action":"login"}),
            Err(VerificationError::Rejected),
        ),
        (json!({"success":true}), Err(VerificationError::Rejected)),
    ] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let app = Router::new().route(
            "/verify",
            post(move || {
                let value = payload.clone();
                async move { Json(value) }
            }),
        );
        let server = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        let mut config = common::config();
        config.turnstile_verify_url = format!("http://{address}/verify").parse().unwrap();
        let verifier = CloudflareVerifier::new(config).unwrap();
        assert_eq!(
            verifier
                .verify("test-token", "127.0.0.1".parse().unwrap())
                .await,
            expected
        );
        server.abort();
    }
}
