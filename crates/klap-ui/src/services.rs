use std::sync::Arc;

use klap_application::{
    AppMenu, BuildRenamePlan, IdentifyMedia, ImageFetcher, ProcessVideos, RedoRename,
    RenameJournal, ScanLibrary, SecretStore, SettingsStore, TrackReader, UndoRename,
};
use tokio::runtime::Handle;

/// Cas d'usage et ports fournis par le binaire.
#[derive(Clone)]
pub struct Services {
    /// Runtime qui exécute le réseau et le disque, hors du fil d'IHM.
    pub runtime: Handle,
    pub scan: Arc<ScanLibrary>,
    pub identify: IdentifyMedia,
    pub preview: BuildRenamePlan,
    pub tracks: Arc<dyn TrackReader>,
    pub process: ProcessVideos,
    pub undo: UndoRename,
    pub redo: RedoRename,
    pub journal: Arc<dyn RenameJournal>,
    pub settings: Arc<dyn SettingsStore>,
    pub secrets: Arc<dyn SecretStore>,
    pub images: Arc<dyn ImageFetcher>,
    pub menu: Arc<dyn AppMenu>,
}
