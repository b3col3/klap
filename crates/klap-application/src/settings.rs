use std::path::{Path, PathBuf};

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

/// Sort de l'original d'une vidéo recopiée, une fois la copie vérifiée.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Originals {
    #[default]
    Delete,
    Trash,
}

/// Version des réglages écrite par ce programme.
const VERSION: u32 = 2;
/// Format des films par défaut de la version 1.
const UNDATED_MOVIE: &str = "{title}";
/// Formats par défaut de la version 0.
const OLD_MOVIE: &str = "{title}< ({year})>/{title}< ({year})>";
const OLD_EPISODE: &str =
    "{series}/Saison {season:02}/{series} - S{season:02}E{episode:02}< - {title}>";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Absente des fichiers écrits avant la version 1.
    #[serde(default)]
    pub version: u32,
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
    /// Dossier de chaque type dans la racine de rangement. Vide : la racine
    /// elle-même. Un chemin absolu la remplace.
    pub movie_folder: String,
    pub series_folder: String,
    pub anime_folder: String,
    /// Inscrire titre, numéros et identifiants dans les vidéos.
    pub write_tags: bool,
    pub originals: Originals,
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
            "{series}/Saison {season:02}/{series} - S{season:02}-E{episode:02}< - {title}>";
        Self {
            version: VERSION,
            ui_language: None,
            theme: ThemeChoice::System,
            title_language: TitleLanguage::French,
            subfolders: false,
            organize: true,
            library_root: None,
            movie_folder: "Films".into(),
            series_folder: "Séries".into(),
            anime_folder: "Animes".into(),
            write_tags: true,
            originals: Originals::Delete,
            last_folder: None,
            movie_source: EpisodeSource::Tmdb,
            series_source: EpisodeSource::Tmdb,
            anime_source: EpisodeSource::Tmdb,
            movie_template: "{title}< ({year})>".into(),
            series_template: EPISODE.into(),
            anime_template: EPISODE.into(),
            movie_tracks: TrackRules::default(),
            series_tracks: TrackRules::default(),
            anime_tracks: TrackRules::default(),
        }
    }
}

impl Settings {
    /// Met à jour des réglages écrits par une version précédente. Un format
    /// personnalisé est conservé.
    pub fn upgrade(mut self) -> Self {
        let new = Self::default();
        if self.version == 1 && self.movie_template == UNDATED_MOVIE {
            self.movie_template.clone_from(&new.movie_template);
        }
        if self.version == 0 {
            for kind in MediaKind::ALL {
                let old = if kind.is_episodic() {
                    OLD_EPISODE
                } else {
                    OLD_MOVIE
                };
                if self.template_source(kind) == old {
                    self.set_template(kind, new.template_source(kind).to_owned());
                }
            }
        }
        self.version = self.version.max(VERSION);
        self
    }

    pub fn folder(&self, kind: MediaKind) -> &str {
        match kind {
            MediaKind::Movie => &self.movie_folder,
            MediaKind::Series => &self.series_folder,
            MediaKind::Anime => &self.anime_folder,
        }
    }

    pub fn set_folder(&mut self, kind: MediaKind, folder: String) {
        match kind {
            MediaKind::Movie => self.movie_folder = folder,
            MediaKind::Series => self.series_folder = folder,
            MediaKind::Anime => self.anime_folder = folder,
        }
    }

    /// Dossier où ranger un type d'œuvre.
    pub fn root_for(&self, kind: MediaKind, scanned: &Path) -> PathBuf {
        let root = self.library_root.as_deref().unwrap_or(scanned);
        let folder = Path::new(self.folder(kind).trim());
        // On a ouvert directement le dossier des films, ou « films ».
        let inside = Path::new(&root.to_string_lossy().to_lowercase())
            .ends_with(folder.to_string_lossy().to_lowercase());
        if folder.as_os_str().is_empty() || inside {
            root.to_path_buf()
        } else {
            root.join(folder)
        }
    }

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

    #[test]
    fn upgrades_only_untouched_templates() {
        let old = Settings {
            version: 0,
            movie_template: OLD_MOVIE.into(),
            series_template: "{series} {episode}".into(),
            anime_template: OLD_EPISODE.into(),
            ..Settings::default()
        };
        let new = old.clone().upgrade();
        assert_eq!(new.movie_template, "{title}< ({year})>");
        assert_eq!(new.version, VERSION);
        assert_eq!(new.series_template, "{series} {episode}");
        assert_eq!(new.anime_template, Settings::default().anime_template);
        // Repris exprès ensuite, l'ancien format reste.
        let chosen = Settings { version: 1, ..old };
        assert_eq!(chosen.clone().upgrade().movie_template, OLD_MOVIE);

        // Le format sans année n'est remplacé que s'il était le défaut.
        for (version, expected) in [(0, "{title}"), (1, "{title}< ({year})>"), (2, "{title}")] {
            let undated = Settings {
                version,
                movie_template: UNDATED_MOVIE.into(),
                ..Settings::default()
            };
            assert_eq!(undated.upgrade().movie_template, expected, "{version}");
        }
    }

    #[test]
    fn each_kind_has_its_folder() {
        let mut settings = Settings::default();
        let root = |s: &Settings, kind, scanned: &str| s.root_for(kind, Path::new(scanned));
        assert_eq!(
            root(&settings, MediaKind::Movie, "/v"),
            Path::new("/v/Films")
        );
        assert_eq!(
            root(&settings, MediaKind::Movie, "/v/Films"),
            Path::new("/v/Films")
        );
        assert_eq!(
            root(&settings, MediaKind::Series, "/v/séries"),
            Path::new("/v/séries")
        );
        settings.library_root = Some("/nas".into());
        assert_eq!(
            root(&settings, MediaKind::Anime, "/v"),
            Path::new("/nas/Animes")
        );
        settings.set_folder(MediaKind::Series, " ".into());
        assert_eq!(root(&settings, MediaKind::Series, "/v"), Path::new("/nas"));
        settings.set_folder(MediaKind::Series, "/autre".into());
        assert_eq!(
            root(&settings, MediaKind::Series, "/v"),
            Path::new("/autre")
        );
    }
}
