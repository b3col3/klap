use std::sync::Arc;

use futures::{Stream, StreamExt, stream};
use klap_domain::{
    Episode, EpisodeIssue, Identification, MediaKind, MediaMatch, ParsedName, ProviderId,
    ReleaseInfo, Verdict, counterpart, judge, normalize, rank, resolve_episodes,
    split_season_suffix,
};

use crate::{EpisodeSource, MetadataProvider, ProviderError, SearchQuery, Settings};

const PARALLEL: usize = 6;
/// Nombre de titres essayés pour un même anime.
const MAX_TITLES: usize = 5;
const ALIAS_THRESHOLD: f64 = 0.85;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ReviewReason {
    NoTitle,
    NoCandidate,
    Uncertain,
    Episode(EpisodeIssue),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Matched(Box<Identification>),
    /// L'utilisateur doit trancher.
    Review {
        reason: ReviewReason,
        candidates: Vec<MediaMatch>,
    },
    Failed(ProviderError),
}

#[derive(Debug, Clone)]
pub struct IdentifyRequest {
    pub parsed: ParsedName,
    /// Vrai si l'utilisateur a lui-même choisi le type.
    pub kind_locked: bool,
    /// Source choisie pour ce fichier ; sinon, celle des réglages.
    pub source: Option<EpisodeSource>,
    /// Ce que le fichier était jusqu'ici. Si la même œuvre est choisie chez une
    /// autre source, ses épisodes y sont retrouvés au lieu d'être relus dans le
    /// nom : les saisons ne sont pas découpées partout pareil.
    pub known: Option<Box<Identification>>,
}

#[derive(Clone)]
pub struct Providers {
    pub tmdb: Arc<dyn MetadataProvider>,
    pub tvdb: Arc<dyn MetadataProvider>,
    pub anilist: Arc<dyn MetadataProvider>,
}

impl Providers {
    fn source(&self, source: EpisodeSource) -> &dyn MetadataProvider {
        match source {
            EpisodeSource::Tmdb => self.tmdb.as_ref(),
            EpisodeSource::Tvdb => self.tvdb.as_ref(),
        }
    }

    fn get(&self, id: ProviderId) -> &dyn MetadataProvider {
        match id {
            ProviderId::Tmdb => self.tmdb.as_ref(),
            ProviderId::Tvdb => self.tvdb.as_ref(),
            ProviderId::AniList => self.anilist.as_ref(),
        }
    }
}

/// Rattache des fichiers à des œuvres, automatiquement ou selon un choix manuel.
#[derive(Clone)]
pub struct IdentifyMedia {
    providers: Providers,
}

impl IdentifyMedia {
    pub fn new(providers: Providers) -> Self {
        Self { providers }
    }

    /// Identifie plusieurs fichiers ; les résultats arrivent dès qu'ils sont prêts.
    pub fn identify_all<K: Send + 'static>(
        &self,
        requests: Vec<(K, IdentifyRequest)>,
        settings: Settings,
    ) -> impl Stream<Item = (K, Outcome)> + Send + 'static {
        let this = self.clone();
        let settings = Arc::new(settings);
        stream::iter(requests)
            .map(move |(key, request)| {
                let this = this.clone();
                let settings = settings.clone();
                async move { (key, this.identify(request, &settings).await) }
            })
            .buffer_unordered(PARALLEL)
    }

    /// Rattache plusieurs fichiers à la même œuvre, choisie par l'utilisateur.
    pub fn confirm_all<K: Send + 'static>(
        &self,
        requests: Vec<(K, IdentifyRequest)>,
        media: MediaMatch,
        settings: Settings,
    ) -> impl Stream<Item = (K, Outcome)> + Send + 'static {
        let this = self.clone();
        let shared = Arc::new((media, settings));
        stream::iter(requests)
            .map(move |(key, request)| {
                let this = this.clone();
                let shared = shared.clone();
                async move {
                    let (media, settings) = &*shared;
                    (key, this.confirm(request, media.clone(), settings).await)
                }
            })
            .buffer_unordered(PARALLEL)
    }

    pub async fn identify(&self, request: IdentifyRequest, settings: &Settings) -> Outcome {
        let parsed = with_season_hint(request.parsed);
        if normalize(&parsed.title).is_empty() {
            return Outcome::Review {
                reason: ReviewReason::NoTitle,
                candidates: vec![],
            };
        }

        let mut titles = vec![parsed.title.clone()];
        let mut anime = None;
        if parsed.kind == MediaKind::Anime {
            match self.recognise_anime(&parsed, settings).await {
                Ok(Some(found)) => {
                    add_aliases(&mut titles, &found);
                    anime = Some(found);
                }
                Ok(None) => {}
                // La source d'épisodes peut suffire : on continue sans AniList.
                Err(error) => tracing::warn!(%error, "anime lookup failed"),
            }
        }

        let chosen = request.source;
        let source = chosen.unwrap_or(settings.source(parsed.kind));
        let source = self.providers.source(source);
        let mut ranked =
            match search_titles(source, &parsed, &titles, request.kind_locked, settings).await {
                Ok(ranked) => ranked,
                Err(error) => return without_source(error, &parsed, anime, request.kind_locked),
            };

        // Une « série » est souvent un anime nommé par son titre japonais, que
        // la source trouve sans le montrer dans ses propres titres.
        if judge(&ranked) == Verdict::Uncertain
            && parsed.kind == MediaKind::Series
            && !request.kind_locked
            && ranked.iter().any(|(_, m)| m.kind == MediaKind::Anime)
        {
            match self.recognise_anime(&parsed, settings).await {
                Ok(Some(found)) => {
                    add_aliases(&mut titles, &found);
                    let found = ranked.into_iter().map(|r| r.1).collect();
                    ranked = rank(&parsed, &titles, found, false);
                }
                Ok(None) => {}
                Err(error) => tracing::warn!(%error, "anime lookup failed"),
            }
        }

        let candidates = |ranked: Vec<(f64, MediaMatch)>| ranked.into_iter().map(|r| r.1).collect();
        match judge(&ranked) {
            Verdict::NoCandidate => Outcome::Review {
                reason: ReviewReason::NoCandidate,
                candidates: anime.into_iter().collect(),
            },
            Verdict::Uncertain => Outcome::Review {
                reason: ReviewReason::Uncertain,
                candidates: candidates(ranked),
            },
            Verdict::Confident => {
                let best = ranked[0].1.clone();
                let request = IdentifyRequest {
                    parsed,
                    kind_locked: request.kind_locked,
                    source: chosen,
                    known: None,
                };
                match self.confirm(request, best, settings).await {
                    Outcome::Review { reason, .. } => Outcome::Review {
                        reason,
                        candidates: candidates(ranked),
                    },
                    outcome => outcome,
                }
            }
        }
    }

    /// Rattache un fichier à l'œuvre choisie.
    pub async fn confirm(
        &self,
        request: IdentifyRequest,
        media: MediaMatch,
        settings: &Settings,
    ) -> Outcome {
        let parsed = with_season_hint(request.parsed);
        let kind = effective_kind(parsed.kind, media.kind, request.kind_locked);
        if !kind.is_episodic() {
            return Outcome::Matched(Box::new(Identification {
                media,
                kind,
                episodes: vec![],
            }));
        }

        // AniList ne fournit pas les titres d'épisodes : les numéros lus suffisent.
        let resolved = if media.provider == ProviderId::AniList {
            numbered_episodes(&parsed).ok_or(EpisodeIssue::NoNumber)
        } else {
            let source = self.providers.get(media.provider);
            let language = settings.title_language;
            let listed = match source.episodes(&media, language).await {
                Ok(listed) => listed,
                Err(error) => return Outcome::Failed(error),
            };
            let known = request.known.filter(|known| {
                known.media.provider != ProviderId::AniList
                    && !known.episodes.is_empty()
                    && known.media.is_linked_to(&media)
            });
            let mut resolved = if let Some(known) = known {
                match self.translate(&known, &media, &listed, settings).await {
                    Ok(resolved) => resolved,
                    Err(error) => return Outcome::Failed(error),
                }
            } else {
                match resolve_episodes(&parsed, &listed) {
                    Err(issue @ EpisodeIssue::NotFound { .. })
                        if media.provider == ProviderId::Tmdb =>
                    {
                        self.through_tvdb(&parsed, &media, &listed, settings)
                            .await
                            .ok_or(issue)
                    }
                    resolved => resolved,
                }
            };
            for episode in resolved.iter_mut().flatten() {
                match source.episode_title(episode, language).await {
                    Ok(title) => episode.title = title,
                    Err(error) => return Outcome::Failed(error),
                }
            }
            resolved
        };
        match resolved {
            Ok(episodes) => Outcome::Matched(Box::new(Identification {
                media,
                kind,
                episodes,
            })),
            Err(issue) => Outcome::Review {
                reason: ReviewReason::Episode(issue),
                candidates: vec![media],
            },
        }
    }

    /// Retrouve la même œuvre chez une autre source, par ses identifiants.
    pub async fn switch_source(
        &self,
        media: &MediaMatch,
        target: ProviderId,
        settings: &Settings,
    ) -> Result<Option<MediaMatch>, ProviderError> {
        let mut media = media.clone();
        media.links = self.providers.get(media.provider).links(&media).await?;
        let found = self
            .providers
            .get(target)
            .equivalent(&media, settings.title_language)
            .await?;
        Ok(found.map(|mut found| {
            found.links = found.known_links().or(media.known_links());
            found
        }))
    }

    /// Retrouve des épisodes déjà reconnus dans la liste d'une autre source.
    async fn translate(
        &self,
        known: &Identification,
        media: &MediaMatch,
        listed: &[Episode],
        settings: &Settings,
    ) -> Result<Result<Vec<Episode>, EpisodeIssue>, ProviderError> {
        let from = self.providers.get(known.media.provider);
        let to = self.providers.get(media.provider);
        let siblings = from.episodes(&known.media, settings.title_language).await?;
        let mut found = Vec::new();
        for episode in &known.episodes {
            let mut same = None;
            if let Some(id) = from.episode_tvdb_id(&known.media, episode).await? {
                same = listed.iter().find(|e| e.id.as_ref() == Some(&id));
                if same.is_none()
                    && let Some(numbers) = to.find_episode(media, &id).await?
                {
                    same = listed.iter().find(|e| (e.season, e.number) == numbers);
                }
            }
            match same.or_else(|| counterpart(episode, &siblings, listed)) {
                Some(episode) => found.push(episode.clone()),
                None => {
                    return Ok(Err(EpisodeIssue::NotFound {
                        season: Some(episode.season),
                        number: episode.number,
                    }));
                }
            }
        }
        Ok(Ok(found))
    }

    /// Numéro inconnu de TMDB : le fichier suit peut-être le découpage de TVDB.
    /// Une panne ne change rien au diagnostic, l'épisode reste introuvable.
    async fn through_tvdb(
        &self,
        parsed: &ParsedName,
        media: &MediaMatch,
        listed: &[Episode],
        settings: &Settings,
    ) -> Option<Vec<Episode>> {
        let attempt = async {
            let linked = self.switch_source(media, ProviderId::Tvdb, settings);
            let Some(tvdb) = linked.await? else {
                return Ok(None);
            };
            let source = self.providers.get(ProviderId::Tvdb);
            let theirs = source.episodes(&tvdb, settings.title_language).await?;
            let Ok(episodes) = resolve_episodes(parsed, &theirs) else {
                return Ok(None);
            };
            let known = Identification {
                kind: tvdb.kind,
                media: tvdb,
                episodes,
            };
            let found = self.translate(&known, media, listed, settings).await?;
            Ok::<_, ProviderError>(found.ok())
        };
        attempt.await.unwrap_or_else(|error| {
            tracing::warn!(%error, "episode not found through TVDB");
            None
        })
    }

    /// Recherche libre, lancée depuis le panneau de détail.
    pub async fn search_manually(
        &self,
        title: &str,
        kind: MediaKind,
        kind_locked: bool,
        source: ProviderId,
        settings: &Settings,
    ) -> Result<Vec<MediaMatch>, ProviderError> {
        let query = SearchQuery {
            title: title.trim().to_owned(),
            kind,
            year: None,
            language: settings.title_language,
            anime_only: kind_locked && kind == MediaKind::Anime,
        };
        let found = match self.providers.get(source).search(&query).await {
            Err(ProviderError::MissingKey(_)) if kind == MediaKind::Anime => {
                self.providers.anilist.search(&query).await
            }
            result => result,
        }?;
        // Le titre saisi remplace celui du fichier, année et numéros compris.
        let typed = ParsedName {
            kind,
            title: query.title,
            year: None,
            season: None,
            episodes: vec![],
            release: ReleaseInfo::default(),
        };
        let ranked = rank(
            &typed,
            std::slice::from_ref(&typed.title),
            found,
            kind_locked,
        );
        Ok(ranked.into_iter().map(|r| r.1).collect())
    }

    async fn recognise_anime(
        &self,
        parsed: &ParsedName,
        settings: &Settings,
    ) -> Result<Option<MediaMatch>, ProviderError> {
        let query = SearchQuery {
            title: parsed.title.clone(),
            kind: MediaKind::Anime,
            year: None,
            language: settings.title_language,
            anime_only: false,
        };
        let found = self.providers.anilist.search(&query).await?;
        // Plusieurs saisons d'une même œuvre se valent ici : seuls leurs titres
        // servent, la décision finale revient à la source d'épisodes.
        Ok(
            rank(parsed, std::slice::from_ref(&parsed.title), found, false)
                .into_iter()
                .next()
                .filter(|(score, _)| *score >= ALIAS_THRESHOLD)
                .map(|(_, media)| media),
        )
    }
}

fn with_season_hint(mut parsed: ParsedName) -> ParsedName {
    if parsed.kind.is_episodic() {
        let (title, season) = split_season_suffix(&parsed.title);
        if season.is_some() && (parsed.season.is_none() || parsed.season == season) {
            parsed.title = title;
            parsed.season = season;
        }
    }
    parsed
}

/// La source distingue mieux que le nom du fichier une série d'un anime.
fn effective_kind(parsed: MediaKind, found: MediaKind, locked: bool) -> MediaKind {
    if !locked && parsed.is_episodic() && found.is_episodic() {
        found
    } else {
        parsed
    }
}

fn add_aliases(titles: &mut Vec<String>, media: &MediaMatch) {
    for title in media.all_titles() {
        let title = split_season_suffix(title).0;
        let known = titles.iter().any(|t| normalize(t) == normalize(&title));
        if !known && !normalize(&title).is_empty() && titles.len() < MAX_TITLES {
            titles.push(title);
        }
    }
}

async fn search_titles(
    source: &dyn MetadataProvider,
    parsed: &ParsedName,
    titles: &[String],
    kind_locked: bool,
    settings: &Settings,
) -> Result<Vec<(f64, MediaMatch)>, ProviderError> {
    let mut found: Vec<MediaMatch> = Vec::new();
    for title in titles {
        let query = SearchQuery {
            title: title.clone(),
            kind: parsed.kind,
            year: parsed.year,
            language: settings.title_language,
            anime_only: kind_locked && parsed.kind == MediaKind::Anime,
        };
        for candidate in source.search(&query).await? {
            if !found.iter().any(|f| f.id == candidate.id) {
                found.push(candidate);
            }
        }
        let ranked = rank(parsed, titles, found.clone(), kind_locked);
        if judge(&ranked) == Verdict::Confident {
            return Ok(ranked);
        }
    }
    Ok(rank(parsed, titles, found, kind_locked))
}

/// Sans clé pour les titres d'épisodes, un anime reconnu par `AniList` et dont
/// la saison est connue reste nommable, simplement sans titre d'épisode.
fn without_source(
    error: ProviderError,
    parsed: &ParsedName,
    anime: Option<MediaMatch>,
    kind_locked: bool,
) -> Outcome {
    match (&error, anime, numbered_episodes(parsed)) {
        (ProviderError::MissingKey(_), Some(mut media), Some(episodes)) => {
            media.title = split_season_suffix(&media.title).0;
            Outcome::Matched(Box::new(Identification {
                kind: effective_kind(parsed.kind, media.kind, kind_locked),
                media,
                episodes,
            }))
        }
        _ => Outcome::Failed(error),
    }
}

fn numbered_episodes(parsed: &ParsedName) -> Option<Vec<Episode>> {
    let season = parsed.season?;
    (!parsed.episodes.is_empty()).then(|| {
        parsed
            .episodes
            .iter()
            .map(|&number| Episode {
                season,
                number,
                absolute: None,
                title: None,
                id: None,
                aired: None,
            })
            .collect()
    })
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashMap,
        sync::{
            Mutex,
            atomic::{AtomicUsize, Ordering},
        },
    };

    use super::*;
    use crate::{CachedProvider, MetadataCache, TitleLanguage};
    use async_trait::async_trait;

    struct Fake {
        id: ProviderId,
        media: Vec<MediaMatch>,
        episodes: Vec<Episode>,
        error: Option<ProviderError>,
        calls: Arc<AtomicUsize>,
        /// Identifiant TVDB d'un épisode et ses numéros chez cette source.
        linked: Vec<(&'static str, (u32, u32))>,
    }

    #[async_trait]
    impl MetadataProvider for Fake {
        fn id(&self) -> ProviderId {
            self.id
        }

        async fn search(&self, query: &SearchQuery) -> Result<Vec<MediaMatch>, ProviderError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            tokio::task::yield_now().await;
            if let Some(error) = &self.error {
                return Err(error.clone());
            }
            let wanted = normalize(&query.title);
            let hit = |m: &&MediaMatch| m.all_titles().any(|t| normalize(t).contains(&wanted));
            Ok(self.media.iter().filter(hit).cloned().collect())
        }

        async fn episodes(
            &self,
            _: &MediaMatch,
            _: TitleLanguage,
        ) -> Result<Vec<Episode>, ProviderError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            Ok(self.episodes.clone())
        }

        async fn equivalent(
            &self,
            media: &MediaMatch,
            _: TitleLanguage,
        ) -> Result<Option<MediaMatch>, ProviderError> {
            Ok(self.media.iter().find(|m| m.title == media.title).cloned())
        }

        async fn episode_tvdb_id(
            &self,
            _: &MediaMatch,
            episode: &Episode,
        ) -> Result<Option<String>, ProviderError> {
            let numbers = (episode.season, episode.number);
            let linked = self.linked.iter().find(|(_, n)| *n == numbers);
            Ok(episode.id.clone().or(linked.map(|(id, _)| (*id).into())))
        }

        async fn find_episode(
            &self,
            _: &MediaMatch,
            tvdb_id: &str,
        ) -> Result<Option<(u32, u32)>, ProviderError> {
            let linked = self.linked.iter().find(|(id, _)| *id == tvdb_id);
            Ok(linked.map(|(_, numbers)| *numbers))
        }
    }

    #[derive(Default)]
    struct MemoryCache(Mutex<HashMap<String, String>>);

    impl MetadataCache for MemoryCache {
        fn get(&self, key: &str) -> Option<String> {
            self.0.lock().unwrap().get(key).cloned()
        }
        fn put(&self, key: &str, value: &str) {
            self.0.lock().unwrap().insert(key.into(), value.into());
        }
    }

    fn media(provider: ProviderId, title: &str, aliases: &[&str], kind: MediaKind) -> MediaMatch {
        MediaMatch {
            provider,
            id: title.into(),
            kind,
            title: title.into(),
            original_title: None,
            aliases: aliases.iter().map(|a| (*a).into()).collect(),
            year: None,
            overview: None,
            poster_url: None,
            links: klap_domain::Links::default(),
        }
    }

    fn fake(id: ProviderId, media: Vec<MediaMatch>) -> Fake {
        let episodes = (1..=3)
            .flat_map(|s| (1..=10).map(move |n| (s, n)))
            .map(|(season, number)| Episode {
                season,
                number,
                absolute: None,
                title: Some(format!("{season}x{number}")),
                id: None,
                aired: None,
            })
            .collect();
        Fake {
            id,
            media,
            episodes,
            error: None,
            calls: Arc::default(),
            linked: vec![],
        }
    }

    fn use_case(tmdb: Fake, anilist: Fake) -> IdentifyMedia {
        IdentifyMedia::new(Providers {
            tmdb: Arc::new(tmdb),
            tvdb: Arc::new(fake(ProviderId::Tvdb, vec![])),
            anilist: Arc::new(anilist),
        })
    }

    fn request(kind: MediaKind, title: &str, season: Option<u32>, episode: u32) -> IdentifyRequest {
        IdentifyRequest {
            parsed: ParsedName {
                kind,
                title: title.into(),
                year: None,
                season,
                episodes: vec![episode],
                release: ReleaseInfo::default(),
            },
            kind_locked: false,
            source: None,
            known: None,
        }
    }

    fn matched(outcome: Outcome) -> (String, MediaKind, u32, u32) {
        match outcome {
            Outcome::Matched(i) => (
                i.media.title,
                i.kind,
                i.episodes[0].season,
                i.episodes[0].number,
            ),
            other => panic!("{other:?}"),
        }
    }

    #[tokio::test]
    async fn finds_an_anime_through_its_aliases() {
        let tmdb = media(
            ProviderId::Tmdb,
            "L'Attaque des Titans",
            &["進撃の巨人"],
            MediaKind::Anime,
        );
        let anilist = media(
            ProviderId::AniList,
            "Shingeki no Kyojin",
            &["進撃の巨人"],
            MediaKind::Anime,
        );
        let app = use_case(
            fake(ProviderId::Tmdb, vec![tmdb]),
            fake(ProviderId::AniList, vec![anilist]),
        );
        let settings = Settings::default();
        let absolute = request(MediaKind::Anime, "Shingeki no Kyojin", None, 12);
        assert_eq!(
            matched(app.identify(absolute, &settings).await),
            ("L'Attaque des Titans".into(), MediaKind::Anime, 2, 2)
        );
        let suffix = request(MediaKind::Anime, "Shingeki no Kyojin S3", None, 2);
        assert_eq!(matched(app.identify(suffix, &settings).await).2, 3);
    }

    #[tokio::test]
    async fn a_series_found_as_anime_changes_kind_unless_locked() {
        let naruto = || media(ProviderId::Tmdb, "Naruto", &[], MediaKind::Anime);
        let app = use_case(
            fake(ProviderId::Tmdb, vec![naruto()]),
            fake(ProviderId::AniList, vec![]),
        );
        let mut request = request(MediaKind::Series, "Naruto", Some(1), 1);
        let settings = Settings::default();
        assert_eq!(
            matched(app.identify(request.clone(), &settings).await).1,
            MediaKind::Anime
        );
        request.kind_locked = true;
        assert_eq!(
            matched(app.identify(request, &settings).await).1,
            MediaKind::Series
        );
    }

    #[tokio::test]
    async fn the_only_result_is_accepted_without_its_subtitle() {
        let title = "Hell Mode: The Hardcore Gamer Dominates in Another World";
        let app = use_case(
            fake(
                ProviderId::Tmdb,
                vec![media(ProviderId::Tmdb, title, &[], MediaKind::Anime)],
            ),
            fake(ProviderId::AniList, vec![]),
        );
        let request = request(MediaKind::Series, "Hell Mode", Some(1), 1);
        assert_eq!(
            matched(app.identify(request, &Settings::default()).await),
            (title.into(), MediaKind::Anime, 1, 1)
        );
    }

    #[tokio::test]
    async fn doubtful_cases_go_to_review() {
        let twins = vec![
            media(ProviderId::Tmdb, "Shameless", &[], MediaKind::Series),
            MediaMatch {
                id: "2".into(),
                ..media(ProviderId::Tmdb, "Shameless", &[], MediaKind::Series)
            },
        ];
        let app = use_case(
            fake(ProviderId::Tmdb, twins),
            fake(ProviderId::AniList, vec![]),
        );
        let outcome = app
            .identify(
                request(MediaKind::Series, "Shameless", Some(1), 1),
                &Settings::default(),
            )
            .await;
        assert!(matches!(
            outcome,
            Outcome::Review { reason: ReviewReason::Uncertain, candidates } if candidates.len() == 2
        ));

        let one = media(ProviderId::Tmdb, "Dark", &[], MediaKind::Series);
        let app = use_case(
            fake(ProviderId::Tmdb, vec![one]),
            fake(ProviderId::AniList, vec![]),
        );
        let outcome = app
            .identify(
                request(MediaKind::Series, "Dark", Some(9), 1),
                &Settings::default(),
            )
            .await;
        assert!(matches!(
            outcome,
            Outcome::Review { reason: ReviewReason::Episode(_), candidates } if candidates.len() == 1
        ));
    }

    #[tokio::test]
    async fn anilist_is_enough_without_a_key_when_the_season_is_known() {
        let missing = || Fake {
            error: Some(ProviderError::MissingKey(ProviderId::Tmdb)),
            ..fake(ProviderId::Tmdb, vec![])
        };
        let frieren = || {
            fake(
                ProviderId::AniList,
                vec![media(ProviderId::AniList, "Frieren", &[], MediaKind::Anime)],
            )
        };
        let app = use_case(missing(), frieren());
        let settings = Settings::default();
        let known = app.identify(request(MediaKind::Anime, "Frieren", Some(1), 5), &settings);
        assert_eq!(matched(known.await).3, 5);
        let unknown = app.identify(request(MediaKind::Anime, "Frieren", None, 5), &settings);
        assert!(matches!(
            unknown.await,
            Outcome::Failed(ProviderError::MissingKey(_))
        ));
    }

    #[tokio::test]
    async fn a_whole_season_costs_two_requests() {
        let provider = fake(
            ProviderId::Tmdb,
            vec![media(ProviderId::Tmdb, "Dark", &[], MediaKind::Series)],
        );
        let calls = provider.calls.clone();
        let app = IdentifyMedia::new(Providers {
            tmdb: Arc::new(CachedProvider::new(
                provider,
                Arc::new(MemoryCache::default()),
            )),
            tvdb: Arc::new(fake(ProviderId::Tvdb, vec![])),
            anilist: Arc::new(fake(ProviderId::AniList, vec![])),
        });
        let requests = (1..=10)
            .map(|n| (n, request(MediaKind::Series, "Dark", Some(1), n)))
            .collect();
        let results: Vec<_> = app
            .identify_all(requests, Settings::default())
            .collect()
            .await;
        assert_eq!(results.len(), 10);
        for (n, outcome) in results {
            assert_eq!(matched(outcome).3, n);
        }
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn manual_results_are_sorted_by_likeness() {
        let titles = ["Planet Dune", "Dune: Part Two", "Dune"];
        let films = titles.map(|t| media(ProviderId::Tmdb, t, &[], MediaKind::Movie));
        let app = use_case(
            fake(ProviderId::Tmdb, films.to_vec()),
            fake(ProviderId::AniList, vec![]),
        );
        let found = app
            .search_manually(
                " dune ",
                MediaKind::Movie,
                true,
                ProviderId::Tmdb,
                &Settings::default(),
            )
            .await
            .unwrap();
        assert_eq!(found[0].title, "Dune");
    }

    #[tokio::test]
    async fn one_choice_for_a_series_costs_one_request() {
        let provider = fake(ProviderId::Tmdb, vec![]);
        let calls = provider.calls.clone();
        let app = IdentifyMedia::new(Providers {
            tmdb: Arc::new(CachedProvider::new(
                provider,
                Arc::new(MemoryCache::default()),
            )),
            tvdb: Arc::new(fake(ProviderId::Tvdb, vec![])),
            anilist: Arc::new(fake(ProviderId::AniList, vec![])),
        });
        // La source ne connaît que 10 épisodes par saison.
        let requests = (1..=12)
            .map(|n| (n, request(MediaKind::Series, "Shameless", Some(2), n)))
            .collect();
        let choice = media(ProviderId::Tmdb, "Shameless", &[], MediaKind::Series);
        let results: Vec<_> = app
            .confirm_all(requests, choice, Settings::default())
            .collect()
            .await;
        assert_eq!(results.len(), 12);
        for (n, outcome) in results {
            if n <= 10 {
                assert_eq!(matched(outcome).3, n);
            } else {
                assert!(matches!(
                    outcome,
                    Outcome::Review {
                        reason: ReviewReason::Episode(_),
                        ..
                    }
                ));
            }
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    /// Bleach : la saison 17 de TVDB est la saison 2 de TMDB.
    fn bleach() -> IdentifyMedia {
        let episode = |season, number, id: Option<&str>, date: &str| Episode {
            season,
            number,
            absolute: None,
            title: Some(format!("{season}x{number}")),
            id: id.map(Into::into),
            aired: Some(date.into()),
        };
        let source = |id, episodes, linked| Fake {
            episodes,
            linked,
            ..fake(id, vec![media(id, "Bleach", &[], MediaKind::Anime)])
        };
        let tmdb = vec![
            episode(1, 1, None, "2004-10-05"),
            episode(1, 2, None, "2005-03-01"),
            episode(2, 1, None, "2022-10-11"),
            episode(2, 2, None, "2022-10-18"),
            episode(2, 3, None, "2022-10-25"),
        ];
        let tvdb = vec![
            episode(1, 1, Some("a"), "2004-10-05"),
            episode(2, 1, Some("b"), "2005-03-01"),
            // Dates décalées : seul l'identifiant relie ces deux épisodes.
            episode(17, 1, Some("c"), "2022-10-10"),
            episode(17, 2, Some("d"), "2022-10-18"),
            episode(17, 3, Some("e"), "2022-10-24"),
        ];
        IdentifyMedia::new(Providers {
            tmdb: Arc::new(source(ProviderId::Tmdb, tmdb, vec![("c", (2, 1))])),
            tvdb: Arc::new(source(ProviderId::Tvdb, tvdb, vec![])),
            anilist: Arc::new(fake(ProviderId::AniList, vec![])),
        })
    }

    #[tokio::test]
    async fn a_number_unknown_to_tmdb_is_looked_up_through_tvdb() {
        let (app, settings) = (bleach(), Settings::default());
        let find = async |season, number| {
            let request = request(MediaKind::Series, "Bleach", Some(season), number);
            app.identify(request, &settings).await
        };
        let found = |outcome| {
            let (title, _, season, number) = matched(outcome);
            (title, season, number)
        };
        assert_eq!(found(find(17, 1).await), ("Bleach".into(), 2, 1), "by id");
        assert_eq!(found(find(17, 2).await), ("Bleach".into(), 2, 2), "by date");
        for (season, number) in [(17, 3), (17, 9), (5, 1)] {
            assert!(
                matches!(
                    find(season, number).await,
                    Outcome::Review {
                        reason: ReviewReason::Episode(EpisodeIssue::NotFound { .. }),
                        ..
                    }
                ),
                "{season}x{number}"
            );
        }
    }

    #[tokio::test]
    async fn changing_source_keeps_the_same_episode() {
        let (app, settings) = (bleach(), Settings::default());
        // « S02E01 » existe des deux côtés, mais désigne deux épisodes.
        for (from, to, start, expected) in [
            (ProviderId::Tvdb, ProviderId::Tmdb, (2, 1), (1, 2)),
            (ProviderId::Tvdb, ProviderId::Tmdb, (17, 1), (2, 1)),
            (ProviderId::Tmdb, ProviderId::Tvdb, (2, 1), (17, 1)),
            (ProviderId::Tmdb, ProviderId::Tvdb, (2, 2), (17, 2)),
        ] {
            let mut request = request(MediaKind::Anime, "Bleach", Some(start.0), start.1);
            let work = media(from, "Bleach", &[], MediaKind::Anime);
            let known = app.confirm(request.clone(), work.clone(), &settings).await;
            let Outcome::Matched(known) = known else {
                panic!("{known:?}")
            };
            request.known = Some(known);
            let other = app.switch_source(&work, to, &settings).await;
            let outcome = app.confirm(request, other.unwrap().unwrap(), &settings);
            let (_, _, season, number) = matched(outcome.await);
            assert_eq!((season, number), expected, "{from} {start:?}");
        }
    }

    #[tokio::test]
    async fn a_series_known_by_its_japanese_title_is_confirmed_by_anilist() {
        // La source trouve l'œuvre par un titre qu'elle ne montre pas.
        struct Hidden(Fake);
        #[async_trait]
        impl MetadataProvider for Hidden {
            fn id(&self) -> ProviderId {
                self.0.id
            }
            async fn search(&self, _: &SearchQuery) -> Result<Vec<MediaMatch>, ProviderError> {
                Ok(self.0.media.clone())
            }
            async fn episodes(
                &self,
                media: &MediaMatch,
                language: TitleLanguage,
            ) -> Result<Vec<Episode>, ProviderError> {
                self.0.episodes(media, language).await
            }
        }
        let youjo = |error: Option<ProviderError>| {
            let tanya =
                |provider, title: &str| media(provider, title, &["幼女戦記"], MediaKind::Anime);
            let tmdb = vec![tanya(ProviderId::Tmdb, "Saga of Tanya the Evil")];
            let anilist = Fake {
                error,
                ..fake(
                    ProviderId::AniList,
                    vec![tanya(ProviderId::AniList, "Youjo Senki")],
                )
            };
            let calls = anilist.calls.clone();
            let app = IdentifyMedia::new(Providers {
                tmdb: Arc::new(Hidden(fake(ProviderId::Tmdb, tmdb))),
                tvdb: Arc::new(fake(ProviderId::Tvdb, vec![])),
                anilist: Arc::new(anilist),
            });
            (app, calls)
        };
        let settings = Settings::default();
        let file = |title| request(MediaKind::Series, title, Some(2), 4);
        let uncertain = |outcome| {
            matches!(
                outcome,
                Outcome::Review { reason: ReviewReason::Uncertain, candidates }
                    if candidates.len() == 1
            )
        };

        let (app, calls) = youjo(None);
        assert_eq!(
            matched(app.identify(file("Youjo Senki"), &settings).await),
            ("Saga of Tanya the Evil".into(), MediaKind::Anime, 2, 4)
        );
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert!(uncertain(app.identify(file("Dreamland"), &settings).await));

        let (app, calls) = youjo(None);
        matched(
            app.identify(file("Saga of Tanya the Evil"), &settings)
                .await,
        );
        let locked = IdentifyRequest {
            kind_locked: true,
            ..file("Youjo Senki")
        };
        assert!(uncertain(app.identify(locked, &settings).await));
        assert_eq!(calls.load(Ordering::SeqCst), 0, "not needed or not wanted");

        let (app, _) = youjo(Some(ProviderError::RateLimited(ProviderId::AniList)));
        assert!(uncertain(
            app.identify(file("Youjo Senki"), &settings).await
        ));
    }
}
