use std::path::PathBuf;

use klap_domain::{MediaKind, ProviderId, RenameTemplate, TemplateError, TrackRules};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ThemeChoice {
    #[default]
    System,
    Light,
    Dark,
}

/// Langue souhaitée pour les titres ; l'anglais sert de repli.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TitleLanguage {
    #[default]
    French,
    English,
    German,
    Spanish,
    Italian,
    Japanese,
}

impl TitleLanguage {
    pub const ALL: [Self; 6] = [
        Self::French,
        Self::English,
        Self::German,
        Self::Spanish,
        Self::Italian,
        Self::Japanese,
    ];

    pub fn native_name(self) -> &'static str {
        match self {
            Self::French => "Français",
            Self::English => "English",
            Self::German => "Deutsch",
            Self::Spanish => "Español",
            Self::Italian => "Italiano",
            Self::Japanese => "日本語",
        }
    }
}

/// Source des films, des séries et des titres d'épisodes. `AniList` n'en fait
/// pas partie : elle ne sert qu'à reconnaître les animes.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EpisodeSource {
    #[default]
    Tmdb,
    Tvdb,
}

impl EpisodeSource {
    pub fn provider(self) -> ProviderId {
        match self {
            Self::Tmdb => ProviderId::Tmdb,
            Self::Tvdb => ProviderId::Tvdb,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// `fr` ou `en` ; absent, la langue du système est utilisée.
    pub ui_language: Option<String>,
    pub theme: ThemeChoice,
    pub title_language: TitleLanguage,
    /// Lister aussi les vidéos des sous-dossiers.
    pub subfolders: bool,
    /// Ranger les fichiers dans les dossiers décrits par le modèle.
    pub organize: bool,
    /// Racine de rangement ; absente, c'est le dossier analysé.
    pub library_root: Option<PathBuf>,
    pub last_folder: Option<PathBuf>,
    pub movie_source: EpisodeSource,
    pub series_source: EpisodeSource,
    pub anime_source: EpisodeSource,
    pub movie_template: String,
    pub series_template: String,
    pub anime_template: String,
    // Des tables : elles doivent rester à la fin du fichier TOML.
    pub movie_tracks: TrackRules,
    pub series_tracks: TrackRules,
    pub anime_tracks: TrackRules,
}

impl Default for Settings {
    fn default() -> Self {
        const EPISODE: &str =
            "{series}/Saison {season:02}/{series} - S{season:02}E{episode:02}< - {title}>";
        Self {
            ui_language: None,
            theme: ThemeChoice::System,
            title_language: TitleLanguage::French,
            subfolders: false,
            organize: true,
            library_root: None,
            last_folder: None,
            movie_source: EpisodeSource::Tmdb,
            series_source: EpisodeSource::Tmdb,
            anime_source: EpisodeSource::Tmdb,
            movie_template: "{title}< ({year})>/{title}< ({year})>".into(),
            series_template: EPISODE.into(),
            anime_template: EPISODE.into(),
            movie_tracks: TrackRules::default(),
            series_tracks: TrackRules::default(),
            anime_tracks: TrackRules::default(),
        }
    }
}

impl Settings {
    pub fn template_source(&self, kind: MediaKind) -> &str {
        match kind {
            MediaKind::Movie => &self.movie_template,
            MediaKind::Series => &self.series_template,
            MediaKind::Anime => &self.anime_template,
        }
    }

    pub fn set_template(&mut self, kind: MediaKind, source: String) {
        match kind {
            MediaKind::Movie => self.movie_template = source,
            MediaKind::Series => self.series_template = source,
            MediaKind::Anime => self.anime_template = source,
        }
    }

    pub fn template(&self, kind: MediaKind) -> Result<RenameTemplate, TemplateError> {
        RenameTemplate::parse(self.template_source(kind), kind)
    }

    pub fn tracks(&self, kind: MediaKind) -> &TrackRules {
        match kind {
            MediaKind::Movie => &self.movie_tracks,
            MediaKind::Series => &self.series_tracks,
            MediaKind::Anime => &self.anime_tracks,
        }
    }

    pub fn tracks_mut(&mut self, kind: MediaKind) -> &mut TrackRules {
        match kind {
            MediaKind::Movie => &mut self.movie_tracks,
            MediaKind::Series => &mut self.series_tracks,
            MediaKind::Anime => &mut self.anime_tracks,
        }
    }

    pub fn source(&self, kind: MediaKind) -> EpisodeSource {
        match kind {
            MediaKind::Movie => self.movie_source,
            MediaKind::Series => self.series_source,
            MediaKind::Anime => self.anime_source,
        }
    }

    pub fn set_source(&mut self, kind: MediaKind, source: EpisodeSource) {
        match kind {
            MediaKind::Movie => self.movie_source = source,
            MediaKind::Series => self.series_source = source,
            MediaKind::Anime => self.anime_source = source,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_templates_are_valid_and_organize_is_on() {
        let settings = Settings::default();
        assert!(settings.organize);
        for kind in MediaKind::ALL {
            settings.template(kind).unwrap();
        }
    }
}
