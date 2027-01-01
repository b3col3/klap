//! Adaptateurs concrets des ports de `klap-application`.

mod app_menu;
mod backend;
mod cache;
mod files;
mod images;
mod journal;
mod matroska;
mod parser;
mod paths;
mod providers;
mod scanner;
mod secrets;
mod settings;
mod trash;

pub use app_menu::DesktopMenu;
pub use backend::{Backend, Desktop};
pub use cache::DiskCache;
pub use files::DiskMover;
pub use images::HttpImages;
pub use journal::FileJournal;
pub use matroska::Matroska;
pub use parser::HunchParser;
pub use paths::AppPaths;
pub use providers::{AniList, HttpError, Tmdb, Tvdb, http_client};
pub use scanner::DiskScanner;
pub use secrets::KeyringSecrets;
pub use settings::TomlSettings;
pub use trash::SystemTrash;
