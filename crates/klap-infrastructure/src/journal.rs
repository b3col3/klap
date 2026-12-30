use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    path::PathBuf,
    sync::{Mutex, PoisonError},
};

use klap_application::{JournalEvent, PortError, RenameJournal};

/// Journal en JSON Lines, uniquement complété.
pub struct FileJournal {
    path: PathBuf,
    lock: Mutex<()>,
}

impl FileJournal {
    pub fn new(path: PathBuf) -> Self {
        Self {
            path,
            lock: Mutex::new(()),
        }
    }
}

impl RenameJournal for FileJournal {
    fn append(&self, event: &JournalEvent) -> Result<(), PortError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        // Le saut de ligne initial isole une éventuelle ligne tronquée par une coupure.
        let line = format!(
            "\n{}",
            serde_json::to_string(event).map_err(PortError::new)?
        );
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .map_err(PortError::new)?;
        file.write_all(line.as_bytes()).map_err(PortError::new)?;
        // Seule l'annonce doit absolument précéder le déplacement sur le disque.
        if matches!(event, JournalEvent::Planned { .. }) {
            file.sync_data().map_err(PortError::new)?;
        }
        Ok(())
    }

    fn read(&self) -> Result<Vec<JournalEvent>, PortError> {
        let _guard = self.lock.lock().unwrap_or_else(PoisonError::into_inner);
        let bytes = match fs::read(&self.path) {
            Ok(bytes) => bytes,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
            Err(e) => return Err(PortError::new(e)),
        };
        Ok(bytes
            .split(|b| *b == b'\n')
            .filter(|line| !line.is_empty())
            .filter_map(|line| {
                serde_json::from_slice(line)
                    .inspect_err(|error| tracing::warn!(%error, "unreadable journal line"))
                    .ok()
            })
            .collect())
    }
}
