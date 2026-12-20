use std::{
    collections::HashMap,
    net::{IpAddr, SocketAddr},
    path::{Path, PathBuf},
    str::FromStr,
};

use anyhow::{Context, Result, bail, ensure};
use lettre::message::Mailbox;
use url::Url;

pub const TEST_SECRET: &str = "1x0000000000000000000000000000000AA";
const VERIFY_URL: &str = "https://challenges.cloudflare.com/turnstile/v0/siteverify";

#[derive(Clone)]
pub struct Config {
    pub production: bool,
    pub listen_addr: SocketAddr,
    pub public_base_url: Url,
    pub database_path: PathBuf,
    pub site_name: String,
    pub website_url: Url,
    pub allowed_origins: Vec<String>,
    pub turnstile_hostnames: Vec<String>,
    pub turnstile_site_key: String,
    pub turnstile_secret_key: String,
    pub turnstile_verify_url: Url,
    pub smtp_host: String,
    pub smtp_port: u16,
    pub smtp_security: String,
    pub smtp_username: String,
    pub smtp_password: String,
    pub email_from: Mailbox,
    pub email_reply_to: Mailbox,
    pub confirmation_subject: String,
    pub template_html: PathBuf,
    pub template_text: PathBuf,
    pub page_template_dir: PathBuf,
    pub confirmation_ttl_hours: i64,
    pub resend_cooldown_seconds: i64,
    pub email_limit_per_day: i64,
    pub global_email_limit_per_hour: i64,
    pub ip_limit_per_minute: u32,
    pub consent_version: String,
    pub pending_retention_days: i64,
    pub outbox_poll_seconds: u64,
    pub outbox_max_attempts: i64,
    pub client_ip_header: String,
    pub trusted_proxy_ips: Vec<IpAddr>,
    pub log_filter: String,
}

impl Config {
    /// Parse without modifying process-global environment (also safe in parallel tests).
    pub fn load(path: &Path) -> Result<Self> {
        let values = if path.exists() {
            dotenvy::from_path_iter(path)
                .context("Cannot read environment file")?
                .collect::<std::result::Result<HashMap<_, _>, _>>()
                // dotenvy's parse errors include the original line, which may contain secrets.
                .map_err(|_| {
                    anyhow::anyhow!("Invalid environment file; check quoting and KEY=value syntax")
                })?
        } else {
            HashMap::new()
        };
        Self::from_values(path, values, std::env::vars().collect())
    }

    pub fn from_values(
        path: &Path,
        mut values: HashMap<String, String>,
        overrides: HashMap<String, String>,
    ) -> Result<Self> {
        values.extend(overrides);
        let get =
            |key: &str, default: &str| values.get(key).cloned().unwrap_or_else(|| default.into());
        let required = |key: &str| -> Result<String> {
            let value = get(key, "");
            ensure!(!value.trim().is_empty(), "Missing configuration: {key}");
            Ok(value)
        };
        let number = |key: &str, default: &str| -> Result<i64> {
            let value: i64 = get(key, default)
                .parse()
                .with_context(|| format!("Invalid integer: {key}"))?;
            ensure!(
                value > 0 && value <= 1_000_000,
                "{key} must be between 1 and 1000000"
            );
            Ok(value)
        };
        let list = |key: &str, default: &str| -> Vec<String> {
            get(key, default)
                .split(',')
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .collect()
        };
        let base = path.parent().unwrap_or_else(|| Path::new("."));
        let file = |key: &str, default: &str| {
            let value = PathBuf::from(get(key, default));
            if value.is_absolute() {
                value
            } else {
                base.join(value)
            }
        };
        let environment = get("APP_ENV", "development");
        ensure!(
            matches!(environment.as_str(), "development" | "production"),
            "APP_ENV must be development or production"
        );
        let production = environment == "production";
        let public_base_url =
            web_url(&required("PUBLIC_BASE_URL")?, "PUBLIC_BASE_URL", production)?;
        ensure!(
            public_base_url.path() == "/",
            "PUBLIC_BASE_URL must be an origin without a path"
        );
        let website_url = web_url(&required("WEBSITE_URL")?, "WEBSITE_URL", production)?;
        let allowed_origins = list("ALLOWED_ORIGINS", "");
        ensure!(!allowed_origins.is_empty(), "ALLOWED_ORIGINS is required");
        for origin in &allowed_origins {
            let parsed = web_url(origin, "ALLOWED_ORIGINS", production)?;
            ensure!(
                parsed.origin().ascii_serialization() == *origin,
                "ALLOWED_ORIGINS entries must be exact origins without trailing slashes"
            );
        }
        let turnstile_secret_key = required("TURNSTILE_SECRET_KEY")?;
        let turnstile_site_key = required("TURNSTILE_SITE_KEY")?;
        ensure!(
            turnstile_site_key != turnstile_secret_key,
            "TURNSTILE_SITE_KEY is public and must differ from TURNSTILE_SECRET_KEY"
        );
        let turnstile_hostnames = list("TURNSTILE_HOSTNAMES", "");
        ensure!(
            !turnstile_hostnames.is_empty(),
            "TURNSTILE_HOSTNAMES is required"
        );
        let turnstile_verify_url = Url::parse(&get("TURNSTILE_VERIFY_URL", VERIFY_URL))
            .context("Invalid TURNSTILE_VERIFY_URL")?;
        if turnstile_verify_url.as_str() != VERIFY_URL {
            ensure!(
                !production
                    && (is_loopback_url(&turnstile_verify_url)
                        || (turnstile_verify_url.scheme() == "http"
                            && turnstile_verify_url.host_str() == Some("host.docker.internal"))),
                "Custom TURNSTILE_VERIFY_URL is only allowed on loopback or the Docker host in development"
            );
        }
        let smtp_security = get("SMTP_SECURITY", "starttls");
        ensure!(
            matches!(smtp_security.as_str(), "starttls" | "tls" | "none"),
            "SMTP_SECURITY must be starttls, tls, or none"
        );
        if production {
            ensure!(smtp_security != "none", "Production SMTP requires TLS");
            ensure!(
                !is_test_key(&turnstile_secret_key) && !is_test_key(&turnstile_site_key),
                "Turnstile test keys are forbidden in production"
            );
        }
        let smtp_username = get("SMTP_USERNAME", "");
        let smtp_password = get("SMTP_PASSWORD", "");
        if production {
            for key in [
                "TURNSTILE_SITE_KEY",
                "TURNSTILE_SECRET_KEY",
                "SMTP_USERNAME",
                "SMTP_PASSWORD",
            ] {
                ensure!(
                    !get(key, "").starts_with("replace-with-"),
                    "Replace the example value for {key}"
                );
            }
        }
        ensure!(
            smtp_username.is_empty() == smtp_password.is_empty(),
            "Set both SMTP_USERNAME and SMTP_PASSWORD, or neither"
        );
        let client_ip_header = get("CLIENT_IP_HEADER", "x-forwarded-for").to_ascii_lowercase();
        ensure!(
            matches!(
                client_ip_header.as_str(),
                "x-forwarded-for" | "x-real-ip" | "cf-connecting-ip"
            ),
            "Unsupported CLIENT_IP_HEADER"
        );
        let trusted_proxy_ips = list("TRUSTED_PROXY_IPS", "")
            .iter()
            .map(|ip| ip.parse().context("Invalid TRUSTED_PROXY_IPS entry"))
            .collect::<Result<Vec<_>>>()?;
        let confirmation_subject = required("CONFIRMATION_SUBJECT")?;
        ensure!(
            !confirmation_subject.contains(['\r', '\n']),
            "CONFIRMATION_SUBJECT must be one line"
        );
        Ok(Self {
            production,
            listen_addr: get("LISTEN_ADDR", "127.0.0.1:8080")
                .parse()
                .context("Invalid LISTEN_ADDR")?,
            public_base_url,
            database_path: file("DATABASE_PATH", "data/hopon.sqlite"),
            site_name: required("SITE_NAME")?,
            website_url,
            allowed_origins,
            turnstile_hostnames,
            turnstile_site_key,
            turnstile_secret_key,
            turnstile_verify_url,
            smtp_host: required("SMTP_HOST")?,
            smtp_port: get("SMTP_PORT", "587")
                .parse()
                .context("Invalid SMTP_PORT")?,
            smtp_security,
            smtp_username,
            smtp_password,
            email_from: Mailbox::from_str(&required("EMAIL_FROM")?)
                .context("Invalid EMAIL_FROM")?,
            email_reply_to: Mailbox::from_str(&required("EMAIL_REPLY_TO")?)
                .context("Invalid EMAIL_REPLY_TO")?,
            confirmation_subject,
            template_html: file("CONFIRMATION_TEMPLATE_HTML", "templates/confirmation.html"),
            template_text: file("CONFIRMATION_TEMPLATE_TEXT", "templates/confirmation.txt"),
            page_template_dir: file("PAGE_TEMPLATE_DIR", "templates"),
            confirmation_ttl_hours: number("CONFIRMATION_TTL_HOURS", "24")?,
            resend_cooldown_seconds: number("RESEND_COOLDOWN_SECONDS", "300")?,
            email_limit_per_day: number("EMAIL_LIMIT_PER_DAY", "5")?,
            global_email_limit_per_hour: number("GLOBAL_EMAIL_LIMIT_PER_HOUR", "100")?,
            ip_limit_per_minute: number("IP_LIMIT_PER_MINUTE", "10")? as u32,
            consent_version: required("CONSENT_VERSION")?,
            pending_retention_days: number("PENDING_RETENTION_DAYS", "7")?,
            outbox_poll_seconds: number("OUTBOX_POLL_SECONDS", "5")? as u64,
            outbox_max_attempts: number("OUTBOX_MAX_ATTEMPTS", "8")?,
            client_ip_header,
            trusted_proxy_ips,
            log_filter: get("RUST_LOG", "hopon=info"),
        })
    }
}

fn web_url(value: &str, key: &str, production: bool) -> Result<Url> {
    let url = Url::parse(value).with_context(|| format!("Invalid URL: {key}"))?;
    ensure!(
        url.has_host()
            && url.username().is_empty()
            && url.password().is_none()
            && url.query().is_none()
            && url.fragment().is_none(),
        "Invalid web URL: {key}"
    );
    if url.scheme() != "https" && (production || !is_loopback_url(&url)) {
        bail!("{key} requires HTTPS (HTTP is allowed on loopback in development)");
    }
    Ok(url)
}

fn is_loopback_url(url: &Url) -> bool {
    url.scheme() == "http" && matches!(url.host_str(), Some("localhost" | "127.0.0.1" | "[::1]"))
}

fn is_test_key(key: &str) -> bool {
    [
        "1x000000000000000000",
        "2x000000000000000000",
        "3x000000000000000000",
    ]
    .iter()
    .any(|prefix| key.starts_with(prefix))
}
