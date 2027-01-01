use std::time::Duration;

use klap_application::ProviderError;
use klap_domain::ProviderId;
use reqwest::{Client, RequestBuilder, Response, StatusCode, Url, header::RETRY_AFTER};
use serde::de::DeserializeOwned;
use tokio::{
    sync::Mutex,
    time::{Instant, sleep, sleep_until},
};

const ATTEMPTS: u32 = 3;
/// Au-delà, mieux vaut signaler la limite que figer l'application.
const LONGEST_WAIT: Duration = Duration::from_secs(65);

pub type HttpError = reqwest::Error;

pub fn http_client() -> Result<Client, HttpError> {
    Client::builder()
        .user_agent(concat!("klap/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(30))
        .build()
}

/// Espace les requêtes vers une même source et gère les refus temporaires.
pub struct Api {
    provider: ProviderId,
    interval: Duration,
    burst: u32,
    /// Instant théorique de la prochaine requête (algorithme GCRA).
    next: Mutex<Option<Instant>>,
}

impl Api {
    pub fn new(provider: ProviderId, interval: Duration, burst: u32) -> Self {
        Self {
            provider,
            interval,
            burst,
            next: Mutex::new(None),
        }
    }

    async fn wait_turn(&self) {
        let now = Instant::now();
        let start = {
            let mut next = self.next.lock().await;
            let planned = next.map_or(now, |n| n.max(now));
            *next = Some(planned + self.interval);
            planned.checked_sub(self.interval * self.burst)
        };
        if let Some(start) = start.filter(|s| *s > now) {
            sleep_until(start).await;
        }
    }

    pub async fn json<T: DeserializeOwned>(
        &self,
        request: RequestBuilder,
    ) -> Result<T, ProviderError> {
        let response = self.send(request).await?;
        response
            .json()
            .await
            .map_err(|e| ProviderError::Invalid(self.provider, describe(&e.without_url())))
    }

    /// Page web et son adresse finale, après redirection.
    pub async fn page(&self, request: RequestBuilder) -> Result<(Url, String), ProviderError> {
        let response = self.send(request).await?;
        let url = response.url().clone();
        let text = response
            .text()
            .await
            .map_err(|e| ProviderError::Network(self.provider, describe(&e.without_url())))?;
        Ok((url, text))
    }

    async fn send(&self, request: RequestBuilder) -> Result<Response, ProviderError> {
        let provider = self.provider;
        // `without_url` : l'adresse peut contenir la clé API.
        let network = |e: HttpError| ProviderError::Network(provider, describe(&e.without_url()));
        let mut attempt = 1;
        loop {
            let request = request
                .try_clone()
                .ok_or_else(|| ProviderError::Invalid(provider, "request".into()))?;
            self.wait_turn().await;
            let response = match request.send().await {
                Ok(response) => response,
                Err(e) if attempt < ATTEMPTS && (e.is_connect() || e.is_timeout()) => {
                    sleep(Duration::from_secs(u64::from(attempt))).await;
                    attempt += 1;
                    continue;
                }
                Err(e) => return Err(network(e)),
            };
            let status = response.status();
            if status.is_success() {
                return Ok(response);
            }
            let retryable = status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error();
            let wait = response
                .headers()
                .get(RETRY_AFTER)
                .and_then(|v| v.to_str().ok()?.parse().ok())
                .map_or(Duration::from_secs(u64::from(attempt)), Duration::from_secs);
            if retryable && attempt < ATTEMPTS && wait <= LONGEST_WAIT {
                sleep(wait).await;
                attempt += 1;
                continue;
            }
            return Err(match status {
                StatusCode::TOO_MANY_REQUESTS => ProviderError::RateLimited(provider),
                StatusCode::UNAUTHORIZED => ProviderError::Unauthorized(provider),
                status => ProviderError::Network(provider, format!("HTTP {}", status.as_u16())),
            });
        }
    }
}

/// Message d'erreur avec sa cause profonde, souvent la seule utile.
fn describe(error: &dyn std::error::Error) -> String {
    let mut cause = error;
    while let Some(source) = cause.source() {
        cause = source;
    }
    cause.to_string()
}
