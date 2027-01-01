use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ParentElement as _, StatefulInteractiveElement as _, Styled as _, Subscription, Window,
    component::{
        ActiveTheme as _, IconName, Sizable as _, StyledExt as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        radio::{Radio, RadioGroup},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use klap_application::{
    EpisodeSource, MenuState, Originals, SecretKey, Settings, ThemeChoice, TitleLanguage,
    sample_name,
};
use klap_domain::{MediaKind, Variable};

use crate::{
    Services,
    app::{KlapApp, set_language},
    i18n::{text, tr, tr_with},
    messages::{kind_label, preview_issue},
};

const TMDB_KEY_URL: &str = "https://www.themoviedb.org/settings/api";
const SOURCES: [EpisodeSource; 2] = [EpisodeSource::Tmdb, EpisodeSource::Tvdb];
const THEMES: [(ThemeChoice, &str); 3] = [
    (ThemeChoice::System, "theme-system"),
    (ThemeChoice::Light, "theme-light"),
    (ThemeChoice::Dark, "theme-dark"),
];
const ORIGINALS: [(Originals, &str); 2] = [
    (Originals::Delete, "originals-delete"),
    (Originals::Trash, "originals-trash"),
];
const LANGUAGES: [Option<&str>; 3] = [None, Some("fr"), Some("en")];

pub struct SettingsForm {
    templates: [(MediaKind, Entity<InputState>); 3],
    folders: [(MediaKind, Entity<InputState>); 3],
    keys: [(SecretKey, Entity<InputState>); 1],
    menu: MenuState,
    _subscriptions: Vec<Subscription>,
}

impl SettingsForm {
    pub fn new(
        settings: &Settings,
        services: &Services,
        window: &mut Window,
        cx: &mut Context<KlapApp>,
    ) -> Self {
        let mut subscriptions = Vec::new();
        let templates = MediaKind::ALL.map(|kind| {
            let source = settings.template_source(kind).to_owned();
            let input = cx.new(|cx| InputState::new(window, cx).default_value(source));
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, input, event, window, cx| {
                    if matches!(event, InputEvent::Change) {
                        let source = input.read(cx).value().to_string();
                        // Un modèle invalide reste affiché mais n'est pas enregistré.
                        if sample_name(&source, kind, true).is_ok()
                            && this.settings.template_source(kind) != source
                        {
                            this.change_settings(window, cx, |s| s.set_template(kind, source));
                        }
                        cx.notify();
                    }
                },
            ));
            (kind, input)
        });
        let folders = MediaKind::ALL.map(|kind| {
            let folder = settings.folder(kind).to_owned();
            let input = cx.new(|cx| InputState::new(window, cx).default_value(folder));
            subscriptions.push(cx.subscribe_in(
                &input,
                window,
                move |this, input, event, window, cx| {
                    let folder = input.read(cx).value().trim().to_owned();
                    if matches!(event, InputEvent::Change) && this.settings.folder(kind) != folder {
                        this.change_settings(window, cx, |s| s.set_folder(kind, folder));
                    }
                },
            ));
            (kind, input)
        });
        let keys = [SecretKey::Tmdb].map(|key| {
            let value = services.secrets.get(key).unwrap_or_default();
            let input = cx.new(|cx| {
                InputState::new(window, cx)
                    .masked(true)
                    .default_value(value)
            });
            subscriptions.push(
                cx.subscribe_in(&input, window, |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.save_keys(window, cx);
                    }
                }),
            );
            (key, input)
        });
        Self {
            templates,
            folders,
            keys,
            menu: services.menu.state(),
            _subscriptions: subscriptions,
        }
    }
}

impl KlapApp {
    fn save_keys(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut problem = None;
        for (key, input) in &self.form.keys {
            let value = input.read(cx).value();
            let value = Some(value.trim()).filter(|v| !v.is_empty());
            if self.services.secrets.get(*key).as_deref() == value {
                continue;
            }
            if let Err(error) = self.services.secrets.set(*key, value) {
                problem = Some(error);
            }
        }
        let note = match problem {
            None => Notification::success(tr(cx, "settings-saved")),
            Some(error) => Notification::warning(tr_with(
                cx,
                "settings-key-volatile",
                &[("detail", text(error))],
            )),
        };
        window.push_notification(note, cx);
        self.identify_missing(cx);
        cx.notify();
    }

    fn reset_template(&mut self, kind: MediaKind, window: &mut Window, cx: &mut Context<Self>) {
        let source = Settings::default().template_source(kind).to_owned();
        for (known, input) in &self.form.templates {
            if *known == kind {
                input.update(cx, |input, cx| input.set_value(source.clone(), window, cx));
            }
        }
        self.change_settings(window, cx, |s| s.set_template(kind, source));
    }

    pub(crate) fn render_settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        v_flex()
            .id("settings")
            .size_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(820.))
                    .p_6()
                    .gap_8()
                    .child(
                        div()
                            .text_xl()
                            .font_semibold()
                            .child(tr(cx, "nav-settings")),
                    )
                    .child(self.render_keys(cx))
                    .child(self.render_formats(cx))
                    .child(self.render_library_root(cx))
                    .child(self.render_tags(cx))
                    .child(self.render_track_rules(cx))
                    .child(self.render_originals(cx))
                    .child(self.render_sources(cx))
                    .child(self.render_display(cx))
                    .children(self.render_menu(cx))
                    .child(render_about(cx)),
            )
    }

    fn render_keys(&self, cx: &mut Context<Self>) -> Div {
        let mut section = section("settings-keys", cx).child(help("settings-key-help", cx));
        for (key, input) in &self.form.keys {
            let (label, url) = match key {
                SecretKey::Tmdb => ("settings-key-tmdb", TMDB_KEY_URL),
            };
            section = section.child(
                field(label, cx).child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .flex_1()
                                .child(Input::new(input).aria_label(tr(cx, label)).mask_toggle()),
                        )
                        .child(
                            Button::new(url)
                                .ghost()
                                .icon(IconName::ExternalLink)
                                .label(tr(cx, "settings-key-get"))
                                .on_click(move |_, _, cx| cx.open_url(url)),
                        ),
                ),
            );
        }
        section.child(
            h_flex().child(
                Button::new("save-keys")
                    .primary()
                    .label(tr(cx, "settings-save"))
                    .on_click(cx.listener(|this, _, window, cx| this.save_keys(window, cx))),
            ),
        )
    }

    fn render_formats(&self, cx: &mut Context<Self>) -> Div {
        let mut section = section("settings-formats", cx).child(help("settings-formats-help", cx));
        for (kind, input) in &self.form.templates {
            let kind = *kind;
            let source = input.read(cx).value().to_string();
            let (sample, valid) = match sample_name(&source, kind, self.settings.organize) {
                Ok(name) => {
                    let folder = self.settings.folder(kind).trim();
                    let name = if self.settings.organize && !folder.is_empty() {
                        format!("{folder}/{name}")
                    } else {
                        name
                    };
                    let example = tr_with(cx, "settings-example", &[("name", text(name))]);
                    (example, true)
                }
                Err(issue) => (preview_issue(&issue, cx), false),
            };
            let names: Vec<_> = Variable::ALL
                .into_iter()
                .filter(|v| v.is_available_for(kind))
                .map(|v| v.to_string())
                .collect();
            let reset = match kind {
                MediaKind::Movie => "reset-movie",
                MediaKind::Series => "reset-series",
                MediaKind::Anime => "reset-anime",
            };
            section = section.child(
                v_flex()
                    .gap_1()
                    .child(div().text_sm().font_medium().child(kind_label(kind, cx)))
                    .child(
                        h_flex()
                            .gap_2()
                            .child(
                                div()
                                    .flex_1()
                                    .child(Input::new(input).aria_label(kind_label(kind, cx))),
                            )
                            .child(
                                Button::new(reset)
                                    .ghost()
                                    .label(tr(cx, "settings-reset"))
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        this.reset_template(kind, window, cx);
                                    })),
                            ),
                    )
                    .child(
                        div()
                            .text_sm()
                            .when(!valid, |this| {
                                let status = crate::library::Status::Failed;
                                this.text_color(crate::files_table::status_style(status, cx).1)
                            })
                            .child(sample),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(cx.theme().muted_foreground)
                            .child(tr_with(
                                cx,
                                "settings-variables",
                                &[("names", text(names.join(" ")))],
                            )),
                    ),
            );
        }
        section
    }

    fn render_library_root(&self, cx: &mut Context<Self>) -> Div {
        let root = self.settings.library_root.as_ref();
        let label = root.map_or_else(
            || tr(cx, "settings-folder-default"),
            |p| p.display().to_string().into(),
        );
        let folders = self.form.folders.iter().map(|(kind, input)| {
            let label = kind_label(*kind, cx);
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(div().text_sm().font_medium().child(label.clone()))
                .child(Input::new(input).aria_label(label))
        });
        let folders = h_flex().gap_3().children(folders);
        section("settings-folder", cx)
            .child(
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().truncate().text_sm().child(label))
                    .when(root.is_some(), |this| {
                        this.child(
                            Button::new("reset-root")
                                .ghost()
                                .label(tr(cx, "settings-reset"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.change_settings(window, cx, |s| s.library_root = None);
                                })),
                        )
                    })
                    .child(
                        Button::new("choose-root")
                            .icon(IconName::FolderOpen)
                            .label(tr(cx, "settings-folder-choose"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.choose_library_root(window, cx)
                            })),
                    ),
            )
            .child(folders)
            .child(help("settings-folder-help", cx))
    }

    fn render_tags(&self, cx: &mut Context<Self>) -> Div {
        section("settings-tags", cx)
            .child(
                h_flex().child(
                    Checkbox::new("write-tags")
                        .label(tr(cx, "settings-tags-write"))
                        .checked(self.settings.write_tags)
                        .on_change(cx.listener(|this, checked: &bool, window, cx| {
                            let write = *checked;
                            this.change_settings(window, cx, |s| s.write_tags = write);
                        })),
                ),
            )
            .child(help("settings-tags-help", cx))
    }

    fn render_originals(&self, cx: &mut Context<Self>) -> Div {
        let selected = ORIGINALS
            .iter()
            .position(|(o, _)| *o == self.settings.originals);
        section("settings-originals", cx)
            .child(
                RadioGroup::vertical("originals")
                    .items_start()
                    .children(ORIGINALS.map(|(_, key)| Radio::new(key).label(tr(cx, key))))
                    .selected_index(selected)
                    .on_change(cx.listener(|this, index: &usize, window, cx| {
                        let originals = ORIGINALS[*index].0;
                        this.change_settings(window, cx, |s| s.originals = originals);
                    })),
            )
            .child(help("settings-originals-help", cx))
    }

    fn render_sources(&self, cx: &mut Context<Self>) -> Div {
        let mut section = section("settings-sources", cx).child(help("settings-anilist", cx));
        for (kind, key) in [
            (MediaKind::Movie, "settings-source-movie"),
            (MediaKind::Series, "settings-source-series"),
            (MediaKind::Anime, "settings-source-anime"),
        ] {
            let selected = SOURCES
                .iter()
                .position(|s| *s == self.settings.source(kind));
            section = section.child(
                field(key, cx).child(
                    RadioGroup::horizontal(key)
                        .children(SOURCES.map(|s| s.provider().label()))
                        .selected_index(selected)
                        .on_change(cx.listener(move |this, index: &usize, window, cx| {
                            let source = SOURCES[*index];
                            this.change_settings(window, cx, |s| s.set_source(kind, source));
                            this.identify_missing(cx);
                        })),
                ),
            );
        }
        section
    }

    /// Icône et lanceur, que l'AppImage n'installe pas d'elle-même.
    fn render_menu(&self, cx: &mut Context<Self>) -> Option<Div> {
        let (text, actions): (_, &[_]) = match self.form.menu {
            MenuState::Unavailable => return None,
            MenuState::Absent => ("menu-absent", &[("menu-add", true)]),
            MenuState::Installed => ("menu-installed", &[("menu-remove", false)]),
            MenuState::Outdated => (
                "menu-outdated",
                &[("menu-update", true), ("menu-remove", false)],
            ),
            MenuState::Foreign => ("menu-foreign", &[]),
        };
        let buttons = actions.iter().map(|&(key, install)| {
            Button::new(key)
                .label(tr(cx, key))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.change_menu(install, window, cx);
                }))
        });
        let buttons = h_flex().gap_2().children(buttons);
        Some(
            section("settings-menu", cx)
                .child(help(text, cx))
                .when(!actions.is_empty(), |this| this.child(buttons)),
        )
    }

    fn change_menu(&mut self, install: bool, window: &mut Window, cx: &mut Context<Self>) {
        let menu = &self.services.menu;
        let (result, done) = if install {
            (menu.install(), "menu-added")
        } else {
            (menu.remove(), "menu-removed")
        };
        self.form.menu = menu.state();
        match result {
            Ok(()) => window.push_notification(Notification::success(tr(cx, done)), cx),
            Err(error) => {
                let message = tr_with(cx, "menu-failed", &[("detail", text(error))]);
                self.notify_error(message.to_string(), window, cx);
            }
        }
        cx.notify();
    }

    fn render_display(&self, cx: &mut Context<Self>) -> Div {
        let settings = &self.settings;
        let ui_names = [
            tr(cx, "language-system"),
            TitleLanguage::French.native_name().into(),
            TitleLanguage::English.native_name().into(),
        ];
        section("settings-display", cx)
            .child(
                field("settings-title-language", cx).child(
                    RadioGroup::horizontal("title-language")
                        .children(TitleLanguage::ALL.map(TitleLanguage::native_name))
                        .selected_index(
                            TitleLanguage::ALL
                                .iter()
                                .position(|l| *l == settings.title_language),
                        )
                        .on_change(cx.listener(|this, index: &usize, window, cx| {
                            let language = TitleLanguage::ALL[*index];
                            this.change_settings(window, cx, |s| s.title_language = language);
                        })),
                ),
            )
            .child(
                field("settings-ui-language", cx).child(
                    RadioGroup::horizontal("ui-language")
                        .children(ui_names)
                        .selected_index(
                            LANGUAGES
                                .iter()
                                .position(|l| *l == settings.ui_language.as_deref()),
                        )
                        .on_change(cx.listener(|this, index: &usize, window, cx| {
                            let choice = LANGUAGES[*index];
                            this.change_settings(window, cx, |s| {
                                s.ui_language = choice.map(Into::into);
                            });
                            set_language(choice, cx);
                            this.table.update(cx, |table, cx| table.refresh(cx));
                            window.refresh();
                        })),
                ),
            )
            .child(
                field("settings-theme", cx).child(
                    RadioGroup::horizontal("theme")
                        .children(THEMES.map(|(_, key)| Radio::new(key).label(tr(cx, key))))
                        .selected_index(THEMES.iter().position(|(t, _)| *t == settings.theme))
                        .on_change(cx.listener(|this, index: &usize, window, cx| {
                            let theme = THEMES[*index].0;
                            this.change_settings(window, cx, |s| s.theme = theme);
                            this.apply_theme(window, cx);
                        })),
                ),
            )
    }
}

fn render_about(cx: &App) -> AnyElement {
    let version = text(env!("CARGO_PKG_VERSION"));
    let credit = |id: &'static str, key: &str, url: &'static str| {
        h_flex()
            .gap_2()
            .justify_between()
            .child(div().flex_1().text_sm().child(tr(cx, key)))
            .child(
                Button::new(id)
                    .link()
                    .small()
                    .label(id)
                    .on_click(move |_, _, cx| cx.open_url(url)),
            )
    };
    section("settings-about", cx)
        .child(
            div()
                .text_sm()
                .child(tr_with(cx, "about-text", &[("version", version)])),
        )
        .child(credit("TMDB", "about-tmdb", "https://www.themoviedb.org"))
        .child(credit("TheTVDB", "about-tvdb", "https://thetvdb.com"))
        .child(credit("AniList", "about-anilist", "https://anilist.co"))
        .into_any_element()
}

pub(crate) fn section(key: &str, cx: &App) -> Div {
    v_flex()
        .gap_4()
        .child(div().text_lg().font_semibold().child(tr(cx, key)))
}

fn field(key: &str, cx: &App) -> Div {
    v_flex()
        .gap_1p5()
        .child(div().text_sm().font_medium().child(tr(cx, key)))
}

pub(crate) fn help(key: &str, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(tr(cx, key))
}
