use async_trait::async_trait;
use klap_application::ImageFetcher;
use reqwest::Client;

/// Taille maximale acceptée pour une affiche.
const MAX_BYTES: u64 = 5 * 1024 * 1024;

pub struct HttpImages {
    client: Client,
}

impl HttpImages {
    pub fn new(client: Client) -> Self {
        Self { client }
    }
}

#[async_trait]
impl ImageFetcher for HttpImages {
    async fn fetch(&self, url: &str) -> Option<Vec<u8>> {
        let response = self.client.get(url).send().await.ok()?;
        let response = response.error_for_status().ok()?;
        if response.content_length().is_some_and(|n| n > MAX_BYTES) {
            return None;
        }
        Some(response.bytes().await.ok()?.to_vec())
    }
}
