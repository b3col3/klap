//! Appels réels, à lancer à la main : `cargo test --test live -- --ignored`.
//! `KLAP_TMDB_KEY` et `KLAP_TVDB_KEY` activent les sources correspondantes.

use std::{env, sync::Arc};

use klap_application::{
    MetadataProvider, PortError, ProviderError, SearchQuery, SecretKey, SecretStore, TitleLanguage,
};
use klap_domain::{MediaKind, ProviderId};
use klap_infrastructure::{AniList, Tmdb, Tvdb, http_client};

struct Environment;

impl SecretStore for Environment {
    fn get(&self, key: SecretKey) -> Option<String> {
        let (name, fallback) = match key {
            SecretKey::Tmdb => ("KLAP_TMDB_KEY", Some("invalid")),
            SecretKey::Tvdb => ("KLAP_TVDB_KEY", Some("invalid")),
            SecretKey::TvdbPin => ("KLAP_TVDB_PIN", None),
        };
        env::var(name).ok().or(fallback.map(Into::into))
    }
    fn set(&self, _: SecretKey, _: Option<&str>) -> Result<(), PortError> {
        Ok(())
    }
}

fn query(title: &str, kind: MediaKind) -> SearchQuery {
    SearchQuery {
        title: title.into(),
        kind,
        year: None,
        language: TitleLanguage::French,
        anime_only: false,
    }
}

#[tokio::test]
#[ignore = "network"]
async fn anilist() {
    let provider = AniList::new(http_client().unwrap());
    let found = provider
        .search(&query("Sousou no Frieren", MediaKind::Anime))
        .await
        .unwrap();
    println!("{:#?}", found.first());
    assert!(found[0].all_titles().any(|t| t == "Sousou no Frieren"));
}

/// Avec une clé : une vraie série. Sans clé : un refus clair, pas une panne.
async fn check(provider: impl MetadataProvider, id: ProviderId, has_key: bool) {
    let found = provider.search(&query("Dark", MediaKind::Series)).await;
    if !has_key {
        assert_eq!(found, Err(ProviderError::Unauthorized(id)));
        return;
    }
    let found = found.unwrap();
    let media = found.iter().find(|m| m.year == Some(2017)).unwrap();
    let episodes = provider
        .episodes(media, TitleLanguage::French)
        .await
        .unwrap();
    println!("{media:#?}\n{:?}", episodes.first());
    assert!(episodes.iter().filter(|e| e.season > 0).count() >= 26);
}

#[tokio::test]
#[ignore = "network"]
async fn tmdb() {
    let provider = Tmdb::new(http_client().unwrap(), Arc::new(Environment));
    check(
        provider,
        ProviderId::Tmdb,
        env::var("KLAP_TMDB_KEY").is_ok(),
    )
    .await;
}

#[tokio::test]
#[ignore = "network"]
async fn tvdb() {
    let provider = Tvdb::new(http_client().unwrap(), Arc::new(Environment));
    check(
        provider,
        ProviderId::Tvdb,
        env::var("KLAP_TVDB_KEY").is_ok(),
    )
    .await;
}
