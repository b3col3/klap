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
}

impl MediaMatch {
    pub fn all_titles(&self) -> impl Iterator<Item = &str> {
        std::iter::once(self.title.as_str())
            .chain(self.original_title.as_deref())
            .chain(self.aliases.iter().map(String::as_str))
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Episode {
    pub season: u32,
    pub number: u32,
    pub absolute: Option<u32>,
    pub title: Option<String>,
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
