//! Cas d'usage de Klap et ports à implémenter par l'infrastructure.

mod apply;
mod cached;
mod history;
mod identify;
mod ports;
mod preview;
mod process;
mod scan;
mod settings;

pub use apply::{ApplyRenamePlan, ApplyReport, UndoRename, UndoReport};
pub use cached::CachedProvider;
pub use history::{Batch, history};
pub use identify::{IdentifyMedia, IdentifyRequest, Outcome, Providers, ReviewReason};
pub use ports::{
    AppMenu, FileMover, ImageFetcher, JournalEvent, MediaScanner, MenuState, MetadataCache,
    MetadataProvider, NameParser, PortError, ProviderError, RenameJournal, SearchQuery, SecretKey,
    SecretStore, SettingsStore, TrackReader, TrackWriter, Trash,
};
pub use preview::{BuildRenamePlan, Preview, PreviewInput, PreviewIssue, sample_name};
pub use process::{ProcessReport, ProcessVideos, Progress, TrackJob};
pub use scan::{ScanLibrary, ScannedFile};
pub use settings::{EpisodeSource, Settings, ThemeChoice, TitleLanguage};
