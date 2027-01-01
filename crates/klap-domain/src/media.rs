use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Movie,
    Series,
    Anime,
}

impl MediaKind {
    pub const ALL: [Self; 3] = [Self::Movie, Self::Series, Self::Anime];

    pub fn is_episodic(self) -> bool {
        self != Self::Movie
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProviderId {
    Tmdb,
    Tvdb,
    AniList,
}

impl ProviderId {
    pub fn label(self) -> &'static str {
        match self {
            Self::Tmdb => "TMDB",
            Self::Tvdb => "TVDB",
            Self::AniList => "AniList",
        }
    }
}

/// Vidéo trouvée sur le disque, avec les fichiers qui doivent la suivre.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaFile {
    pub path: PathBuf,
    pub size: u64,
    /// Sous-titres et `.nfo` portant le même nom que la vidéo.
    pub companions: Vec<PathBuf>,
}

impl MediaFile {
    pub fn file_name(&self) -> String {
        file_name(&self.path)
    }
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default()
}

/// Caractéristiques techniques lues dans le nom du fichier.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ReleaseInfo {
    pub resolution: Option<String>,
    pub source: Option<String>,
    pub codec: Option<String>,
    pub group: Option<String>,
}

/// Ce que le nom du fichier laisse deviner, avant toute recherche en ligne.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedName {
    pub kind: MediaKind,
    pub title: String,
    pub year: Option<i32>,
    /// Absente : la numérotation des épisodes est considérée comme absolue.
    pub season: Option<u32>,
    pub episodes: Vec<u32>,
    pub release: ReleaseInfo,
}

/// Identifiants d'une même œuvre chez plusieurs sources.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Links {
    pub tmdb: Option<String>,
    pub tvdb: Option<String>,
    pub imdb: Option<String>,
}

impl Links {
    /// Complète ces identifiants par ceux d'une autre source.
    pub fn or(self, other: Self) -> Self {
        Self {
            tmdb: self.tmdb.or(other.tmdb),
            tvdb: self.tvdb.or(other.tvdb),
            imdb: self.imdb.or(other.imdb),
        }
    }
}

/// Œuvre proposée par une source de métadonnées.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MediaMatch {
    pub provider: ProviderId,
    pub id: String,
    pub kind: MediaKind,
    pub title: String,
    pub original_title: Option<String>,
    #[serde(default)]
    pub aliases: Vec<String>,
    pub year: Option<i32>,
    pub overview: Option<String>,
    pub poster_url: Option<String>,
    #[serde(default)]
    pub links: Links,
}

impl MediaMatch {
    /// Vrai pour deux réponses de la même source sur la même œuvre.
    pub fn is_same(&self, other: &Self) -> bool {
        self.provider == other.provider && self.id == other.id
    }

    /// Vrai si les identifiants désignent la même œuvre chez deux sources.
    pub fn is_linked_to(&self, other: &Self) -> bool {
        let same = |a: Option<String>, b: Option<String>| a.is_some() && a == b;
        let (a, b) = (self.known_links(), other.known_links());
        self.provider != other.provider && (same(a.tmdb, b.tmdb) || same(a.tvdb, b.tvdb))
    }

    /// Page publique de l'œuvre sur le site de sa source.
    pub fn page_url(&self) -> String {
        let (movie, id) = (self.kind == MediaKind::Movie, &self.id);
        match self.provider {
            ProviderId::Tmdb => {
                let kind = if movie { "movie" } else { "tv" };
                format!("https://www.themoviedb.org/{kind}/{id}")
            }
            ProviderId::Tvdb => {
                let kind = if movie { "movie" } else { "series" };
                format!("https://thetvdb.com/dereferrer/{kind}/{id}")
            }
            // Les films d'animation y ont la même adresse que les séries.
            ProviderId::AniList => format!("https://anilist.co/anime/{id}"),
        }
    }

    pub fn all_titles(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.title.as_str())
            .chain(self.original_title.as_deref())
            .chain(self.aliases.iter().map(String::as_str))
    }

    /// Identifiants connus, y compris celui de la source elle-même.
    pub fn known_links(&self) -> Links {
        let mut links = self.links.clone();
        match self.provider {
            ProviderId::Tmdb => links.tmdb = Some(self.id.clone()),
            ProviderId::Tvdb => links.tvdb = Some(self.id.clone()),
            ProviderId::AniList => {}
        }
        links
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Episode {
    pub season: u32,
    pub number: u32,
    pub absolute: Option<u32>,
    pub title: Option<String>,
    /// Identifiant de l'épisode chez sa source, si elle en a besoin.
    #[serde(default)]
    pub id: Option<String>,
    /// Date de première diffusion, `AAAA-MM-JJ`.
    #[serde(default)]
    pub aired: Option<String>,
}

/// Fichier rattaché avec certitude à une œuvre (et à ses épisodes).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identification {
    pub media: MediaMatch,
    pub kind: MediaKind,
    pub episodes: Vec<Episode>,
}

impl std::fmt::Display for ProviderId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_source_has_its_page() {
        let page = |provider, kind| {
            MediaMatch {
                provider,
                id: "7".into(),
                kind,
                title: String::new(),
                original_title: None,
                aliases: vec![],
                year: None,
                overview: None,
                poster_url: None,
                links: Links::default(),
            }
            .page_url()
        };
        use MediaKind::{Anime, Movie, Series};
        for (provider, kind, expected) in [
            (
                ProviderId::Tmdb,
                Movie,
                "https://www.themoviedb.org/movie/7",
            ),
            (ProviderId::Tmdb, Anime, "https://www.themoviedb.org/tv/7"),
            (
                ProviderId::Tvdb,
                Movie,
                "https://thetvdb.com/dereferrer/movie/7",
            ),
            (
                ProviderId::Tvdb,
                Series,
                "https://thetvdb.com/dereferrer/series/7",
            ),
            (ProviderId::AniList, Movie, "https://anilist.co/anime/7"),
            (ProviderId::AniList, Anime, "https://anilist.co/anime/7"),
        ] {
            assert_eq!(page(provider, kind), expected);
        }
    }
}
