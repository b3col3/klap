use std::path::{Path, PathBuf};

use async_trait::async_trait;
use klap_domain::{
    Episode, Links, MediaFile, MediaKind, MediaMatch, ParsedName, ProviderId, Track, TrackEdit,
    VideoTags,
};
use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::{Settings, TitleLanguage};

/// Échec d'une opération locale (disque, réglages, trousseau).
#[derive(Debug, Clone, PartialEq, Eq, Error)]
#[error("{0}")]
pub struct PortError(pub String);

impl PortError {
    pub fn new(error: impl std::fmt::Display) -> Self {
        Self(error.to_string())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ProviderError {
    #[error("{0}: missing API key")]
    MissingKey(ProviderId),
    #[error("{0}: API key rejected")]
    Unauthorized(ProviderId),
    #[error("{0}: too many requests")]
    RateLimited(ProviderId),
    #[error("{0}: {1}")]
    Network(ProviderId, String),
    #[error("{0}: unexpected response ({1})")]
    Invalid(ProviderId, String),
}

pub trait MediaScanner: Send + Sync {
    /// Sans `subfolders`, seules les vidéos placées directement dans `root`.
    fn scan(&self, root: &Path, subfolders: bool) -> Result<Vec<MediaFile>, PortError>;
}

pub trait NameParser: Send + Sync {
    /// `path` est relatif au dossier analysé : les dossiers parents portent
    /// souvent le titre de la série.
    fn parse(&self, path: &Path) -> ParsedName;
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SearchQuery {
    pub title: String,
    pub kind: MediaKind,
    pub year: Option<i32>,
    pub language: TitleLanguage,
    /// L'utilisateur veut un anime : les autres œuvres sont écartées.
    pub anime_only: bool,
}

#[async_trait]
pub trait MetadataProvider: Send + Sync {
    fn id(&self) -> ProviderId;

    async fn search(&self, query: &SearchQuery) -> Result<Vec<MediaMatch>, ProviderError>;

    /// Tous les épisodes de l'œuvre, épisodes spéciaux (saison 0) compris.
    async fn episodes(
        &self,
        media: &MediaMatch,
        language: TitleLanguage,
    ) -> Result<Vec<Episode>, ProviderError>;

    /// Titre d'un épisode dans la langue voulue. À redéfinir si la liste des
    /// épisodes ne contient pas les traductions.
    async fn episode_title(
        &self,
        episode: &Episode,
        _language: TitleLanguage,
    ) -> Result<Option<String>, ProviderError> {
        Ok(episode.title.clone())
    }

    /// Identifiants de l'œuvre chez les autres sources.
    async fn links(&self, media: &MediaMatch) -> Result<Links, ProviderError> {
        Ok(media.known_links())
    }

    /// La même œuvre chez cette source, d'après ses identifiants et jamais
    /// d'après son seul titre.
    async fn equivalent(
        &self,
        _media: &MediaMatch,
        _language: TitleLanguage,
    ) -> Result<Option<MediaMatch>, ProviderError> {
        Ok(None)
    }

    /// Identifiant TVDB d'un épisode de cette source. TVDB sert de repère
    /// commun : c'est le seul que les deux sources connaissent.
    async fn episode_tvdb_id(
        &self,
        _media: &MediaMatch,
        episode: &Episode,
    ) -> Result<Option<String>, ProviderError> {
        Ok(episode.id.clone())
    }

    /// Saison et numéro, chez cette source, d'un épisode désigné par son
    /// identifiant TVDB.
    async fn find_episode(
        &self,
        _media: &MediaMatch,
        _tvdb_id: &str,
    ) -> Result<Option<(u32, u32)>, ProviderError> {
        Ok(None)
    }
}

/// Un cache défaillant ne doit jamais bloquer : les erreurs restent internes.
pub trait MetadataCache: Send + Sync {
    fn get(&self, key: &str) -> Option<String>;
    fn put(&self, key: &str, value: &str);
}

pub trait FileMover: Send + Sync {
    /// Vrai si `destination` existe et n'est pas le même fichier que `source`.
    fn is_occupied(&self, destination: &Path, source: &Path) -> bool;
    fn exists(&self, path: &Path) -> bool;
    /// Déplace un fichier. Échoue si la destination existe déjà.
    fn rename(&self, from: &Path, to: &Path) -> Result<(), PortError>;
    /// Crée les dossiers manquants et retourne ceux qui ont été créés, parents d'abord.
    fn create_dirs(&self, path: &Path) -> Result<Vec<PathBuf>, PortError>;
    /// Supprime un dossier s'il est vide ; ne fait rien sinon.
    fn remove_dir_if_empty(&self, path: &Path);
}

/// Ce que contient une vidéo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VideoContent {
    /// Pistes audio et sous-titres.
    pub tracks: Vec<Track>,
    pub tags: VideoTags,
}

pub trait TrackReader: Send + Sync {
    /// `None` : format non pris en charge.
    fn read(&self, video: &Path) -> Result<Option<VideoContent>, PortError>;
}

pub trait TrackWriter: Send + Sync {
    /// Écrit dans `output` une copie contrôlée de `source`, sans réencodage.
    /// Sans `tags`, les métadonnées sont recopiées.
    /// En cas d'échec, `output` n'existe plus et `source` n'a pas changé.
    ///
    /// `progress` reçoit une part de 0 à 1 et retourne faux pour arrêter.
    fn write(
        &self,
        source: &Path,
        output: &Path,
        edit: &TrackEdit,
        tags: Option<&VideoTags>,
        progress: &dyn Fn(f32) -> bool,
    ) -> Result<(), PortError>;
    /// Supprime une copie produite par [`Self::write`].
    fn discard(&self, output: &Path);
}

/// Présence de Klap dans le menu des applications.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MenuState {
    /// Le système ou l'installateur s'en charge.
    Unavailable,
    Absent,
    Installed,
    /// Le lanceur désigne un autre emplacement ou une ancienne version.
    Outdated,
    /// Un lanceur du même nom vient d'ailleurs : ne pas y toucher.
    Foreign,
}

pub trait AppMenu: Send + Sync {
    fn state(&self) -> MenuState;
    /// Ajoute le lanceur ou le met à jour.
    fn install(&self) -> Result<(), PortError>;
    fn remove(&self) -> Result<(), PortError>;
}

pub trait Trash: Send + Sync {
    /// Met un fichier à la corbeille du système, d'où il peut être repris.
    fn send(&self, path: &Path) -> Result<(), PortError>;
    /// Supprime un fichier, sans retour possible.
    fn delete(&self, path: &Path) -> Result<(), PortError>;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "event", rename_all = "snake_case")]
pub enum JournalEvent {
    Started {
        batch: u64,
    },
    /// Écrit avant le déplacement, pour survivre à une interruption.
    Planned {
        batch: u64,
        step: usize,
        from: PathBuf,
        to: PathBuf,
    },
    Done {
        batch: u64,
        step: usize,
    },
    /// Le déplacement n'a pas eu lieu, ou a été annulé.
    Reverted {
        batch: u64,
        step: usize,
    },
    DirCreated {
        batch: u64,
        path: PathBuf,
    },
    Undone {
        batch: u64,
    },
    /// Un lot annulé a été refait, dans un nouveau lot.
    Redone {
        batch: u64,
    },
}

pub trait RenameJournal: Send + Sync {
    fn append(&self, event: &JournalEvent) -> Result<(), PortError>;
    fn read(&self) -> Result<Vec<JournalEvent>, PortError>;
}

pub trait SettingsStore: Send + Sync {
    fn load(&self) -> Result<Settings, PortError>;
    fn save(&self, settings: &Settings) -> Result<(), PortError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SecretKey {
    Tmdb,
}

pub trait SecretStore: Send + Sync {
    fn get(&self, key: SecretKey) -> Option<String>;
    /// `None` efface la clé.
    fn set(&self, key: SecretKey, value: Option<&str>) -> Result<(), PortError>;
}

/// Télécharge une affiche. L'absence d'image n'est pas une erreur.
#[async_trait]
pub trait ImageFetcher: Send + Sync {
    async fn fetch(&self, url: &str) -> Option<Vec<u8>>;
}
