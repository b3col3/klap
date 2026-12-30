use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use async_trait::async_trait;
use futures::lock::Mutex as AsyncMutex;
use klap_domain::{Episode, MediaMatch, ProviderId, normalize};
use serde::{Serialize, de::DeserializeOwned};

use crate::{MetadataCache, MetadataProvider, ProviderError, SearchQuery, TitleLanguage};

/// Ajoute un cache à une source. Les demandes identiques et simultanées (tous
/// les épisodes d'une même série) ne produisent qu'un seul appel réseau.
pub struct CachedProvider<P> {
    inner: P,
    cache: Arc<dyn MetadataCache>,
    pending: Mutex<HashMap<String, Arc<AsyncMutex<()>>>>,
}

impl<P: MetadataProvider> CachedProvider<P> {
    pub fn new(inner: P, cache: Arc<dyn MetadataCache>) -> Self {
        Self {
            inner,
            cache,
            pending: Mutex::default(),
        }
    }

    fn lookup<T: DeserializeOwned>(&self, key: &str) -> Option<T> {
        serde_json_from(&self.cache.get(key)?)
    }

    async fn through<T, F>(&self, key: String, fetch: F) -> Result<T, ProviderError>
    where
        T: Serialize + DeserializeOwned,
        F: Future<Output = Result<T, ProviderError>> + Send,
    {
        let gate = self
            .pending
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .entry(key.clone())
            .or_default()
            .clone();
        let _turn = gate.lock().await;
        if let Some(hit) = self.lookup(&key) {
            return Ok(hit);
        }
        let value = fetch.await?;
        if let Ok(text) = serde_json::to_string(&value) {
            self.cache.put(&key, &text);
        }
        Ok(value)
    }
}

fn serde_json_from<T: DeserializeOwned>(text: &str) -> Option<T> {
    serde_json::from_str(text).ok()
}

#[async_trait]
impl<P: MetadataProvider> MetadataProvider for CachedProvider<P> {
    fn id(&self) -> ProviderId {
        self.inner.id()
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<MediaMatch>, ProviderError> {
        let key = format!(
            "search2|{:?}|{:?}|{}|{:?}|{:?}|{}",
            self.id(),
            query.kind,
            query.anime_only,
            query.language,
            query.year,
            normalize(&query.title)
        );
        self.through(key, self.inner.search(query)).await
    }

    async fn episodes(
        &self,
        media: &MediaMatch,
        language: TitleLanguage,
    ) -> Result<Vec<Episode>, ProviderError> {
        let key = format!("episodes|{:?}|{language:?}|{}", self.id(), media.id);
        self.through(key, self.inner.episodes(media, language))
            .await
    }
}
