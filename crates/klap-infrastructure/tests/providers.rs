//! Sources de métadonnées face à un serveur simulé.

use std::sync::Arc;

use klap_application::{
    MetadataProvider, PortError, ProviderError, SearchQuery, SecretKey, SecretStore, TitleLanguage,
};
use klap_domain::{MediaKind, MediaMatch, ProviderId};
use klap_infrastructure::{AniList, Tmdb, Tvdb, http_client};
use serde_json::json;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_partial_json, header, method, path, query_param, query_param_is_missing},
};

struct Key(Option<&'static str>);

impl SecretStore for Key {
    fn get(&self, key: SecretKey) -> Option<String> {
        self.0.filter(|_| key != SecretKey::TvdbPin).map(Into::into)
    }
    fn set(&self, _: SecretKey, _: Option<&str>) -> Result<(), PortError> {
        Ok(())
    }
}

fn tmdb(server: &MockServer, key: Option<&'static str>) -> Tmdb {
    Tmdb::with_url(http_client().unwrap(), Arc::new(Key(key)), &server.uri())
}

fn tvdb(server: &MockServer) -> Tvdb {
    Tvdb::with_url(
        http_client().unwrap(),
        Arc::new(Key(Some("k"))),
        &server.uri(),
    )
}

fn query(title: &str, kind: MediaKind, year: Option<i32>) -> SearchQuery {
    SearchQuery {
        title: title.into(),
        kind,
        year,
        language: TitleLanguage::French,
        anime_only: false,
    }
}

fn media(provider: ProviderId) -> MediaMatch {
    MediaMatch {
        provider,
        id: "7".into(),
        kind: MediaKind::Series,
        title: "X".into(),
        original_title: None,
        aliases: vec![],
        year: None,
        overview: None,
        poster_url: None,
    }
}

fn ok(body: serde_json::Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

#[tokio::test]
async fn tmdb_searches_movies_and_retries_without_the_year() {
    let server = MockServer::start().await;
    Mock::given(path("/search/movie"))
        .and(query_param("year", "2020"))
        .respond_with(ok(json!({ "results": [] })))
        .expect(1)
        .mount(&server)
        .await;
    Mock::given(path("/search/movie"))
        .and(query_param("api_key", "abc"))
        .and(query_param("language", "fr-FR"))
        .and(query_param_is_missing("year"))
        .respond_with(ok(json!({ "results": [{
            "id": 129, "title": "Le Voyage de Chihiro", "original_title": "千と千尋の神隠し",
            "release_date": "2001-07-20", "overview": "", "poster_path": "/p.jpg",
            "genre_ids": [16], "original_language": "ja"
        }] })))
        .mount(&server)
        .await;
    let found = tmdb(&server, Some("abc"))
        .search(&query("Chihiro", MediaKind::Movie, Some(2020)))
        .await
        .unwrap();
    assert_eq!(found[0].title, "Le Voyage de Chihiro");
    assert_eq!(
        (found[0].year, found[0].kind),
        (Some(2001), MediaKind::Movie)
    );
    assert_eq!(found[0].overview, None);
}

#[tokio::test]
async fn tmdb_detects_anime_and_accepts_v4_tokens() {
    let server = MockServer::start().await;
    Mock::given(path("/search/tv"))
        .and(header("authorization", "Bearer a.b.c"))
        .respond_with(ok(json!({ "results": [
            { "id": 1, "name": "Naruto", "original_name": "ナルト", "first_air_date": "2002-10-03",
              "genre_ids": [16], "origin_country": ["JP"] },
            { "id": 2, "name": "Dark", "first_air_date": null, "poster_path": null }
        ] })))
        .mount(&server)
        .await;
    let found = tmdb(&server, Some("a.b.c"))
        .search(&query("x", MediaKind::Series, None))
        .await
        .unwrap();
    assert_eq!(found[0].kind, MediaKind::Anime);
    assert_eq!((found[1].kind, found[1].year), (MediaKind::Series, None));
}

#[tokio::test]
async fn tmdb_keeps_only_anime_when_asked() {
    let server = MockServer::start().await;
    let work = |name: &str, genre: u32, country: &str| json!({ "id": 1, "name": name, "genre_ids": [genre], "origin_country": [country] });
    let first = json!({ "total_pages": 9, "results": [
        work("Dune", 10765, "US"), work("Les Simpson", 16, "US"), work("Drama", 18, "JP")
    ] });
    let second = json!({ "total_pages": 9, "results": [
        work("Dune", 18, "FR"), work("Naruto", 16, "JP"), work("Link Click", 16, "CN")
    ] });
    let none = json!({ "total_pages": 9, "results": [work("Dark", 18, "DE")] });
    for (title, page, body, calls) in [
        ("x", None, &first, 1),
        ("x", Some("2"), &second, 1),
        ("rien", None, &none, 1),
        ("rien", Some("2"), &none, 1),
        ("rien", Some("3"), &none, 1),
        ("rien", Some("4"), &none, 0),
    ] {
        let mock = Mock::given(path("/search/tv")).and(query_param("query", title));
        match page {
            Some(page) => mock.and(query_param("page", page)),
            None => mock.and(query_param_is_missing("page")),
        }
        .respond_with(ok(body.clone()))
        .expect(calls)
        .mount(&server)
        .await;
    }
    let tmdb = tmdb(&server, Some("k"));
    let search = async |title| {
        let query = SearchQuery {
            anime_only: true,
            ..query(title, MediaKind::Anime, None)
        };
        let found = tmdb.search(&query).await.unwrap();
        found.into_iter().map(|m| m.title).collect::<Vec<_>>()
    };
    assert_eq!(search("x").await, ["Naruto", "Link Click"]);
    assert!(search("rien").await.is_empty());
}

#[tokio::test]
async fn tmdb_fills_untranslated_episodes_in_english() {
    let server = MockServer::start().await;
    let details = json!({ "seasons": [{ "season_number": 1 }] });
    for (language, names) in [
        ("fr-FR", ["Secrets", "Épisode 2"]),
        ("en-US", ["Secrets", "Lies"]),
    ] {
        Mock::given(path("/tv/7"))
            .and(query_param("language", language))
            .and(query_param("append_to_response", "season/1"))
            .respond_with(ok(json!({ "seasons": [], "season/1": { "episodes": [
                { "episode_number": 1, "season_number": 1, "name": names[0] },
                { "episode_number": 2, "season_number": 1, "name": names[1] }
            ] } })))
            .mount(&server)
            .await;
    }
    Mock::given(path("/tv/7"))
        .and(query_param_is_missing("append_to_response"))
        .respond_with(ok(details))
        .mount(&server)
        .await;
    let episodes = tmdb(&server, Some("abc"))
        .episodes(&media(ProviderId::Tmdb), TitleLanguage::French)
        .await
        .unwrap();
    let titles: Vec<_> = episodes
        .iter()
        .map(|e| e.title.as_deref().unwrap())
        .collect();
    assert_eq!(titles, ["Secrets", "Lies"]);
}

#[tokio::test]
async fn errors_are_explicit_and_never_leak_the_key() {
    let search = query("x", MediaKind::Movie, None);
    let server = MockServer::start().await;
    assert_eq!(
        tmdb(&server, None).search(&search).await,
        Err(ProviderError::MissingKey(ProviderId::Tmdb))
    );

    Mock::given(path("/search/movie"))
        .respond_with(ResponseTemplate::new(401))
        .up_to_n_times(1)
        .mount(&server)
        .await;
    Mock::given(path("/search/movie"))
        .respond_with(ResponseTemplate::new(200).set_body_string("<html>"))
        .mount(&server)
        .await;
    let provider = tmdb(&server, Some("SECRET"));
    assert_eq!(
        provider.search(&search).await,
        Err(ProviderError::Unauthorized(ProviderId::Tmdb))
    );
    let invalid = provider.search(&search).await.unwrap_err();
    assert!(matches!(invalid, ProviderError::Invalid(..)));
    assert!(!invalid.to_string().contains("SECRET"));

    let unreachable = Tmdb::with_url(
        http_client().unwrap(),
        Arc::new(Key(Some("SECRET"))),
        "http://127.0.0.1:1",
    );
    let error = unreachable.search(&search).await.unwrap_err().to_string();
    assert!(
        !error.contains("SECRET") && !error.contains("api_key"),
        "{error}"
    );
}

#[tokio::test]
async fn retries_after_a_429_then_gives_up() {
    let server = MockServer::start().await;
    let busy = || ResponseTemplate::new(429).insert_header("Retry-After", "0");
    Mock::given(path("/search/movie"))
        .respond_with(busy())
        .up_to_n_times(4)
        .mount(&server)
        .await;
    Mock::given(path("/search/movie"))
        .respond_with(ok(json!({ "results": [] })))
        .mount(&server)
        .await;
    let provider = tmdb(&server, Some("abc"));
    let search = query("x", MediaKind::Movie, None);
    assert_eq!(
        provider.search(&search).await,
        Err(ProviderError::RateLimited(ProviderId::Tmdb))
    );
    assert_eq!(provider.search(&search).await, Ok(vec![]));
}

#[tokio::test]
async fn anilist_returns_every_known_title() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(body_partial_json(json!({ "variables": { "search": "frieren" } })))
        .respond_with(ok(json!({ "data": { "Page": { "media": [{
            "id": 154587,
            "title": { "romaji": "Sousou no Frieren", "english": "Frieren", "native": "葬送のフリーレン" },
            "synonyms": ["Frieren at the Funeral"],
            "startDate": { "year": 2023 }, "description": null, "coverImage": { "large": "u" }
        }] } } })))
        .mount(&server)
        .await;
    let found = AniList::with_url(http_client().unwrap(), &server.uri())
        .search(&query("frieren", MediaKind::Anime, None))
        .await
        .unwrap();
    let titles: Vec<_> = found[0].all_titles().collect();
    assert_eq!(
        titles,
        [
            "Frieren",
            "葬送のフリーレン",
            "Sousou no Frieren",
            "Frieren at the Funeral"
        ]
    );
}

#[tokio::test]
async fn tvdb_logs_in_paginates_and_renews_its_token() {
    let server = MockServer::start().await;
    for (token, times) in [("old", 1), ("new", 1)] {
        Mock::given(method("POST"))
            .and(path("/login"))
            .and(body_partial_json(json!({ "apikey": "k" })))
            .respond_with(ok(
                json!({ "status": "success", "data": { "token": token } }),
            ))
            .up_to_n_times(times)
            .expect(times)
            .mount(&server)
            .await;
    }
    Mock::given(header("authorization", "Bearer old"))
        .respond_with(ResponseTemplate::new(401))
        .mount(&server)
        .await;
    let pages = [
        json!({ "data": { "episodes": [
            { "seasonNumber": 1, "number": 1, "absoluteNumber": 1, "name": "Un" }] },
            "links": { "next": "https://x/?page=1" } }),
        json!({ "data": { "episodes": [
            { "seasonNumber": 2, "number": 1, "absoluteNumber": 0, "name": "Deux" }] },
            "links": { "next": null } }),
    ];
    for (index, page) in pages.into_iter().enumerate() {
        Mock::given(path("/series/7/episodes/default/fra"))
            .and(query_param("page", index.to_string()))
            .and(header("authorization", "Bearer new"))
            .respond_with(ok(page))
            .mount(&server)
            .await;
    }
    let episodes = tvdb(&server)
        .episodes(&media(ProviderId::Tvdb), TitleLanguage::French)
        .await
        .unwrap();
    let found: Vec<_> = episodes
        .iter()
        .map(|e| (e.season, e.number, e.absolute))
        .collect();
    assert_eq!(found, [(1, 1, Some(1)), (2, 1, None)]);
}

#[tokio::test]
async fn tvdb_prefers_translated_titles() {
    let server = MockServer::start().await;
    Mock::given(path("/login"))
        .respond_with(ok(json!({ "data": { "token": "t" } })))
        .mount(&server)
        .await;
    Mock::given(path("/search"))
        .and(query_param("type", "series"))
        .respond_with(ok(json!({ "status": "success", "data": [{
            "tvdb_id": "267440", "name": "進撃の巨人", "year": "2013", "country": "jpn",
            "primary_language": "jpn", "genres": ["Anime", "Action"], "aliases": ["AoT"],
            "translations": { "fra": "L'Attaque des Titans", "eng": "Attack on Titan", "jpn": "進撃の巨人" }
        }] })))
        .mount(&server)
        .await;
    let found = tvdb(&server)
        .search(&query("titans", MediaKind::Anime, None))
        .await
        .unwrap();
    assert_eq!(found[0].title, "L'Attaque des Titans");
    assert_eq!(
        (found[0].kind, found[0].year),
        (MediaKind::Anime, Some(2013))
    );
    assert!(found[0].aliases.contains(&"Attack on Titan".to_owned()));
}
