use std::{collections::HashMap, sync::Arc, time::Duration};

use async_trait::async_trait;
use klap_application::{
    MetadataProvider, ProviderError, SearchQuery, SecretKey, SecretStore, TitleLanguage,
};
use klap_domain::{Episode, MediaKind, MediaMatch, ProviderId};
use reqwest::{Client, RequestBuilder};
use serde::Deserialize;
use serde_json::{Map, Value};

use super::{http::Api, is_anime_origin, non_empty, real_title, year};

const URL: &str = "https://api.themoviedb.org/3";
const ANIMATION: u32 = 16;
/// Limite de l'API pour `append_to_response`.
const SEASONS_PER_REQUEST: usize = 20;
/// Pages lues au plus pour trouver un anime parmi d'autres œuvres.
const ANIME_PAGES: u32 = 3;

pub struct Tmdb {
    client: Client,
    secrets: Arc<dyn SecretStore>,
    base: String,
    api: Api,
}

#[derive(Deserialize)]
struct Page {
    results: Vec<Found>,
    #[serde(default)]
    total_pages: u32,
}

#[derive(Deserialize)]
struct Found {
    id: u64,
    #[serde(alias = "name")]
    title: String,
    #[serde(alias = "original_name")]
    original_title: Option<String>,
    #[serde(alias = "first_air_date")]
    release_date: Option<String>,
    overview: Option<String>,
    poster_path: Option<String>,
    #[serde(default)]
    genre_ids: Vec<u32>,
    #[serde(default)]
    origin_country: Vec<String>,
    original_language: Option<String>,
}

#[derive(Deserialize)]
struct Details {
    seasons: Vec<SeasonRef>,
}

#[derive(Deserialize)]
struct SeasonRef {
    season_number: u32,
}

#[derive(Deserialize)]
struct Season {
    episodes: Vec<SeasonEpisode>,
}

#[derive(Deserialize)]
struct SeasonEpisode {
    episode_number: u32,
    season_number: u32,
    name: Option<String>,
}

fn code(language: TitleLanguage) -> &'static str {
    match language {
        TitleLanguage::French => "fr-FR",
        TitleLanguage::English => "en-US",
        TitleLanguage::German => "de-DE",
        TitleLanguage::Spanish => "es-ES",
        TitleLanguage::Italian => "it-IT",
        TitleLanguage::Japanese => "ja-JP",
    }
}

impl Tmdb {
    pub fn new(client: Client, secrets: Arc<dyn SecretStore>) -> Self {
        Self::with_url(client, secrets, URL)
    }

    pub fn with_url(client: Client, secrets: Arc<dyn SecretStore>, base: &str) -> Self {
        Self {
            client,
            secrets,
            base: base.to_owned(),
            api: Api::new(ProviderId::Tmdb, Duration::from_millis(50), 20),
        }
    }

    fn get(&self, path: &str) -> Result<RequestBuilder, ProviderError> {
        let key = self
            .secrets
            .get(SecretKey::Tmdb)
            .ok_or(ProviderError::MissingKey(ProviderId::Tmdb))?;
        let request = self.client.get(format!("{}{path}", self.base));
        // TMDB délivre une clé courte (v3) et un jeton JWT (v4) : les deux conviennent.
        Ok(if key.contains('.') {
            request.bearer_auth(key)
        } else {
            request.query(&[("api_key", key)])
        })
    }

    async fn find(
        &self,
        query: &SearchQuery,
        year: Option<i32>,
        page: u32,
    ) -> Result<Page, ProviderError> {
        let path = if query.kind.is_episodic() {
            "/search/tv"
        } else {
            "/search/movie"
        };
        let mut request = self.get(path)?.query(&[
            ("query", query.title.as_str()),
            ("language", code(query.language)),
        ]);
        if let Some(year) = year {
            request = request.query(&[("year", year)]);
        }
        if page > 1 {
            request = request.query(&[("page", page)]);
        }
        self.api.json(request).await
    }

    /// La recherche de TMDB ne filtre pas par genre : on trie ses réponses, et
    /// on lit les pages suivantes tant qu'aucun anime n'apparaît.
    async fn find_anime(&self, query: &SearchQuery) -> Result<Vec<MediaMatch>, ProviderError> {
        for page in 1..=ANIME_PAGES {
            let answer = self.find(query, None, page).await?;
            let found: Vec<_> = answer
                .results
                .into_iter()
                .map(|f| to_match(f, query.kind))
                .filter(|m| m.kind == MediaKind::Anime)
                .collect();
            if !found.is_empty() || page >= answer.total_pages {
                return Ok(found);
            }
        }
        Ok(vec![])
    }

    async fn all_seasons(
        &self,
        id: &str,
        language: TitleLanguage,
    ) -> Result<Vec<SeasonEpisode>, ProviderError> {
        let path = format!("/tv/{id}");
        let language = [("language", code(language))];
        let details: Details = self.api.json(self.get(&path)?.query(&language)).await?;
        let mut episodes = Vec::new();
        for seasons in details.seasons.chunks(SEASONS_PER_REQUEST) {
            let names: Vec<String> = seasons
                .iter()
                .map(|s| format!("season/{}", s.season_number))
                .collect();
            let request = self
                .get(&path)?
                .query(&language)
                .query(&[("append_to_response", names.join(","))]);
            let mut body: Map<String, Value> = self.api.json(request).await?;
            for name in names {
                let Some(value) = body.remove(&name) else {
                    continue;
                };
                let season: Season = serde_json::from_value(value)
                    .map_err(|e| ProviderError::Invalid(ProviderId::Tmdb, e.to_string()))?;
                episodes.extend(season.episodes);
            }
        }
        Ok(episodes)
    }
}

fn to_match(found: Found, wanted: MediaKind) -> MediaMatch {
    let countries = found.origin_country.iter().map(String::as_str);
    let asian = is_anime_origin(countries.chain(found.original_language.as_deref()));
    let kind = match wanted {
        MediaKind::Movie => MediaKind::Movie,
        _ if asian && found.genre_ids.contains(&ANIMATION) => MediaKind::Anime,
        _ => MediaKind::Series,
    };
    MediaMatch {
        provider: ProviderId::Tmdb,
        id: found.id.to_string(),
        kind,
        title: found.title,
        original_title: non_empty(found.original_title),
        aliases: vec![],
        year: year(found.release_date.as_deref()),
        overview: non_empty(found.overview),
        poster_url: found
            .poster_path
            .map(|p| format!("https://image.tmdb.org/t/p/w342{p}")),
    }
}

#[async_trait]
impl MetadataProvider for Tmdb {
    fn id(&self) -> ProviderId {
        ProviderId::Tmdb
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<MediaMatch>, ProviderError> {
        if query.anime_only {
            return self.find_anime(query).await;
        }
        // L'année des séries est peu fiable dans les noms de fichiers.
        let year = query.year.filter(|_| !query.kind.is_episodic());
        let mut found = self.find(query, year, 1).await?.results;
        if found.is_empty() && year.is_some() {
            found = self.find(query, None, 1).await?.results;
        }
        Ok(found.into_iter().map(|f| to_match(f, query.kind)).collect())
    }

    async fn episodes(
        &self,
        media: &MediaMatch,
        language: TitleLanguage,
    ) -> Result<Vec<Episode>, ProviderError> {
        let mut episodes: Vec<Episode> = self
            .all_seasons(&media.id, language)
            .await?
            .into_iter()
            .map(|e| Episode {
                season: e.season_number,
                number: e.episode_number,
                absolute: None,
                title: real_title(e.name),
            })
            .collect();

        let untranslated = episodes.iter().any(|e| e.title.is_none());
        if untranslated && language != TitleLanguage::English {
            let mut english: HashMap<(u32, u32), String> = self
                .all_seasons(&media.id, TitleLanguage::English)
                .await?
                .into_iter()
                .filter_map(|e| Some(((e.season_number, e.episode_number), real_title(e.name)?)))
                .collect();
            for episode in episodes.iter_mut().filter(|e| e.title.is_none()) {
                episode.title = english.remove(&(episode.season, episode.number));
            }
        }
        Ok(episodes)
    }
}
