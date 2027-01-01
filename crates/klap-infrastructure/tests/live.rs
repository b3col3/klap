//! Appels réels, à lancer à la main : `cargo test --test live -- --ignored`.
//! `KLAP_TMDB_KEY` active TMDB ; les autres sources n'ont pas besoin de clé.

use std::{env, sync::Arc};

use klap_application::{
    EpisodeSource, IdentifyMedia, IdentifyRequest, MetadataProvider, Outcome, PortError,
    ProviderError, Providers, SearchQuery, SecretKey, SecretStore, Settings, TitleLanguage,
};
use klap_domain::{MediaKind, ProviderId};
use klap_infrastructure::{AniList, Tmdb, Tvdb, http_client};

struct Environment;

impl SecretStore for Environment {
    fn get(&self, key: SecretKey) -> Option<String> {
        match key {
            SecretKey::Tmdb => env::var("KLAP_TMDB_KEY").ok().or(Some("invalid".into())),
        }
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
    let provider = Tvdb::new(http_client().unwrap());
    let french = TitleLanguage::French;
    let titans = query("attaque des titans", MediaKind::Anime);
    let found = provider.search(&titans).await.unwrap();
    let titans = found.iter().find(|m| m.year == Some(2013)).unwrap();
    println!("{titans:#?}");
    assert_eq!(titans.kind, MediaKind::Anime);
    assert_eq!(titans.links.tmdb.as_deref(), Some("1429"));
    let episodes = provider.episodes(titans, french).await.unwrap();
    let second = episodes.iter().find(|e| e.season == 2 && e.number == 1);
    println!("{second:?}");
    assert_eq!(second.unwrap().absolute, Some(26));

    let found = provider.search(&query("Dark", MediaKind::Series)).await;
    let found = found.unwrap();
    let dark = found.iter().find(|m| m.year == Some(2017)).unwrap();
    assert_eq!(dark.kind, MediaKind::Series);
    let episodes = provider.episodes(dark, french).await.unwrap();
    assert!(episodes.iter().filter(|e| e.season > 0).count() >= 26);
    let title = provider.episode_title(&episodes[0], french).await.unwrap();
    assert_eq!(title.as_deref(), Some("Secrets"));
}

/// TVDB range la fin de Bleach en saison 17, TMDB en saison 2.
#[tokio::test]
#[ignore = "network"]
async fn bleach() {
    let client = http_client().unwrap();
    let tvdb = Tvdb::new(client.clone());
    let found = tvdb.search(&query("Bleach", MediaKind::Anime)).await;
    let found = found.unwrap();
    let work = found.iter().find(|m| m.id == "74796").unwrap();
    let episodes = tvdb.episodes(work, TitleLanguage::French).await.unwrap();
    let last: Vec<_> = episodes.iter().filter(|e| e.season == 17).collect();
    let dates: Vec<_> = last.iter().map(|e| e.aired.as_deref()).collect();
    println!("{dates:?}");
    assert_eq!(dates[0], Some("2022-10-11"));
    assert!(dates.iter().all(Option::is_some));

    if env::var("KLAP_TMDB_KEY").is_err() {
        return;
    }
    let app = IdentifyMedia::new(Providers {
        tmdb: Arc::new(Tmdb::new(client.clone(), Arc::new(Environment))),
        tvdb: Arc::new(tvdb),
        anilist: Arc::new(AniList::new(client)),
    });
    let request = IdentifyRequest {
        parsed: klap_domain::ParsedName {
            kind: MediaKind::Anime,
            title: "Bleach".into(),
            year: None,
            season: Some(17),
            episodes: vec![42],
            release: klap_domain::ReleaseInfo::default(),
        },
        kind_locked: false,
        source: Some(EpisodeSource::Tmdb),
        known: None,
    };
    let outcome = app.identify(request, &Settings::default()).await;
    let Outcome::Matched(found) = outcome else {
        panic!("{outcome:?}")
    };
    println!("{:?}", found.episodes);
    assert_eq!(
        (found.episodes[0].season, found.episodes[0].number),
        (2, 42)
    );
}
