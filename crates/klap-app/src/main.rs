//! Relie les cas d'usage à l'interface.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::{error::Error, sync::Arc};

use klap_infrastructure::{Backend, DesktopMenu};
use klap_ui::Services;
use tracing_subscriber::EnvFilter;

fn main() -> Result<(), Box<dyn Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| EnvFilter::new("warn")),
        )
        .init();

    let runtime = tokio::runtime::Runtime::new()?;
    let (backend, desktop) = Backend::open()?;
    klap_ui::run(Services {
        runtime: runtime.handle().clone(),
        scan: backend.scan,
        identify: backend.identify,
        preview: backend.preview,
        tracks: backend.tracks,
        process: backend.process,
        undo: backend.undo,
        redo: backend.redo,
        journal: backend.journal,
        settings: backend.settings,
        secrets: desktop.secrets,
        images: desktop.images,
        menu: Arc::new(DesktopMenu::locate()),
    });
    Ok(())
}
