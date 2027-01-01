//! Interface graphique de Klap (GPUI). Aucune règle métier ici.

mod app;
mod detail;
mod files_table;
mod history_page;
mod i18n;
mod library;
mod messages;
mod services;
mod settings_page;
mod sheet;
mod tracks_panel;

use gpui_kit::{
    AppContext as _, Bounds, TaskExt as _, WindowBounds, WindowOptions, component::TitleBar, px,
    size,
};

pub use app::{KlapApp, init};
pub use services::Services;

/// Ouvre la fenêtre et rend la main à sa fermeture.
pub fn run(services: Services) {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(move |cx| {
            gpui_kit::init(cx);
            init(cx, &services);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1280.), px(800.)),
                    cx,
                ))),
                window_min_size: Some(size(px(900.), px(560.))),
                app_id: Some(app_id()),
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                window.set_window_title("Klap");
                cx.new(|cx| KlapApp::new(services, window, cx))
            })
            .detach_and_log_err(cx);
            cx.activate(true);
        });
}

/// Nom du lanceur : c'est par lui que le bureau retrouve l'icône de la fenêtre.
/// Un flatpak impose le sien.
fn app_id() -> String {
    std::env::var("FLATPAK_ID").unwrap_or_else(|_| "klap".into())
}
