use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::Instant,
};

use axum::{
    Form, Json, Router,
    extract::{
        ConnectInfo, DefaultBodyLimit, FromRequestParts, MatchedPath, Query, Request, State,
        rejection::{FormRejection, JsonRejection},
    },
    http::{HeaderMap, HeaderValue, Method, StatusCode, header, request::Parts},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde::Deserialize;
use serde_json::json;
use sqlx::SqlitePool;
use tower_http::cors::CorsLayer;

use crate::{
    config::Config,
    domain::{Clock, email_address},
    subscriptions::{self, LinkState, SignupOutcome},
    templates::{Page, Templates},
    turnstile::{TurnstileVerifier, VerificationError},
};

#[derive(Clone)]
pub struct AppState {
    pub config: Arc<Config>,
    pub pool: SqlitePool,
    pub templates: Arc<Templates>,
    pub verifier: Arc<dyn TurnstileVerifier>,
    pub clock: Arc<dyn Clock>,
    limiter: Arc<Mutex<HashMap<IpAddr, (i64, u32)>>>,
}

impl AppState {
    pub fn new(
        config: Config,
        pool: SqlitePool,
        templates: Templates,
        verifier: Arc<dyn TurnstileVerifier>,
        clock: Arc<dyn Clock>,
    ) -> Self {
        Self {
            config: Arc::new(config),
            pool,
            templates: Arc::new(templates),
            verifier,
            clock,
            limiter: Arc::default(),
        }
    }

    fn allow_request(&self, ip: IpAddr) -> bool {
        let minute = self.clock.now() / 60;
        let mut buckets = self.limiter.lock().expect("Rate limiter poisoned");
        buckets.retain(|_, (window, _)| *window == minute);
        if buckets.len() >= 10_000 && !buckets.contains_key(&ip) {
            return false;
        }
        let bucket = buckets.entry(ip).or_insert((minute, 0));
        bucket.1 = bucket.1.saturating_add(1);
        bucket.1 <= self.config.ip_limit_per_minute
    }
}

pub fn router(state: AppState) -> Router {
    let origins = state
        .config
        .allowed_origins
        .iter()
        .map(|s| s.parse::<HeaderValue>().expect("Validated origin"))
        .collect::<Vec<_>>();
    Router::new()
        .route(
            "/health/live",
            get(|| async { Json(json!({"status": "ok"})) }),
        )
        .route("/health/ready", get(ready))
        .route("/v1/widget-config", get(widget_config))
        .route("/v1/subscriptions", post(signup))
        .route("/v1/subscriptions/confirm", post(confirm_json))
        .route("/v1/subscriptions/unsubscribe", post(unsubscribe_json))
        .route("/confirm", get(confirm_page).post(confirm_form))
        .route("/unsubscribe", get(unsubscribe_page).post(unsubscribe_form))
        .fallback(|| async { api_error(StatusCode::NOT_FOUND, "not_found", "Not found.") })
        .layer(DefaultBodyLimit::max(8192))
        .layer(middleware::from_fn_with_state(state.clone(), guard))
        .layer(
            CorsLayer::new()
                .allow_origin(origins)
                .allow_methods([Method::GET, Method::POST])
                .allow_headers([header::CONTENT_TYPE]),
        )
        .layer(middleware::from_fn(response_headers))
        .with_state(state)
}

// Explicit allowlist. Never serialize the instance configuration.
async fn widget_config(State(state): State<AppState>) -> Json<serde_json::Value> {
    Json(json!({"turnstileSiteKey": state.config.turnstile_site_key}))
}

async fn guard(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let started = Instant::now();
    let method = request.method().clone();
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(|p| p.as_str().to_owned())
        .unwrap_or_else(|| "unmatched".into());
    if method == Method::POST {
        if let Some(origin) = request.headers().get(header::ORIGIN) {
            let valid = origin.to_str().is_ok_and(|origin| {
                // Browsers send a null Origin on navigation POSTs under no-referrer.
                // Only these HTML forms allow it; each still requires its secret bearer token.
                (origin == "null" && matches!(route.as_str(), "/confirm" | "/unsubscribe"))
                    || state.config.allowed_origins.iter().any(|s| s == origin)
                    || origin == state.config.public_base_url.origin().ascii_serialization()
            });
            if !valid {
                return api_error(
                    StatusCode::FORBIDDEN,
                    "origin_not_allowed",
                    "This website is not allowed to submit this form.",
                );
            }
        }
        let peer = request
            .extensions()
            .get::<ConnectInfo<SocketAddr>>()
            .map(|info| info.0.ip())
            .unwrap_or(IpAddr::from([127, 0, 0, 1]));
        let ip = client_ip(&state.config, request.headers(), peer);
        if !state.allow_request(ip) {
            let mut response = api_error(
                StatusCode::TOO_MANY_REQUESTS,
                "rate_limited",
                "Please wait a minute before trying again.",
            );
            response
                .headers_mut()
                .insert(header::RETRY_AFTER, HeaderValue::from_static("60"));
            return response;
        }
    }
    let response = next.run(request).await;
    // Never record request URIs, query strings, headers, tokens, or email addresses.
    tracing::info!(%method, route, status = response.status().as_u16(), elapsed_ms = started.elapsed().as_millis() as u64, "HTTP request");
    response
}

pub fn client_ip(config: &Config, headers: &HeaderMap, peer: IpAddr) -> IpAddr {
    if !config.trusted_proxy_ips.contains(&peer) {
        return peer;
    }
    let Some(value) = headers
        .get(&config.client_ip_header)
        .and_then(|value| value.to_str().ok())
    else {
        return peer;
    };
    // Only accept a single IP. Configure the trusted proxy to overwrite, not append, this header.
    value.trim().parse().unwrap_or(peer)
}

async fn response_headers(request: Request, next: Next) -> Response {
    let mut response =
        match tokio::time::timeout(std::time::Duration::from_secs(20), next.run(request)).await {
            Ok(response) => response,
            Err(_) => api_error(
                StatusCode::REQUEST_TIMEOUT,
                "request_timeout",
                "The request timed out. Please try again.",
            ),
        };
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert("referrer-policy", HeaderValue::from_static("no-referrer"));
    headers.insert(
        "x-content-type-options",
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        "content-security-policy",
        HeaderValue::from_static(
            "default-src 'none'; form-action 'self'; base-uri 'none'; frame-ancestors 'none'",
        ),
    );
    response
}

async fn ready(State(state): State<AppState>) -> Response {
    match sqlx::query_scalar::<_, i64>("SELECT 1")
        .fetch_one(&state.pool)
        .await
    {
        Ok(_) => Json(json!({"status": "ready"})).into_response(),
        Err(_) => api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "unavailable",
            "Service temporarily unavailable.",
        ),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Signup {
    email: String,
    turnstile_token: String,
}

struct ClientIp(IpAddr);

impl FromRequestParts<AppState> for ClientIp {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(
        parts: &mut Parts,
        state: &AppState,
    ) -> Result<Self, Self::Rejection> {
        let peer = parts
            .extensions
            .get::<ConnectInfo<SocketAddr>>()
            .map(|value| value.0.ip())
            .unwrap_or(IpAddr::from([127, 0, 0, 1]));
        Ok(Self(client_ip(&state.config, &parts.headers, peer)))
    }
}

async fn signup(
    State(state): State<AppState>,
    ClientIp(ip): ClientIp,
    body: Result<Json<Signup>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = body else {
        return bad_input();
    };
    let Ok((email, email_key)) = email_address(&body.email) else {
        return api_error(
            StatusCode::BAD_REQUEST,
            "invalid_email",
            "Please enter a valid email address.",
        );
    };
    if body.turnstile_token.is_empty() || body.turnstile_token.len() > 2048 {
        return api_error(
            StatusCode::BAD_REQUEST,
            "verification_failed",
            "Please complete the verification and try again.",
        );
    }
    match state.verifier.verify(&body.turnstile_token, ip).await {
        Err(VerificationError::Rejected) => {
            return api_error(
                StatusCode::BAD_REQUEST,
                "verification_failed",
                "Please complete the verification and try again.",
            );
        }
        Err(VerificationError::Unavailable) => {
            return api_error(
                StatusCode::SERVICE_UNAVAILABLE,
                "verification_unavailable",
                "Verification is temporarily unavailable. Please try again.",
            );
        }
        Ok(()) => {}
    }
    match subscriptions::signup(
        &state.pool,
        &state.config,
        &state.templates,
        &email,
        &email_key,
        state.clock.now(),
    )
    .await
    {
        Ok(SignupOutcome::Accepted) => (
            StatusCode::ACCEPTED,
            Json(json!({"message": "If confirmation is needed, you’ll receive an email shortly."})),
        )
            .into_response(),
        Ok(SignupOutcome::GlobalLimit) => api_error(
            StatusCode::SERVICE_UNAVAILABLE,
            "temporarily_unavailable",
            "Signups are temporarily unavailable. Please try again later.",
        ),
        Err(_) => internal_error(),
    }
}

#[derive(Deserialize)]
struct Token {
    token: String,
}

async fn confirm_json(
    State(state): State<AppState>,
    body: Result<Json<Token>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = body else {
        return bad_input();
    };
    action_json(&state, &body.token, true).await
}

async fn unsubscribe_json(
    State(state): State<AppState>,
    body: Result<Json<Token>, JsonRejection>,
) -> Response {
    let Ok(Json(body)) = body else {
        return bad_input();
    };
    action_json(&state, &body.token, false).await
}

async fn perform(state: &AppState, token: &str, confirmation: bool) -> anyhow::Result<bool> {
    if confirmation {
        subscriptions::confirm(&state.pool, token, state.clock.now()).await
    } else {
        subscriptions::unsubscribe(&state.pool, token, state.clock.now()).await
    }
}

async fn action_json(state: &AppState, token: &str, confirmation: bool) -> Response {
    match perform(state, token, confirmation).await {
        Ok(true) => Json(json!({"message": if confirmation {"Your subscription is confirmed."} else {"You have been unsubscribed."}})).into_response(),
        Ok(false) => match subscriptions::link_state(&state.pool, token, confirmation, state.clock.now()).await {
            Ok(LinkState::AlreadyConfirmed) => Json(json!({"message": "Your subscription is already confirmed."})).into_response(),
            Ok(LinkState::AlreadyUnsubscribed) => Json(json!({"message": "You are already unsubscribed."})).into_response(),
            Ok(LinkState::Expired) => api_error(StatusCode::BAD_REQUEST, "expired_token", "This link has expired. Please request a new confirmation."),
            Ok(_) => api_error(StatusCode::BAD_REQUEST, "invalid_token", "This link is invalid or has been revoked."),
            Err(_) => internal_error(),
        },
        Err(_) => internal_error(),
    }
}

async fn confirm_page(
    State(state): State<AppState>,
    query: Result<Query<Token>, axum::extract::rejection::QueryRejection>,
) -> Response {
    action_page(&state, query, true).await
}

async fn unsubscribe_page(
    State(state): State<AppState>,
    query: Result<Query<Token>, axum::extract::rejection::QueryRejection>,
) -> Response {
    action_page(&state, query, false).await
}

async fn action_page(
    state: &AppState,
    query: Result<Query<Token>, axum::extract::rejection::QueryRejection>,
    confirmation: bool,
) -> Response {
    let Ok(Query(query)) = query else {
        return page(state, StatusCode::BAD_REQUEST, Page::MalformedLink, None);
    };
    match subscriptions::link_state(&state.pool, &query.token, confirmation, state.clock.now())
        .await
    {
        Ok(status) => link_page(state, status, confirmation, &query.token),
        Err(_) => internal_error(),
    }
}

fn link_page(state: &AppState, status: LinkState, confirmation: bool, token: &str) -> Response {
    let (status, template, form_token) = match status {
        LinkState::Valid => (
            StatusCode::OK,
            if confirmation {
                Page::Confirm
            } else {
                Page::Unsubscribe
            },
            Some(token),
        ),
        LinkState::AlreadyConfirmed => (StatusCode::OK, Page::AlreadyConfirmed, None),
        LinkState::AlreadyUnsubscribed => (StatusCode::OK, Page::AlreadyUnsubscribed, None),
        LinkState::Expired => (StatusCode::BAD_REQUEST, Page::ExpiredLink, None),
        LinkState::Malformed => (StatusCode::BAD_REQUEST, Page::MalformedLink, None),
        LinkState::Invalid => (StatusCode::BAD_REQUEST, Page::InvalidLink, None),
    };
    page(state, status, template, form_token)
}

async fn confirm_form(
    State(state): State<AppState>,
    body: Result<Form<Token>, FormRejection>,
) -> Response {
    let Ok(Form(body)) = body else {
        return bad_input();
    };
    action_form(&state, &body.token, true).await
}

async fn unsubscribe_form(
    State(state): State<AppState>,
    body: Result<Form<Token>, FormRejection>,
) -> Response {
    let Ok(Form(body)) = body else {
        return bad_input();
    };
    action_form(&state, &body.token, false).await
}

async fn action_form(state: &AppState, token: &str, confirmation: bool) -> Response {
    match perform(state, token, confirmation).await {
        Ok(true) => page(
            state,
            StatusCode::OK,
            if confirmation {
                Page::Confirmed
            } else {
                Page::Unsubscribed
            },
            None,
        ),
        Ok(false) => {
            match subscriptions::link_state(&state.pool, token, confirmation, state.clock.now())
                .await
            {
                Ok(status) => link_page(state, status, confirmation, token),
                Err(_) => internal_error(),
            }
        }
        Err(_) => internal_error(),
    }
}

fn page(state: &AppState, status: StatusCode, page: Page, token: Option<&str>) -> Response {
    match state.templates.render_page(&state.config, page, token) {
        Ok(html) => (status, Html(html)).into_response(),
        Err(_) => internal_error(),
    }
}

fn api_error(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(json!({"error": {"code": code, "message": message}})),
    )
        .into_response()
}

fn bad_input() -> Response {
    api_error(
        StatusCode::BAD_REQUEST,
        "invalid_request",
        "Please check the request format and size.",
    )
}

fn internal_error() -> Response {
    tracing::error!("Request failed due to an internal error");
    api_error(
        StatusCode::INTERNAL_SERVER_ERROR,
        "internal_error",
        "Something went wrong. Please try again.",
    )
}
