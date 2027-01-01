use std::time::Duration;

use async_trait::async_trait;
use klap_application::{MetadataProvider, ProviderError, SearchQuery, TitleLanguage};
use klap_domain::{Episode, Links, MediaKind, MediaMatch, ProviderId};
use reqwest::Client;
use serde::Deserialize;
use serde_json::json;

use super::{http::Api, non_empty};

const URL: &str = "https://graphql.anilist.co";
const QUERY: &str = "query ($search: String) {
  Page(perPage: 10) {
    media(search: $search, type: ANIME) {
      id
      title { romaji english native }
      synonyms
      startDate { year }
      description(asHtml: false)
      coverImage { large }
    }
  }
}";

/// Reconnaît les animes et leurs titres alternatifs. Aucune clé n'est requise.
pub struct AniList {
    client: Client,
    url: String,
    api: Api,
}

#[derive(Deserialize)]
struct Response {
    data: Data,
}

#[derive(Deserialize)]
struct Data {
    #[serde(rename = "Page")]
    page: Page,
}

#[derive(Deserialize)]
struct Page {
    media: Vec<Media>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Media {
    id: u64,
    title: Titles,
    #[serde(default)]
    synonyms: Vec<String>,
    start_date: Option<StartDate>,
    description: Option<String>,
    cover_image: Option<Cover>,
}

#[derive(Deserialize)]
struct Titles {
    romaji: Option<String>,
    english: Option<String>,
    native: Option<String>,
}

#[derive(Deserialize)]
struct StartDate {
    year: Option<i32>,
}

#[derive(Deserialize)]
struct Cover {
    large: Option<String>,
}

impl AniList {
    pub fn new(client: Client) -> Self {
        Self::with_url(client, URL)
    }

    pub fn with_url(client: Client, url: &str) -> Self {
        Self {
            client,
            url: url.to_owned(),
            // L'API annonce 90 requêtes par minute, mais souvent 30 en pratique.
            api: Api::new(ProviderId::AniList, Duration::from_millis(2100), 5),
        }
    }
}

fn to_match(media: Media) -> Option<MediaMatch> {
    let Titles {
        romaji,
        english,
        native,
    } = media.title;
    let (romaji, english) = (non_empty(romaji), non_empty(english));
    let title = english.clone().or_else(|| romaji.clone())?;
    let aliases = romaji
        .into_iter()
        .chain(media.synonyms)
        .filter(|t| *t != title)
        .collect();
    Some(MediaMatch {
        provider: ProviderId::AniList,
        id: media.id.to_string(),
        kind: MediaKind::Anime,
        title,
        original_title: non_empty(native),
        aliases,
        year: media.start_date.and_then(|d| d.year),
        overview: non_empty(media.description.map(|d| strip_tags(&d))),
        poster_url: media.cover_image.and_then(|c| c.large),
        links: Links::default(),
    })
}

/// AniList laisse quelques balises HTML dans ses résumés.
fn strip_tags(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(start) = rest.find('<') {
        let Some(length) = rest[start..].find('>') else {
            break;
        };
        plain.push_str(&rest[..start]);
        rest = &rest[start + length + 1..];
    }
    plain.push_str(rest);
    plain
}

#[async_trait]
impl MetadataProvider for AniList {
    fn id(&self) -> ProviderId {
        ProviderId::AniList
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<MediaMatch>, ProviderError> {
        let body = json!({ "query": QUERY, "variables": { "search": query.title } });
        let response: Response = self
            .api
            .json(self.client.post(&self.url).json(&body))
            .await?;
        Ok(response
            .data
            .page
            .media
            .into_iter()
            .filter_map(to_match)
            .collect())
    }

    /// `AniList` ne publie pas de liste d'épisodes fiable.
    async fn episodes(
        &self,
        _: &MediaMatch,
        _: TitleLanguage,
    ) -> Result<Vec<Episode>, ProviderError> {
        Ok(vec![])
    }
}

#[cfg(test)]
mod tests {
    use super::strip_tags;

    #[test]
    fn overviews_lose_their_html_tags() {
        assert_eq!(strip_tags("Un <i>mage</i>.<br><br>Fin"), "Un mage.Fin");
        assert_eq!(strip_tags("1 < 2"), "1 < 2");
    }
}
