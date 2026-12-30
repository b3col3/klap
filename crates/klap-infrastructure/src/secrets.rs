use std::{
    collections::HashMap,
    env,
    sync::{Mutex, PoisonError},
    thread,
};

use keyring::Entry;
use klap_application::{PortError, SecretKey, SecretStore};

const SERVICE: &str = "klap";
const KEYS: [SecretKey; 3] = [SecretKey::Tmdb, SecretKey::Tvdb, SecretKey::TvdbPin];

/// Clés API gardées dans le trousseau du système, et en mémoire pendant la session.
///
/// Sans trousseau disponible, une clé saisie reste utilisable jusqu'à la
/// fermeture ; elle n'est jamais écrite en clair sur le disque.
pub struct KeyringSecrets {
    values: Mutex<HashMap<SecretKey, String>>,
}

fn account(key: SecretKey) -> (&'static str, &'static str) {
    match key {
        SecretKey::Tmdb => ("tmdb", "KLAP_TMDB_KEY"),
        SecretKey::Tvdb => ("tvdb", "KLAP_TVDB_KEY"),
        SecretKey::TvdbPin => ("tvdb-pin", "KLAP_TVDB_PIN"),
    }
}

/// Le client du trousseau est bloquant et refuse de tourner dans un runtime
/// async : chaque accès a son propre thread.
fn isolated<T: Send + 'static>(work: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    thread::spawn(work).join().ok()
}

impl KeyringSecrets {
    pub fn load() -> Self {
        let values = isolated(|| {
            if let Err(error) = Entry::store_status() {
                tracing::warn!(%error, "system keyring unavailable");
            }
            KEYS.into_iter()
                .filter_map(|key| {
                    let (user, variable) = account(key);
                    let value = env::var(variable).ok().or_else(|| {
                        match Entry::new(SERVICE, user).and_then(|e| e.get_password()) {
                            Ok(value) => Some(value),
                            Err(keyring::Error::NoEntry | keyring::Error::NoDefaultStore) => None,
                            Err(error) => {
                                tracing::warn!(%error, "cannot read a key from the keyring");
                                None
                            }
                        }
                    })?;
                    Some((key, value))
                })
                .collect()
        });
        Self {
            values: Mutex::new(values.unwrap_or_default()),
        }
    }
}

impl SecretStore for KeyringSecrets {
    fn get(&self, key: SecretKey) -> Option<String> {
        self.values
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&key)
            .cloned()
    }

    fn set(&self, key: SecretKey, value: Option<&str>) -> Result<(), PortError> {
        let value = value.map(str::trim).filter(|v| !v.is_empty());
        {
            let mut values = self.values.lock().unwrap_or_else(PoisonError::into_inner);
            match value {
                Some(v) => values.insert(key, v.to_owned()),
                None => values.remove(&key),
            };
        }
        let value = value.map(str::to_owned);
        isolated(move || {
            let entry = Entry::new(SERVICE, account(key).0)?;
            match value {
                Some(v) => entry.set_password(&v),
                None => match entry.delete_credential() {
                    Err(keyring::Error::NoEntry) => Ok(()),
                    result => result,
                },
            }
        })
        .unwrap_or_else(|| Err(keyring::Error::NoDefaultStore))
        .map_err(PortError::new)
    }
}
