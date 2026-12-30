use std::path::Path;

use klap_application::{PortError, Trash};

/// Corbeille de Linux (norme freedesktop), Windows ou macOS.
#[derive(Debug, Default)]
pub struct SystemTrash;

impl Trash for SystemTrash {
    fn send(&self, path: &Path) -> Result<(), PortError> {
        trash::delete(path).map_err(PortError::new)
    }
}
