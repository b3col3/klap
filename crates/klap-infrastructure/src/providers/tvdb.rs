//! `TheTVDB`, lu sur son site public : aucune clé n'est nécessaire.
//!
//! Ces adresses ne sont pas documentées et peuvent changer. Une page dont la
//! forme n'est pas reconnue est donc signalée, jamais prise pour une page vide.

use std::{collections::HashMap, time::Duration};

use async_trait::async_trait;
use klap_application::{MetadataProvider, ProviderError, SearchQuery, TitleLanguage};
use klap_domain::{Episode, Links, MediaKind, MediaMatch, ProviderId};
use reqwest::Client;
use scraper::{ElementRef, Html, Selector};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{http::Api, is_anime_origin, non_empty, real_title};

const SITE: &str = "https://thetvdb.com";
/// Adresse utilisée par la page de recherche du site.
const SEARCH: &str = "https://api4.thetvdb.com/web/search/queries";
const RESULTS: u32 = 20;
/// Fiches lues au plus par recherche pour connaître leurs genres.
const MAX_PAGES: usize = 5;

pub struct Tvdb {
    client: Client,
    site: String,
    search: String,
    api: Api,
}

#[derive(Deserialize)]
struct Answer {
    results: Vec<Page>,
}

#[derive(Deserialize)]
struct Page {
    hits: Vec<Found>,
}

#[derive(Deserialize)]
struct Found {
    /// `series-334824` ou `movie-169`.
    #[serde(rename = "objectID")]
    object: String,
    name: Option<String>,
    year: Option<String>,
    country: Option<String>,
    primary_language: Option<String>,
    overview: Option<String>,
    image_url: Option<String>,
    /// Absents des séries : seule leur fiche les donne.
    genres: Option<Vec<String>>,
    aliases: Option<Vec<String>>,
    translations: Option<HashMap<String, String>>,
    overviews: Option<HashMap<String, String>>,
    remote_ids: Option<Vec<RemoteId>>,
}

#[derive(Deserialize)]
struct RemoteId {
    id: Value,
    #[serde(rename = "sourceName")]
    source: Option<String>,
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

fn section(kind: MediaKind) -> &'static str {
    if kind.is_episodic() {
        "series"
    } else {
        "movie"
    }
}

fn invalid(detail: &str) -> ProviderError {
    ProviderError::Invalid(ProviderId::Tvdb, detail.into())
}

impl Tvdb {
    pub fn new(client: Client) -> Self {
        Self::with_url(client, SITE, SEARCH)
    }

    pub fn with_url(client: Client, site: &str, search: &str) -> Self {
        Self {
            client,
            site: site.to_owned(),
            search: search.to_owned(),
            // Un site, pas une API : on reste discret.
            api: Api::new(ProviderId::Tvdb, Duration::from_secs(1), 5),
        }
    }

    async fn find(&self, query: &str, filters: &str) -> Result<Vec<Found>, ProviderError> {
        let body = json!({ "requests": [{
            "indexName": "TVDB",
            "params": { "query": query, "filters": filters, "hitsPerPage": RESULTS, "page": 0 }
        }] });
        let answer: Answer = self
            .api
            .json(self.client.post(&self.search).json(&body))
            .await?;
        let page = answer.results.into_iter().next();
        Ok(page.ok_or_else(|| invalid("no result list"))?.hits)
    }

    async fn page(&self, path: &str) -> Result<(String, String), ProviderError> {
        let request = self.client.get(format!("{}{path}", self.site));
        let (url, page) = self.api.page(request).await?;
        Ok((url.path().to_owned(), page))
    }

    /// Transforme les réponses, et lit les fiches qui disent seules si une
    /// série asiatique est un anime.
    async fn matches(
        &self,
        found: Vec<Found>,
        kind: MediaKind,
        language: TitleLanguage,
    ) -> Result<Vec<MediaMatch>, ProviderError> {
        let mut pages = 0;
        let mut matches = Vec::new();
        for mut found in found {
            if kind.is_episodic() && found.genres.is_none() && is_asian(&found) && pages < MAX_PAGES
            {
                pages += 1;
                let path = format!("/dereferrer/series/{}", found.id());
                found.genres = Some(read_genres(&self.page(&path).await?.1)?);
            }
            matches.extend(to_match(found, kind, language));
        }
        Ok(matches)
    }
}

impl Found {
    fn id(&self) -> &str {
        self.object.rsplit('-').next().unwrap_or_default()
    }

    fn links(&self) -> Links {
        let find = |name: &str| {
            let ids = self.remote_ids.iter().flatten();
            let mut ids = ids.filter(|r| r.source.as_deref() == Some(name));
            ids.next().and_then(|r| match &r.id {
                Value::String(id) => non_empty(Some(id.clone())),
                Value::Number(id) => Some(id.to_string()),
                _ => None,
            })
        };
        Links {
            tmdb: find("TheMovieDB.com"),
            tvdb: Some(self.id().to_owned()),
            imdb: find("IMDB"),
        }
    }
}

fn is_asian(found: &Found) -> bool {
    let origin = [&found.country, &found.primary_language];
    is_anime_origin(origin.into_iter().filter_map(|code| code.as_deref()))
}

fn to_match(found: Found, wanted: MediaKind, language: TitleLanguage) -> Option<MediaMatch> {
    let (id, links, asian) = (found.id().to_owned(), found.links(), is_asian(&found));
    let translations = found.translations.unwrap_or_default();
    let mut overviews = found.overviews.unwrap_or_default();
    let name = non_empty(found.name);
    let title = translations
        .get(code(language))
        .or_else(|| translations.get("eng"))
        .cloned()
        .or_else(|| name.clone())?;
    let genres = found.genres.unwrap_or_default();
    let animated = genres.iter().any(|g| g == "Anime" || g == "Animation");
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
        id,
        kind,
        title,
        original_title,
        aliases,
        year: found.year.and_then(|y| y.parse().ok()),
        overview: overviews
            .remove(code(language))
            .or_else(|| non_empty(found.overview)),
        poster_url: non_empty(found.image_url),
        links,
    })
}

/// Les sélecteurs sont constants : un échec serait une faute de frappe.
fn selector(css: &str) -> Selector {
    Selector::parse(css).expect("valid selector")
}

fn text(element: ElementRef<'_>) -> String {
    let text: String = element.text().collect();
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn read_genres(page: &str) -> Result<Vec<String>, ProviderError> {
    let page = Html::parse_document(page);
    let (label, link) = (selector("strong"), selector("span a"));
    let block = selector("#series_basic_info li.list-group-item");
    let mut blocks = page.select(&block).peekable();
    if blocks.peek().is_none() {
        return Err(invalid("unknown series page"));
    }
    let genres = blocks.find(|b| b.select(&label).next().is_some_and(|l| text(l) == "Genres"));
    Ok(genres
        .map(|block| block.select(&link).map(text).collect())
        .unwrap_or_default())
}

/// Épisodes d'une page « All Seasons », avec leur titre d'origine.
fn read_episodes(page: &str) -> Result<Vec<Episode>, ProviderError> {
    let page = Html::parse_document(page);
    let (label, link) = (
        selector(".episode-label"),
        selector("a[href*='/episodes/']"),
    );
    let mut episodes = Vec::new();
    for heading in page.select(&selector(".list-group-item-heading")) {
        let Some(label) = heading.select(&label).next().map(text) else {
            continue;
        };
        let link = heading.select(&link).next();
        let id = link
            .and_then(|a| a.value().attr("href")?.rsplit('/').next())
            .filter(|id| !id.is_empty() && id.chars().all(|c| c.is_ascii_digit()));
        let (Some((season, number)), Some(link), Some(id)) = (numbers(&label), link, id) else {
            return Err(invalid(&format!("unknown episode {label}")));
        };
        episodes.push(Episode {
            season,
            number,
            absolute: None,
            title: real_title(Some(text(link))),
            id: Some(id.to_owned()),
            aired: aired(heading),
        });
    }
    if episodes.is_empty() {
        return Err(invalid("no episode list"));
    }
    Ok(episodes)
}

/// Date sous le titre d'un épisode, si elle est connue.
fn aired(heading: ElementRef<'_>) -> Option<String> {
    let block = heading.parent().and_then(ElementRef::wrap)?;
    let lines = selector(".list-inline li");
    block.select(&lines).find_map(|line| date(&text(line)))
}

/// `December 1, 2017` devient `2017-12-01`.
fn date(text: &str) -> Option<String> {
    const MONTHS: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    let (day, year) = text.split_once(", ")?;
    let (month, day) = day.split_once(' ')?;
    let month = MONTHS.iter().position(|m| *m == month)? + 1;
    let (day, year): (u32, u32) = (day.parse().ok()?, year.parse().ok()?);
    Some(format!("{year:04}-{month:02}-{day:02}"))
}

/// `S01E02`, ou `SPECIAL 0x2` pour un épisode hors saison.
fn numbers(label: &str) -> Option<(u32, u32)> {
    let (season, number) = match label.strip_prefix("SPECIAL ") {
        Some(special) => special.split_once('x')?,
        None => label.strip_prefix('S')?.split_once('E')?,
    };
    Some((season.parse().ok()?, number.parse().ok()?))
}

fn read_translation(page: &str, language: TitleLanguage) -> Option<String> {
    let page = Html::parse_document(page);
    let titles: HashMap<&str, &str> = page
        .select(&selector(".change_translation_text[data-language]"))
        .filter_map(|e| {
            Some((
                e.value().attr("data-language")?,
                e.value().attr("data-title")?,
            ))
        })
        .collect();
    [code(language), "eng"]
        .into_iter()
        .find_map(|code| real_title(titles.get(code).map(|t| (*t).to_owned())))
}

#[async_trait]
impl MetadataProvider for Tvdb {
    fn id(&self) -> ProviderId {
        ProviderId::Tvdb
    }

    async fn search(&self, query: &SearchQuery) -> Result<Vec<MediaMatch>, ProviderError> {
        let filters = format!("type:{}", section(query.kind));
        let found = self.find(&query.title, &filters).await?;
        let mut matches = self.matches(found, query.kind, query.language).await?;
        matches.retain(|m| !query.anime_only || m.kind == MediaKind::Anime);
        Ok(matches)
    }

    async fn episodes(
        &self,
        media: &MediaMatch,
        _: TitleLanguage,
    ) -> Result<Vec<Episode>, ProviderError> {
        // L'identifiant renvoie à la fiche, dont l'adresse contient le titre.
        let (series, _) = self
            .page(&format!("/dereferrer/series/{}", media.id))
            .await?;
        if !series.starts_with("/series/") {
            return Err(invalid("unknown series address"));
        }
        let (_, page) = self.page(&format!("{series}/allseasons/official")).await?;
        let mut episodes = read_episodes(&page)?;
        if media.kind == MediaKind::Anime {
            let (_, page) = self.page(&format!("{series}/allseasons/absolute")).await?;
            // Une série sans numérotation absolue n'a pas d'épisodes ici.
            let absolute: HashMap<_, _> = match read_episodes(&page) {
                Ok(list) => list
                    .into_iter()
                    .filter(|e| e.season == 1)
                    .map(|e| (e.id, e.number))
                    .collect(),
                Err(error) => {
                    tracing::warn!(%error, %series, "no absolute numbering");
                    HashMap::new()
                }
            };
            for episode in episodes.iter_mut().filter(|e| e.season > 0) {
                episode.absolute = absolute.get(&episode.id).copied();
            }
        }
        Ok(episodes)
    }

    /// La liste n'a que les titres d'origine : les traductions sont sur la page
    /// de chaque épisode.
    async fn episode_title(
        &self,
        episode: &Episode,
        language: TitleLanguage,
    ) -> Result<Option<String>, ProviderError> {
        let Some(id) = &episode.id else {
            return Ok(episode.title.clone());
        };
        let (_, page) = self.page(&format!("/dereferrer/episode/{id}")).await?;
        Ok(read_translation(&page, language).or_else(|| episode.title.clone()))
    }

    async fn equivalent(
        &self,
        media: &MediaMatch,
        language: TitleLanguage,
    ) -> Result<Option<MediaMatch>, ProviderError> {
        let section = section(media.kind);
        let wanted = media.known_links();
        let mut found = None;
        if let Some(id) = &wanted.tvdb {
            let filters = format!("objectID:{section}-{id}");
            found = self.find("", &filters).await?.into_iter().next();
        } else {
            let titles = [Some(&media.title), media.original_title.as_ref()];
            for title in titles.into_iter().flatten() {
                let hits = self.find(title, &format!("type:{section}")).await?;
                found = hits.into_iter().find(|hit| {
                    let links = hit.links();
                    let same = |a: &Option<String>, b: &Option<String>| a.is_some() && a == b;
                    same(&links.tmdb, &wanted.tmdb) || same(&links.imdb, &wanted.imdb)
                });
                if found.is_some() {
                    break;
                }
            }
        }
        let matches = self
            .matches(found.into_iter().collect(), media.kind, language)
            .await?;
        Ok(matches.into_iter().next())
    }
}
