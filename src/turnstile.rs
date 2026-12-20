use std::net::IpAddr;

use async_trait::async_trait;
use serde::Deserialize;

use crate::config::{Config, TEST_SECRET};

#[derive(Debug, PartialEq)]
pub enum VerificationError {
    Rejected,
    Unavailable,
}

#[async_trait]
pub trait TurnstileVerifier: Send + Sync {
    async fn verify(&self, token: &str, ip: IpAddr) -> Result<(), VerificationError>;
}

pub struct CloudflareVerifier {
    client: reqwest::Client,
    config: Config,
}

impl CloudflareVerifier {
    pub fn new(config: Config) -> Result<Self, reqwest::Error> {
        Ok(Self {
            client: reqwest::Client::builder()
                .connect_timeout(std::time::Duration::from_secs(3))
                .timeout(std::time::Duration::from_secs(8))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            config,
        })
    }
}

#[derive(Deserialize)]
struct Verification {
    success: bool,
    hostname: Option<String>,
    action: Option<String>,
}

#[async_trait]
impl TurnstileVerifier for CloudflareVerifier {
    async fn verify(&self, token: &str, ip: IpAddr) -> Result<(), VerificationError> {
        let ip = ip.to_string();
        let response = self
            .client
            .post(self.config.turnstile_verify_url.clone())
            .form(&[
                ("secret", self.config.turnstile_secret_key.as_str()),
                ("response", token),
                ("remoteip", ip.as_str()),
            ])
            .send()
            .await
            .map_err(|_| VerificationError::Unavailable)?;
        if !response.status().is_success() {
            return Err(VerificationError::Unavailable);
        }
        let result: Verification = response
            .json()
            .await
            .map_err(|_| VerificationError::Unavailable)?;
        if !result.success {
            return Err(VerificationError::Rejected);
        }
        // Cloudflare's documented dummy keys do not provide real hostname/action metadata.
        if !self.config.production && self.config.turnstile_secret_key == TEST_SECRET {
            return Ok(());
        }
        if result.action.as_deref() != Some("newsletter_signup")
            || !result
                .hostname
                .is_some_and(|hostname| self.config.turnstile_hostnames.contains(&hostname))
        {
            return Err(VerificationError::Rejected);
        }
        Ok(())
    }
}
