//! Sources de métadonnées face à un serveur simulé.

use std::sync::Arc;

use klap_application::{
    MetadataProvider, PortError, ProviderError, SearchQuery, SecretKey, SecretStore, TitleLanguage,
};
use klap_domain::{Episode, MediaKind, MediaMatch, ProviderId};
use klap_infrastructure::{AniList, Tmdb, Tvdb, http_client};
use serde_json::json;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{body_partial_json, header, method, path, query_param, query_param_is_missing},
};

struct Key(Option<&'static str>);

impl SecretStore for Key {
    fn get(&self, key: SecretKey) -> Option<String> {
        match key {
            SecretKey::Tmdb => self.0.map(Into::into),
        }
    }
    fn set(&self, _: SecretKey, _: Option<&str>) -> Result<(), PortError> {
        Ok(())
    }
}

fn tmdb(server: &MockServer, key: Option<&'static str>) -> Tmdb {
    Tmdb::with_url(http_client().unwrap(), Arc::new(Key(key)), &server.uri())
}

fn tvdb(server: &MockServer) -> Tvdb {
    let search = format!("{}/search", server.uri());
    Tvdb::with_url(http_client().unwrap(), &server.uri(), &search)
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
        links: klap_domain::Links::default(),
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
                { "episode_number": 1, "season_number": 1, "name": names[0], "air_date": "2017-12-01" },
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
    assert_eq!(episodes[0].aired.as_deref(), Some("2017-12-01"));
    assert_eq!(episodes[1].aired, None);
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

/// Sert la page d'une adresse du site.
async fn page(server: &MockServer, at: &str, body: &str) {
    Mock::given(path(at))
        .respond_with(ResponseTemplate::new(200).set_body_raw(body.to_owned(), "text/html"))
        .mount(server)
        .await;
}

async fn redirect(server: &MockServer, from: &str, to: &str) {
    let to = format!("{}{to}", server.uri());
    Mock::given(path(from))
        .respond_with(ResponseTemplate::new(302).insert_header("Location", to.as_str()))
        .mount(server)
        .await;
}

fn series_page(genre: &str) -> String {
    format!(
        "<div id='series_basic_info'><ul><li class='list-group-item'><strong>Status</strong></li>
         <li class='list-group-item'><strong>Genres</strong><span><a> Action </a></span>
         <span><a>{genre}</a></span></li></ul></div>"
    )
}

/// Étiquette, identifiant et titre de chaque épisode.
fn episode_list(episodes: &[(&str, u32, &str)]) -> String {
    let line = |(label, id, title): &(&str, u32, &str)| {
        format!(
            "<li><h4 class='list-group-item-heading'><span class='text-muted episode-label'>{label}</span>
             <a href='/series/x/episodes/{id}'>\n {title}\n </a></h4>
             <ul class='list-inline'><li>July {id}, 2026</li><li>Netflix</li></ul></li>"
        )
    };
    episodes.iter().map(line).collect()
}

#[tokio::test]
async fn tvdb_reads_episodes_from_the_site() {
    let server = MockServer::start().await;
    redirect(&server, "/dereferrer/series/7", "/series/x").await;
    page(&server, "/series/x", &series_page("Anime")).await;
    let official = episode_list(&[
        ("S01E01", 11, "L&uuml;gen"),
        ("SPECIAL 0x2", 12, "Bonus"),
        ("S02E01", 13, "Episode 1"),
    ]);
    page(&server, "/series/x/allseasons/official", &official).await;
    let absolute = episode_list(&[("S01E01", 11, "a"), ("S01E02", 13, "b")]);
    page(&server, "/series/x/allseasons/absolute", &absolute).await;
    let anime = MediaMatch {
        kind: MediaKind::Anime,
        ..media(ProviderId::Tvdb)
    };
    let tvdb = tvdb(&server);
    let episodes = tvdb.episodes(&anime, TitleLanguage::French).await.unwrap();
    let found: Vec<_> = episodes
        .iter()
        .map(|e| (e.season, e.number, e.absolute, e.title.as_deref()))
        .collect();
    assert_eq!(
        found,
        [
            (1, 1, Some(1), Some("Lügen")),
            (0, 2, None, Some("Bonus")),
            (2, 1, Some(2), None)
        ]
    );
    assert_eq!(episodes[0].aired.as_deref(), Some("2026-07-11"));

    // Les traductions sont sur la page de l'épisode ; l'anglais sert de repli.
    let title = |language: &str, title: &str| {
        format!(
            "<div class='change_translation_text' data-language='{language}' data-title='{title}'></div>"
        )
    };
    let body = title("eng", "Lies") + &title("deu", "Lügen");
    page(&server, "/dereferrer/episode/11", &body).await;
    for (language, expected) in [
        (TitleLanguage::German, "Lügen"),
        (TitleLanguage::French, "Lies"),
    ] {
        let title = tvdb.episode_title(&episodes[0], language).await.unwrap();
        assert_eq!(title.as_deref(), Some(expected));
    }
}

#[tokio::test]
async fn tvdb_reports_pages_it_does_not_understand() {
    let bodies = [
        "<html>Nouveau site</html>".to_owned(),
        episode_list(&[("S01E01", 1, "a"), ("Saison 1 - 2", 2, "b")]),
    ];
    for body in bodies {
        let server = MockServer::start().await;
        redirect(&server, "/dereferrer/series/7", "/series/x").await;
        page(&server, "/series/x", "").await;
        page(&server, "/series/x/allseasons/official", &body).await;
        let error = tvdb(&server)
            .episodes(&media(ProviderId::Tvdb), TitleLanguage::French)
            .await
            .unwrap_err();
        assert!(matches!(error, ProviderError::Invalid(..)), "{error}");
    }
}

fn titans() -> serde_json::Value {
    json!({
        "objectID": "series-267440", "id": 267440, "name": "進撃の巨人", "year": "2013",
        "country": "jpn", "primary_language": "jpn", "genres": null, "aliases": ["AoT"],
        "translations": { "fra": "L'Attaque des Titans", "eng": "Attack on Titan", "jpn": "進撃の巨人" },
        "remote_ids": [
            { "id": "tt2560140", "sourceName": "IMDB", "type": 2 },
            { "id": "1429", "sourceName": "TheMovieDB.com", "type": 12 }
        ]
    })
}

#[tokio::test]
async fn tvdb_prefers_translated_titles_and_recognises_anime() {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/search"))
        .and(body_partial_json(json!({ "requests": [
            { "params": { "query": "titans", "filters": "type:series" } }
        ] })))
        .respond_with(ok(json!({ "results": [{ "hits": [titans()] }] })))
        .mount(&server)
        .await;
    page(&server, "/dereferrer/series/267440", &series_page("Anime")).await;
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
    assert_eq!(found[0].links.tmdb.as_deref(), Some("1429"));
}

#[tokio::test]
async fn works_are_linked_by_their_identifiers() {
    let server = MockServer::start().await;
    page(&server, "/dereferrer/series/267440", &series_page("Anime")).await;
    let hits = |hits: Vec<serde_json::Value>| ok(json!({ "results": [{ "hits": hits }] }));
    Mock::given(body_partial_json(json!({ "requests": [
        { "params": { "filters": "objectID:series-267440" } }
    ] })))
    .respond_with(hits(vec![titans()]))
    .mount(&server)
    .await;
    // Deux films du même nom : seul l'identifiant départage.
    let film = |id: u32, tmdb: &str| {
        json!({
            "objectID": format!("movie-{id}"), "name": "Dune", "genres": [],
            "remote_ids": [{ "id": tmdb, "sourceName": "TheMovieDB.com" }]
        })
    };
    Mock::given(body_partial_json(json!({ "requests": [
        { "params": { "filters": "type:movie" } }
    ] })))
    .respond_with(hits(vec![film(1, "841"), film(2, "438631")]))
    .mount(&server)
    .await;
    Mock::given(path("/tv/1429/external_ids"))
        .respond_with(ok(json!({ "imdb_id": "", "tvdb_id": 267440 })))
        .mount(&server)
        .await;
    Mock::given(path("/tv/1429"))
        .respond_with(ok(json!({
            "id": 1429, "name": "L'Attaque des Titans", "genres": [{ "id": 16 }],
            "origin_country": ["JP"]
        })))
        .mount(&server)
        .await;
    Mock::given(path("/find/99"))
        .and(query_param("external_source", "tvdb_id"))
        .respond_with(ok(
            json!({ "movie_results": [], "tv_results": [{ "id": 5, "name": "Dark" }] }),
        ))
        .mount(&server)
        .await;

    let (tmdb, tvdb) = (tmdb(&server, Some("k")), tvdb(&server));
    let french = TitleLanguage::French;
    let mut work = MediaMatch {
        id: "1429".into(),
        ..media(ProviderId::Tmdb)
    };
    work.links = tmdb.links(&work).await.unwrap();
    let found = tvdb.equivalent(&work, french).await.unwrap().unwrap();
    assert_eq!(
        (found.id.as_str(), found.kind),
        ("267440", MediaKind::Anime)
    );
    let back = tmdb.equivalent(&found, french).await.unwrap().unwrap();
    assert_eq!((back.id.as_str(), back.kind), ("1429", MediaKind::Anime));

    let unlinked = MediaMatch {
        id: "99".into(),
        ..media(ProviderId::Tvdb)
    };
    let found = tmdb.equivalent(&unlinked, french).await.unwrap().unwrap();
    assert_eq!(found.id, "5");

    let dune = |id: &str| MediaMatch {
        id: id.into(),
        kind: MediaKind::Movie,
        title: "Dune".into(),
        ..media(ProviderId::Tmdb)
    };
    let found = tvdb.equivalent(&dune("438631"), french).await.unwrap();
    assert_eq!(found.unwrap().id, "2");
    assert_eq!(tvdb.equivalent(&dune("7"), french).await, Ok(None));
}

#[tokio::test]
async fn tmdb_links_its_episodes_to_tvdb() {
    let server = MockServer::start().await;
    let found = |show: u32| json!({ "show_id": show, "season_number": 2, "episode_number": 42 });
    for (id, results) in [("500", vec![found(9), found(7)]), ("501", vec![found(9)])] {
        Mock::given(path(format!("/find/{id}")))
            .and(query_param("external_source", "tvdb_id"))
            .respond_with(ok(json!({ "tv_episode_results": results })))
            .mount(&server)
            .await;
    }
    Mock::given(path("/tv/7/season/2/episode/42/external_ids"))
        .respond_with(ok(json!({ "tvdb_id": 500, "imdb_id": null })))
        .mount(&server)
        .await;
    let (tmdb, work) = (tmdb(&server, Some("k")), media(ProviderId::Tmdb));
    assert_eq!(tmdb.find_episode(&work, "500").await, Ok(Some((2, 42))));
    assert_eq!(
        tmdb.find_episode(&work, "501").await,
        Ok(None),
        "an episode of another series"
    );
    let episode = Episode {
        season: 2,
        number: 42,
        absolute: None,
        title: None,
        id: None,
        aired: None,
    };
    let id = tmdb.episode_tvdb_id(&work, &episode).await.unwrap();
    assert_eq!(id.as_deref(), Some("500"));
}
