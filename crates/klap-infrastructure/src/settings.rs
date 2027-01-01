use std::{fs, io, io::Write, path::PathBuf};

use klap_application::{PortError, Settings, SettingsStore};
use tempfile::NamedTempFile;

pub struct TomlSettings {
    path: PathBuf,
}

impl TomlSettings {
    pub fn new(path: PathBuf) -> Self {
        Self { path }
    }
}

impl SettingsStore for TomlSettings {
    fn load(&self) -> Result<Settings, PortError> {
        match fs::read_to_string(&self.path) {
            Ok(text) => toml::from_str(&text)
                .map(Settings::upgrade)
                .map_err(PortError::new),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(PortError::new(e)),
        }
    }

    fn save(&self, settings: &Settings) -> Result<(), PortError> {
        let text = toml::to_string_pretty(settings).map_err(PortError::new)?;
        let dir = self
            .path
            .parent()
            .ok_or_else(|| PortError::new("invalid settings path"))?;
        // Écriture puis remplacement : une coupure ne laisse jamais un fichier tronqué.
        let mut file = NamedTempFile::new_in(dir).map_err(PortError::new)?;
        file.write_all(text.as_bytes()).map_err(PortError::new)?;
        file.persist(&self.path).map_err(PortError::new)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_tolerates_missing_fields() {
        let dir = tempfile::tempdir().unwrap();
        let store = TomlSettings::new(dir.path().join("s.toml"));
        assert_eq!(store.load().unwrap(), Settings::default());

        let settings = Settings {
            organize: false,
            library_root: Some("/films".into()),
            ..Settings::default()
        };
        store.save(&settings).unwrap();
        assert_eq!(store.load().unwrap(), settings);

        fs::write(&store.path, "organize = false").unwrap();
        assert!(!store.load().unwrap().organize);
        // Un fichier de la première version, sans numéro.
        let old = "movie_template = \"{title}< ({year})>/{title}< ({year})>\"";
        fs::write(&store.path, old).unwrap();
        assert_eq!(store.load().unwrap(), Settings::default());
        fs::write(&store.path, "organize = ").unwrap();
        assert!(store.load().is_err());
    }
}
