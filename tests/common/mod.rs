#![allow(dead_code)]

use std::{
    collections::HashMap,
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicI64, Ordering},
    },
};

use async_trait::async_trait;
use axum::{
    Router,
    body::Body,
    http::{Request, StatusCode},
};
use hopon::{
    config::Config,
    db,
    domain::Clock,
    routes::{AppState, router},
    templates::Templates,
    turnstile::{TurnstileVerifier, VerificationError},
};
use http_body_util::BodyExt;
use serde_json::Value;
use sqlx::SqlitePool;
use tempfile::TempDir;
use tower::ServiceExt;

pub struct FakeClock(pub AtomicI64);
impl Clock for FakeClock {
    fn now(&self) -> i64 {
        self.0.load(Ordering::SeqCst)
    }
}
impl FakeClock {
    pub fn advance(&self, seconds: i64) {
        self.0.fetch_add(seconds, Ordering::SeqCst);
    }
}

pub struct FakeVerifier;
#[async_trait]
impl TurnstileVerifier for FakeVerifier {
    async fn verify(&self, token: &str, _: std::net::IpAddr) -> Result<(), VerificationError> {
        match token {
            "valid" => Ok(()),
            "unavailable" => Err(VerificationError::Unavailable),
            _ => Err(VerificationError::Rejected),
        }
    }
}

pub fn config() -> Config {
    let example = Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/.env.example"));
    let values = dotenvy::from_path_iter(example)
        .unwrap()
        .collect::<Result<HashMap<_, _>, _>>()
        .unwrap();
    Config::from_values(
        example,
        values,
        HashMap::from([
            // Exercise hostname and action checks even with a mock verifier.
            ("TURNSTILE_SECRET_KEY".into(), "test-secret-key".into()),
            ("IP_LIMIT_PER_MINUTE".into(), "1000".into()),
        ]),
    )
    .unwrap()
}

pub struct Fixture {
    pub app: Router,
    pub pool: SqlitePool,
    pub config: Config,
    pub clock: Arc<FakeClock>,
    pub _dir: TempDir,
}

impl Fixture {
    pub async fn new() -> Self {
        Self::with_config(config()).await
    }

    pub async fn with_config(mut config: Config) -> Self {
        let dir = tempfile::tempdir().unwrap();
        config.database_path = dir.path().join("test.sqlite");
        let pool = db::connect(&config.database_path).await.unwrap();
        let templates = Templates::load(&config).unwrap();
        let clock = Arc::new(FakeClock(AtomicI64::new(1_800_000_000)));
        let state = AppState::new(
            config.clone(),
            pool.clone(),
            templates,
            Arc::new(FakeVerifier),
            clock.clone(),
        );
        Self {
            app: router(state),
            pool,
            config,
            clock,
            _dir: dir,
        }
    }

    pub async fn request(
        &self,
        method: &str,
        path: &str,
        body: Option<Value>,
    ) -> (StatusCode, Value) {
        let mut builder = Request::builder().method(method).uri(path);
        if body.is_some() {
            builder = builder.header("content-type", "application/json");
        }
        let response = self
            .app
            .clone()
            .oneshot(
                builder
                    .body(Body::from(body.map(|b| b.to_string()).unwrap_or_default()))
                    .unwrap(),
            )
            .await
            .unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (
            status,
            serde_json::from_slice(&bytes)
                .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&bytes).into())),
        )
    }

    pub async fn signup(&self, email: &str) -> (StatusCode, Value) {
        self.request(
            "POST",
            "/v1/subscriptions",
            Some(serde_json::json!({"email": email, "turnstileToken": "valid"})),
        )
        .await
    }

    pub async fn confirmation_token(&self) -> String {
        let body: String =
            sqlx::query_scalar("SELECT text_body FROM email_outbox ORDER BY id DESC LIMIT 1")
                .fetch_one(&self.pool)
                .await
                .unwrap();
        let prefix = format!("{}confirm?", self.config.public_base_url);
        let url = body.lines().find(|line| line.starts_with(&prefix)).unwrap();
        url::Url::parse(url)
            .unwrap()
            .query_pairs()
            .find(|(key, _)| key == "token")
            .unwrap()
            .1
            .into()
    }

    pub async fn status(&self) -> String {
        sqlx::query_scalar("SELECT status FROM subscribers ORDER BY id LIMIT 1")
            .fetch_one(&self.pool)
            .await
            .unwrap()
    }

    pub async fn unsubscribe_token(&self) -> String {
        let mut bytes = Vec::new();
        hopon::subscriptions::export_csv(&self.pool, &self.config, self.clock.now(), &mut bytes)
            .await
            .unwrap();
        let mut csv = csv::Reader::from_reader(bytes.as_slice());
        let record = csv.records().next().unwrap().unwrap();
        url::Url::parse(&record[3])
            .unwrap()
            .query_pairs()
            .find(|(key, _)| key == "token")
            .unwrap()
            .1
            .into_owned()
    }
}
