//! Assemble les adaptateurs, les cas d'usage et l'interface.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{error::Error, sync::Arc};

use klap_application::{
    ApplyRenamePlan, BuildRenamePlan, CachedProvider, FileMover, IdentifyMedia, MetadataCache,
    ProcessVideos, Providers, RenameJournal, ScanLibrary, SecretStore, UndoRename,
};
use klap_infrastructure::{
    AniList, AppPaths, DesktopMenu, DiskCache, DiskMover, DiskScanner, FileJournal, HttpImages,
    HunchParser, KeyringSecrets, Matroska, SystemTrash, Tmdb, TomlSettings, Tvdb, http_client,
};
use klap_ui::Services;
use tracing_subscriber::EnvFilter;

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .init();

    let runtime = tokio::runtime::Runtime::new()?;
    let paths = AppPaths::locate()?;
    let client = http_client()?;

    let secrets: Arc<dyn SecretStore> = Arc::new(KeyringSecrets::load());
    let cache: Arc<dyn MetadataCache> = Arc::new(DiskCache::new(paths.cache));
    let mover: Arc<dyn FileMover> = Arc::new(DiskMover);
    let journal: Arc<dyn RenameJournal> = Arc::new(FileJournal::new(paths.journal));

    let providers = Providers {
        tmdb: Arc::new(CachedProvider::new(
            Tmdb::new(client.clone(), secrets.clone()),
            cache.clone(),
        )),
        tvdb: Arc::new(CachedProvider::new(
            Tvdb::new(client.clone(), secrets.clone()),
            cache.clone(),
        )),
        anilist: Arc::new(CachedProvider::new(AniList::new(client.clone()), cache)),
    };

    klap_ui::run(Services {
        runtime: runtime.handle().clone(),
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
            Arc::new(SystemTrash),
            ApplyRenamePlan::new(mover.clone(), journal.clone()),
        ),
        undo: UndoRename::new(mover, journal.clone()),
        journal,
        settings: Arc::new(TomlSettings::new(paths.settings)),
        secrets,
        images: Arc::new(HttpImages::new(client)),
        menu: Arc::new(DesktopMenu::locate()),
    });
    Ok(())
}
