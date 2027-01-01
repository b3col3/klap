use std::path::Path;

use klap_application::{PortError, Trash};

/// Corbeille de Linux (norme freedesktop), Windows ou macOS.
#[derive(Debug, Default)]
pub struct SystemTrash;

impl Trash for SystemTrash {
    fn send(&self, path: &Path) -> Result<(), PortError> {
        #[cfg(target_os = "linux")]
        if std::env::var_os("FLATPAK_ID").is_some() {
            return portal(path);
        }
        trash::delete(path).map_err(PortError::new)
    }

    fn delete(&self, path: &Path) -> Result<(), PortError> {
        std::fs::remove_file(path).map_err(PortError::new)
    }
}

/// Dans un flatpak, `XDG_DATA_HOME` est propre à l'application : la corbeille
/// ordinaire serait invisible du bureau. Le portail utilise celle de la session.
#[cfg(target_os = "linux")]
fn portal(path: &Path) -> Result<(), PortError> {
    // Le portail exige un fichier ouvert en lecture et en écriture.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(path)
        .map_err(PortError::new)?;
    futures::executor::block_on(ashpd::desktop::trash::trash_file(&file)).map_err(PortError::new)
}
