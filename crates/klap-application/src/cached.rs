use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError},
};

use async_trait::async_trait;
use futures::lock::Mutex as AsyncMutex;
use klap_domain::{Episode, Links, MediaMatch, ProviderId, normalize};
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
            "search3|{:?}|{:?}|{}|{:?}|{:?}|{}",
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
        let key = format!("episodes3|{:?}|{language:?}|{}", self.id(), media.id);
        self.through(key, self.inner.episodes(media, language))
            .await
    }

    async fn episode_title(
        &self,
        episode: &Episode,
        language: TitleLanguage,
    ) -> Result<Option<String>, ProviderError> {
        // Sans identifiant, le titre est déjà le bon : aucun appel à éviter.
        let Some(id) = &episode.id else {
            return self.inner.episode_title(episode, language).await;
        };
        let key = format!("title|{:?}|{language:?}|{id}", self.id());
        self.through(key, self.inner.episode_title(episode, language))
            .await
    }

    async fn links(&self, media: &MediaMatch) -> Result<Links, ProviderError> {
        let key = format!("links|{:?}|{:?}|{}", self.id(), media.kind, media.id);
        self.through(key, self.inner.links(media)).await
    }

    async fn equivalent(
        &self,
        media: &MediaMatch,
        language: TitleLanguage,
    ) -> Result<Option<MediaMatch>, ProviderError> {
        let key = format!(
            "equivalent|{:?}|{language:?}|{:?}|{:?}|{}",
            self.id(),
            media.provider,
            media.kind,
            media.id
        );
        self.through(key, self.inner.equivalent(media, language))
            .await
    }

    async fn episode_tvdb_id(
        &self,
        media: &MediaMatch,
        episode: &Episode,
    ) -> Result<Option<String>, ProviderError> {
        // TVDB donne déjà l'identifiant dans sa liste.
        if episode.id.is_some() {
            return Ok(episode.id.clone());
        }
        let key = format!(
            "episode-id|{:?}|{}|{}|{}",
            self.id(),
            media.id,
            episode.season,
            episode.number
        );
        self.through(key, self.inner.episode_tvdb_id(media, episode))
            .await
    }

    async fn find_episode(
        &self,
        media: &MediaMatch,
        tvdb_id: &str,
    ) -> Result<Option<(u32, u32)>, ProviderError> {
        let key = format!("find-episode|{:?}|{}|{tvdb_id}", self.id(), media.id);
        self.through(key, self.inner.find_episode(media, tvdb_id))
            .await
    }
}
