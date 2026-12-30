use std::{collections::HashMap, sync::Arc, time::Duration};

use async_trait::async_trait;
use klap_application::{
    MetadataProvider, ProviderError, SearchQuery, SecretKey, SecretStore, TitleLanguage,
};
use klap_domain::{Episode, MediaKind, MediaMatch, ProviderId};
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;
use tokio::sync::Mutex;

use super::{http::Api, is_anime_origin, non_empty, real_title};

const URL: &str = "https://api4.thetvdb.com/v4";
/// Garde-fou contre une pagination sans fin (500 épisodes par page).
const MAX_PAGES: u32 = 20;

pub struct Tvdb {
    client: Client,
    secrets: Arc<dyn SecretStore>,
    base: String,
    api: Api,
    session: Mutex<Option<Session>>,
}

struct Session {
    credentials: (String, Option<String>),
    token: String,
}

#[derive(Deserialize)]
struct Envelope<T> {
    data: T,
    links: Option<Links>,
}

#[derive(Deserialize)]
struct Links {
    next: Option<String>,
}

#[derive(Deserialize)]
struct Token {
    token: String,
}

#[derive(Deserialize)]
struct Found {
    tvdb_id: String,
    name: Option<String>,
    year: Option<String>,
    country: Option<String>,
    primary_language: Option<String>,
    overview: Option<String>,
    image_url: Option<String>,
    #[serde(default)]
    genres: Option<Vec<String>>,
    #[serde(default)]
    aliases: Option<Vec<String>>,
    #[serde(default)]
    translations: Option<HashMap<String, String>>,
    #[serde(default)]
    overviews: Option<HashMap<String, String>>,
}

#[derive(Deserialize)]
struct EpisodePage {
    #[serde(default)]
    episodes: Option<Vec<FoundEpisode>>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct FoundEpisode {
    season_number: Option<u32>,
    number: Option<u32>,
    absolute_number: Option<u32>,
    name: Option<String>,
}

fn code(language: TitleLanguage) -> &'static str {
    match language {
        TitleLanguage::French => "fra",
        TitleLanguage::English => "eng",
        TitleLanguage::German => "deu",
        TitleLanguage::Spanish => "spa",
        TitleLanguage::Italian => "ita",
        TitleLanguage::Japanese => "jpn",
    }
}

impl Tvdb {
    pub fn new(client: Client, secrets: Arc<dyn SecretStore>) -> Self {
        Self::with_url(client, secrets, URL)
    }

    pub fn with_url(client: Client, secrets: Arc<dyn SecretStore>, base: &str) -> Self {
        Self {
            client,
            secrets,
            base: base.to_owned(),
            api: Api::new(ProviderId::Tvdb, Duration::from_millis(100), 10),
            session: Mutex::new(None),
        }
    }

    async fn token(&self) -> Result<String, ProviderError> {
        let key = self
            .secrets
            .get(SecretKey::Tvdb)
            .ok_or(ProviderError::MissingKey(ProviderId::Tvdb))?;
        let credentials = (key, self.secrets.get(SecretKey::TvdbPin));
        let mut session = self.session.lock().await;
        if let Some(open) = session.as_ref()
            && open.credentials == credentials
        {
            return Ok(open.token.clone());
        }
        let mut body = json!({ "apikey": credentials.0 });
        if let Some(pin) = &credentials.1 {
            body["pin"] = json!(pin);
        }
        let request = self.client.post(format!("{}/login", self.base)).json(&body);
        let response: Envelope<Token> = self.api.json(request).await?;
        let token = response.data.token;
        *session = Some(Session {
            credentials,
            token: token.clone(),
        });
        Ok(token)
    }

    async fn get<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<Envelope<T>, ProviderError> {
        let request = |token: String| {
            self.client
                .get(format!("{}{path}", self.base))
                .query(query)
                .bearer_auth(token)
        };
        match self.api.json(request(self.token().await?)).await {
            // Le jeton expire après un mois : on se reconnecte une fois.
            Err(ProviderError::Unauthorized(_)) => {
                *self.session.lock().await = None;
                self.api.json(request(self.token().await?)).await
            }
            result => result,
        }
    }

    async fn all_episodes(
        &self,
        id: &str,
        language: TitleLanguage,
    ) -> Result<Vec<FoundEpisode>, ProviderError> {
        let path = format!("/series/{id}/episodes/default/{}", code(language));
        let mut all = Vec::new();
        for page in 0..MAX_PAGES {
            let page: Envelope<EpisodePage> =
                self.get(&path, &[("page", &page.to_string())]).await?;
            all.extend(page.data.episodes.unwrap_or_default());
            if non_empty(page.links.and_then(|l| l.next)).is_none() {
                break;
            }
        }
        Ok(all)
    }
}

fn to_match(found: Found, wanted: MediaKind, language: TitleLanguage) -> Option<MediaMatch> {
    let translations = found.translations.unwrap_or_default();
    let mut overviews = found.overviews.unwrap_or_default();
    let name = non_empty(found.name);
    let title = translations
        .get(code(language))
        .or_else(|| translations.get("eng"))
        .cloned()
        .or_else(|| name.clone())?;
    let origin = [&found.country, &found.primary_language];
    let asian = is_anime_origin(origin.into_iter().filter_map(|code| code.as_deref()));
    let animated = found
        .genres
        .unwrap_or_default()
        .iter()
        .any(|g| g == "Anime" || g == "Animation");
    let kind = match wanted {
        MediaKind::Movie => MediaKind::Movie,
        _ if asian && animated => MediaKind::Anime,
        _ => MediaKind::Series,
    };
    let original_title = found
        .primary_language
        .and_then(|l| translations.get(&l).cloned())
        .or_else(|| name.clone());
    let aliases = name
        .into_iter()
        .chain(translations.get("eng").cloned())
        .chain(found.aliases.unwrap_or_default())
        .filter(|a| *a != title)
        .collect();
    Some(MediaMatch {
        provider: ProviderId::Tvdb,
        id: found.tvdb_id,
        kind,
        title,
        original_title,
        aliases,
        year: found.year.and_then(|y| y.parse().ok()),
        overview: overviews
            .remove(code(language))
            .or_else(|| non_empty(found.overview)),
        poster_url: non_empty(found.image_url),
    })
}

#[async_trait]
impl MetadataProvider for Tvdb {
    fn id(&self) -> ProviderId {
        ProviderId::Tvdb
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<MediaMatch>, ProviderError> {
        let kind = if query.kind.is_episodic() {
            "series"
        } else {
            "movie"
        };
        let found: Envelope<Option<Vec<Found>>> = self
            .get(
                "/search",
                &[("query", &query.title), ("type", kind), ("limit", "20")],
            )
            .await?;
        Ok(found
            .data
            .unwrap_or_default()
            .into_iter()
            .filter_map(|f| to_match(f, query.kind, query.language))
            .filter(|m| !query.anime_only || m.kind == MediaKind::Anime)
            .collect())
    }

    async fn episodes(
        &self,
        media: &MediaMatch,
        language: TitleLanguage,
    ) -> Result<Vec<Episode>, ProviderError> {
        let mut episodes: Vec<Episode> = self
            .all_episodes(&media.id, language)
            .await?
            .into_iter()
            .filter_map(|e| {
                Some(Episode {
                    season: e.season_number?,
                    number: e.number?,
                    // TVDB écrit 0 quand le numéro absolu est inconnu.
                    absolute: e.absolute_number.filter(|n| *n > 0),
                    title: real_title(e.name),
                })
            })
            .collect();
        if language != TitleLanguage::English
            && (episodes.is_empty() || episodes.iter().any(|e| e.title.is_none()))
        {
            let english = Box::pin(self.episodes(media, TitleLanguage::English)).await?;
            if episodes.is_empty() {
                return Ok(english);
            }
            let mut titles: HashMap<_, _> = english
                .into_iter()
                .map(|e| ((e.season, e.number), e.title))
                .collect();
            for episode in episodes.iter_mut().filter(|e| e.title.is_none()) {
                episode.title = titles.remove(&(episode.season, episode.number)).flatten();
            }
        }
        Ok(episodes)
    }
}
