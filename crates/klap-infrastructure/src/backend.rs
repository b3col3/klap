//! Assemblage commun à l'application de bureau et à la ligne de commande.

use std::{error::Error, sync::Arc};

use klap_application::{
    ApplyRenamePlan, BuildRenamePlan, CachedProvider, FileMover, IdentifyMedia, ImageFetcher,
    MetadataCache, ProcessVideos, Providers, RedoRename, RenameJournal, ScanLibrary, SecretStore,
    SettingsStore, TrackReader, Trash, UndoRename,
};

use crate::{
    AniList, AppPaths, DiskCache, DiskMover, DiskScanner, FileJournal, HttpImages, HunchParser,
    KeyringSecrets, Matroska, SystemTrash, Tmdb, TomlSettings, Tvdb, http_client,
};

/// Cas d'usage prêts à l'emploi, avec les réglages et le journal de l'utilisateur.
pub struct Backend {
    pub scan: Arc<ScanLibrary>,
    pub identify: IdentifyMedia,
    pub preview: BuildRenamePlan,
    pub tracks: Arc<dyn TrackReader>,
    pub process: ProcessVideos,
    pub undo: UndoRename,
    pub redo: RedoRename,
    pub journal: Arc<dyn RenameJournal>,
    pub settings: Arc<dyn SettingsStore>,
}

/// Ce qui ne sert qu'à l'interface graphique.
pub struct Desktop {
    pub secrets: Arc<dyn SecretStore>,
    pub images: Arc<dyn ImageFetcher>,
}

impl Backend {
    /// Ouvre les réglages, le trousseau et le journal de l'utilisateur.
    pub fn open() -> Result<(Self, Desktop), Box<dyn Error>> {
        let paths = AppPaths::locate()?;
        let client = http_client()?;
        let secrets: Arc<dyn SecretStore> = Arc::new(KeyringSecrets::load());
        let cache: Arc<dyn MetadataCache> = Arc::new(DiskCache::new(paths.cache.clone()));
        let providers = Providers {
            tmdb: Arc::new(CachedProvider::new(
                Tmdb::new(client.clone(), secrets.clone()),
                cache.clone(),
            )),
            tvdb: Arc::new(CachedProvider::new(
                Tvdb::new(client.clone()),
                cache.clone(),
            )),
            anilist: Arc::new(CachedProvider::new(AniList::new(client.clone()), cache)),
        };
        let backend = Self::new(paths, providers, Arc::new(SystemTrash));
        let images = Arc::new(HttpImages::new(client));
        Ok((backend, Desktop { secrets, images }))
    }

    pub fn new(paths: AppPaths, providers: Providers, trash: Arc<dyn Trash>) -> Self {
        let mover: Arc<dyn FileMover> = Arc::new(DiskMover);
        let journal: Arc<dyn RenameJournal> = Arc::new(FileJournal::new(paths.journal));
        Self {
            scan: Arc::new(ScanLibrary::new(
                Arc::new(DiskScanner),
                Arc::new(HunchParser),
            )),
            identify: IdentifyMedia::new(providers),
            preview: BuildRenamePlan::new(mover.clone()),
            tracks: Arc::new(Matroska),
            process: ProcessVideos::new(
                mover.clone(),
                Arc::new(Matroska),
                trash,
                ApplyRenamePlan::new(mover.clone(), journal.clone()),
            ),
            undo: UndoRename::new(mover.clone(), journal.clone()),
            redo: RedoRename::new(mover, journal.clone()),
            journal,
            settings: Arc::new(TomlSettings::new(paths.settings)),
        }
    }
}
