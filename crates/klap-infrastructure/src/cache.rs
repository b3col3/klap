use std::{
    fs,
    hash::{DefaultHasher, Hash, Hasher},
    path::PathBuf,
    time::Duration,
};

use klap_application::MetadataCache;
use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

const MAX_AGE: Duration = Duration::from_hours(7 * 24);

/// Un petit fichier JSON par réponse, valable une semaine.
pub struct DiskCache {
    dir: PathBuf,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    /// Clé complète, pour écarter une collision de noms de fichiers.
    key: String,
    value: String,
}

impl DiskCache {
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    fn path(&self, key: &str) -> PathBuf {
        let mut hasher = DefaultHasher::new();
        key.hash(&mut hasher);
        self.dir.join(format!("{:016x}.json", hasher.finish()))
    }
}

impl MetadataCache for DiskCache {
    fn get(&self, key: &str) -> Option<String> {
        let path = self.path(key);
        let age = fs::metadata(&path).ok()?.modified().ok()?.elapsed().ok()?;
        if age > MAX_AGE {
            return None;
        }
        let entry: Entry = serde_json::from_slice(&fs::read(&path).ok()?).ok()?;
        (entry.key == key).then_some(entry.value)
    }

    fn put(&self, key: &str, value: &str) {
        let write = || -> std::io::Result<()> {
            fs::create_dir_all(&self.dir)?;
            let mut file = NamedTempFile::new_in(&self.dir)?;
            let entry = Entry {
                key: key.into(),
                value: value.into(),
            };
            serde_json::to_writer(&mut file, &entry)?;
            file.persist(self.path(key))?;
            Ok(())
        };
        if let Err(error) = write() {
            tracing::warn!(%error, "cache write failed");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_and_reads() {
        let dir = tempfile::tempdir().unwrap();
        let cache = DiskCache::new(dir.path().join("sub"));
        assert_eq!(cache.get("a"), None);
        cache.put("a", "1");
        cache.put("a", "2");
        assert_eq!(cache.get("a").as_deref(), Some("2"));
        assert_eq!(cache.get("b"), None);
    }
}
