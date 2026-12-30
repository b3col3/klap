use std::{fs, path::PathBuf};

use directories::ProjectDirs;
use klap_application::PortError;

/// Emplacements propres à chaque système (XDG, `AppData`, `Library`).
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub settings: PathBuf,
    pub journal: PathBuf,
    pub cache: PathBuf,
}

impl AppPaths {
    pub fn locate() -> Result<Self, PortError> {
        let dirs =
            ProjectDirs::from("", "", "klap").ok_or_else(|| PortError::new("no home directory"))?;
        for dir in [dirs.config_dir(), dirs.data_dir(), dirs.cache_dir()] {
            fs::create_dir_all(dir).map_err(PortError::new)?;
        }
        Ok(Self {
            settings: dirs.config_dir().join("settings.toml"),
            journal: dirs.data_dir().join("journal.jsonl"),
            cache: dirs.cache_dir().join("metadata"),
        })
    }
}
