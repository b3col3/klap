use gpui_kit::{
    AnyElement, App, AppContext as _, Context, Div, Entity, InteractiveElement as _, IntoElement,
    ObjectFit, ParentElement as _, SharedString, StatefulInteractiveElement as _, Styled as _,
    StyledImage as _, Subscription, Task, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
        WindowExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        h_flex,
        input::{Input, InputEvent, InputState},
        notification::Notification,
        radio::{Radio, RadioGroup},
        tab::{Tab, TabBar},
        v_flex,
    },
    div, img,
    prelude::FluentBuilder as _,
    px,
};
use klap_application::EpisodeSource;
use klap_domain::{MediaKind, MediaMatch, ProviderId};

use crate::{
    app::KlapApp,
    files_table::{episode_count, group_badge, status_badge},
    i18n::{count, text, tr, tr_with},
    library::{Entry, Library, Row, Status},
    messages::{explanation, kind_label, provider_error},
    sheet::fetch_poster,
};

/// Partie basse du panneau ; elle ne change pas d'un fichier à l'autre.
#[derive(Clone, Copy, PartialEq, Eq)]
enum DetailTab {
    Search,
    Tracks,
}

impl DetailTab {
    const ALL: [(Self, &'static str); 2] =
        [(Self::Search, "tab-search"), (Self::Tracks, "tab-tracks")];
}

/// Champs du panneau de détail.
pub struct DetailForm {
    search: Entity<InputState>,
    season: Entity<InputState>,
    episodes: Entity<InputState>,
    searching: bool,
    tab: DetailTab,
    /// `AniList` choisi pour les recherches de ce fichier. Les autres sources,
    /// qui servent aussi à l'identification, sont gardées dans la ligne.
    anilist: bool,
    /// Le choix fait sur un épisode vaut pour toute sa série.
    whole_series: bool,
    _subscriptions: Vec<Subscription>,
}

impl DetailForm {
    pub fn new(window: &mut Window, cx: &mut Context<KlapApp>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx));
        let season = cx.new(|cx| InputState::new(window, cx));
        let episodes = cx.new(|cx| InputState::new(window, cx));
        let mut subscriptions =
            vec![
                cx.subscribe_in(&search, window, |this, _, event, window, cx| {
                    if matches!(event, InputEvent::PressEnter { .. }) {
                        this.search_title(window, cx);
                    }
                }),
            ];
        for input in [&season, &episodes] {
            subscriptions.push(cx.subscribe(input, |this, _, event, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.apply_numbers(cx);
                }
            }));
        }
        Self {
            search,
            season,
            episodes,
            searching: false,
            tab: DetailTab::Search,
            anilist: false,
            whole_series: true,
            _subscriptions: subscriptions,
        }
    }
}

/// `1, 2` ou `1-3`.
fn parse_episodes(source: &str) -> Vec<u32> {
    let mut episodes = Vec::new();
    for part in source.split([',', ' ']).filter(|p| !p.is_empty()) {
        match part.split_once('-') {
            Some((a, b)) => {
                if let (Ok(a), Ok(b)) = (a.parse::<u32>(), b.parse::<u32>())
                    && a <= b
                    && b - a < 50
                {
                    episodes.extend(a..=b);
                }
            }
            None => episodes.extend(part.parse::<u32>()),
        }
    }
    episodes
}

fn join(episodes: &[u32]) -> String {
    let parts: Vec<_> = episodes.iter().map(u32::to_string).collect();
    parts.join(", ")
}

impl KlapApp {
    /// Affiche un fichier ou une série dans le panneau de détail.
    pub(crate) fn show(
        &mut self,
        entry: Option<Entry>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.current == entry {
            return;
        }
        let series = self.current_group(cx);
        self.current = entry;
        // Conservé dans une même série : une exception faite sur un épisode ne
        // doit pas être écrasée par le choix suivant.
        if self.current_group(cx) != series {
            self.detail.whole_series = true;
        }
        self.detail.searching = false;
        self.detail.anilist = false;
        self.lookup_task = Task::ready(());
        let library = self.library.read(cx);
        let (title, season, episodes) = match entry {
            Some(Entry::File(index)) => match library.row(index) {
                Some(row) => (
                    row.parsed.title.clone(),
                    row.parsed.season.map(|s| s.to_string()).unwrap_or_default(),
                    join(&row.parsed.episodes),
                ),
                None => Default::default(),
            },
            Some(Entry::Group(group)) => {
                let title = library.group(group).map(|g| g.title.clone());
                (title.unwrap_or_default(), String::new(), String::new())
            }
            None => Default::default(),
        };
        for (input, value) in [
            (self.detail.search.clone(), title),
            (self.detail.season.clone(), season),
            (self.detail.episodes.clone(), episodes),
        ] {
            input.update(cx, |input, cx| input.set_value(value, window, cx));
        }
        self.load_poster(cx);
        cx.notify();
    }

    /// Fichiers concernés par le choix d'une œuvre ou d'un type.
    pub(crate) fn targets(&self, cx: &App) -> Vec<usize> {
        let library = self.library.read(cx);
        match self.current {
            Some(Entry::Group(group)) => library.files(group).to_vec(),
            Some(Entry::File(index)) => match library.row(index).and_then(|r| r.group) {
                Some(group) if self.detail.whole_series => library.files(group).to_vec(),
                _ => vec![index],
            },
            None => vec![],
        }
    }

    pub(crate) fn current_media<'a>(&self, library: &'a Library) -> Option<&'a MediaMatch> {
        match self.current? {
            Entry::Group(group) => library.group_media(group),
            Entry::File(index) => library.row(index)?.identification().map(|i| &i.media),
        }
    }

    pub(crate) fn load_poster(&mut self, cx: &mut Context<Self>) {
        let url = self
            .current_media(self.library.read(cx))
            .and_then(|media| media.poster_url.clone());
        let Some(url) = url else {
            self.poster = None;
            self.poster_task = Task::ready(());
            return;
        };
        if self.poster.as_ref().is_some_and(|(known, _)| *known == url) {
            return;
        }
        self.poster = None;
        let poster = fetch_poster(&self.services, url.clone());
        self.poster_task = cx.spawn(async move |this, cx| {
            let Some(image) = poster.await else { return };
            let _ = this.update(cx, |this, cx| {
                this.poster = Some((url, image));
                cx.notify();
            });
        });
    }

    /// Retient une œuvre pour la sélection.
    pub(crate) fn choose_media(&mut self, media: MediaMatch, cx: &mut Context<Self>) {
        let targets = self.targets(cx);
        self.identify_rows(&targets, Some(media), cx);
    }

    fn set_kind(&mut self, kind: MediaKind, window: &mut Window, cx: &mut Context<Self>) {
        let targets = self.targets(cx);
        self.library.update(cx, |library, _| {
            for &index in &targets {
                if let Some(row) = library.row_mut(index) {
                    row.parsed.kind = kind;
                    row.kind_locked = true;
                    row.candidates.clear();
                }
            }
            library.regroup();
        });
        // Les séries ont pu changer de numéro, ou disparaître : un film se
        // choisit seul.
        if let (Some(Entry::Group(_)), Some(&first)) = (self.current, targets.first()) {
            let group = self.library.read(cx).row(first).and_then(|r| r.group);
            self.current = None;
            let entry = group.map_or(Entry::File(first), Entry::Group);
            self.show(Some(entry), window, cx);
        }
        self.identify_rows(&targets, None, cx);
    }

    fn apply_numbers(&mut self, cx: &mut Context<Self>) {
        let Some(Entry::File(index)) = self.current else {
            return;
        };
        let season = self.detail.season.read(cx).value().trim().parse().ok();
        let episodes = parse_episodes(&self.detail.episodes.read(cx).value());
        let media = self.library.update(cx, |library, _| {
            let row = library.row_mut(index)?;
            row.parsed.season = season;
            row.parsed.episodes = episodes;
            row.identification().map(|i| i.media.clone())
        });
        self.identify_rows(&[index], media, cx);
    }

    fn search_title(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let title = self.detail.search.read(cx).value().to_string();
        let targets = self.targets(cx);
        let library = self.library.read(cx);
        let kind = self.current_kind(library);
        let first = targets.first().and_then(|&i| library.row(i));
        let locked = first.is_some_and(|r| r.kind_locked);
        let Some(kind) = kind.filter(|_| !title.trim().is_empty()) else {
            return;
        };
        let source = self.source(kind, cx);
        self.detail.searching = true;
        cx.notify();
        let identify = self.services.identify.clone();
        let settings = self.settings.clone();
        let job = self.services.runtime.spawn(async move {
            identify
                .search_manually(&title, kind, locked, source, &settings)
                .await
        });
        self.lookup_task = cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.detail.searching = false;
                match result {
                    Ok(Ok(found)) => this.library.update(cx, |library, cx| {
                        for index in targets {
                            if let Some(row) = library.row_mut(index) {
                                row.candidates.clone_from(&found);
                            }
                        }
                        cx.notify();
                    }),
                    Ok(Err(error)) => {
                        let message = provider_error(&error, cx);
                        this.notify_error(message.into(), window, cx);
                    }
                    Err(error) => this.notify_error(error.to_string(), window, cx),
                }
                cx.notify();
            });
        });
    }

    /// Source des recherches lancées depuis le panneau.
    fn source(&self, kind: MediaKind, cx: &App) -> ProviderId {
        if self.detail.anilist && kind == MediaKind::Anime {
            return ProviderId::AniList;
        }
        let first = self.targets(cx).first().copied();
        let row = first.and_then(|i| self.library.read(cx).row(i));
        row.and_then(|r| r.source)
            .unwrap_or(self.settings.source(kind))
            .provider()
    }

    /// Cherche le titre affiché chez une autre source, pour ces fichiers
    /// seulement.
    fn set_source(&mut self, source: ProviderId, window: &mut Window, cx: &mut Context<Self>) {
        self.detail.anilist = source == ProviderId::AniList;
        self.remember_source(source, cx);
        self.search_title(window, cx);
        cx.notify();
    }

    /// Garde la source des prochaines identifications des mêmes fichiers.
    fn remember_source(&mut self, source: ProviderId, cx: &mut Context<Self>) {
        let source = match source {
            ProviderId::Tmdb => EpisodeSource::Tmdb,
            ProviderId::Tvdb => EpisodeSource::Tvdb,
            ProviderId::AniList => return,
        };
        let targets = self.targets(cx);
        self.library.update(cx, |library, _| {
            for index in targets {
                if let Some(row) = library.row_mut(index) {
                    row.source = Some(source);
                }
            }
        });
    }

    /// Remplace l'œuvre choisie par la même chez une autre source.
    fn switch_source(
        &mut self,
        media: MediaMatch,
        target: ProviderId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.detail.searching = true;
        cx.notify();
        let identify = self.services.identify.clone();
        let settings = self.settings.clone();
        let targets = self.targets(cx);
        let job = self
            .services
            .runtime
            .spawn(async move { identify.switch_source(&media, target, &settings).await });
        self.lookup_task = cx.spawn_in(window, async move |this, cx| {
            let result = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.detail.searching = false;
                match result {
                    Ok(Ok(Some(found))) => {
                        this.detail.anilist = false;
                        this.remember_source(target, cx);
                        this.identify_rows(&targets, Some(found), cx);
                    }
                    Ok(Ok(None)) => {
                        let source = [("provider", text(target.label()))];
                        let message = tr_with(cx, "detail-no-link", &source);
                        window.push_notification(Notification::info(message), cx);
                    }
                    Ok(Err(error)) => {
                        let message = provider_error(&error, cx);
                        this.notify_error(message.into(), window, cx);
                    }
                    Err(error) => this.notify_error(error.to_string(), window, cx),
                }
                cx.notify();
            });
        });
    }

    fn render_tabs(&self, cx: &mut Context<Self>) -> TabBar {
        let selected = DetailTab::ALL.iter().position(|t| t.0 == self.detail.tab);
        TabBar::new("detail-tabs")
            .underline()
            .children(DetailTab::ALL.map(|(_, key)| Tab::new().label(tr(cx, key))))
            .selected_index(selected.unwrap_or_default())
            .on_click(cx.listener(|this, index: &usize, _, cx| {
                this.detail.tab = DetailTab::ALL[*index].0;
                cx.notify();
            }))
    }

    fn render_kind(&self, kind: MediaKind, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap_2()
            .child(section_title(tr(cx, "detail-kind")))
            .child(
                RadioGroup::horizontal("detail-kind")
                    .children(
                        MediaKind::ALL
                            .map(|k| Radio::new(kind_label(k, cx)).label(kind_label(k, cx))),
                    )
                    .selected_index(MediaKind::ALL.iter().position(|k| *k == kind))
                    .on_change(cx.listener(|this, index: &usize, window, cx| {
                        this.set_kind(MediaKind::ALL[*index], window, cx);
                    })),
            )
    }

    fn render_source(
        &self,
        kind: MediaKind,
        chosen: Option<&MediaMatch>,
        cx: &mut Context<Self>,
    ) -> Div {
        // AniList ne connaît que les animes.
        let sources: Vec<ProviderId> = [ProviderId::Tmdb, ProviderId::Tvdb]
            .into_iter()
            .chain((kind == MediaKind::Anime).then_some(ProviderId::AniList))
            .collect();
        let current = self.source(kind, cx);
        let selected = sources.iter().position(|s| *s == current);
        // AniList ne publie pas les identifiants des autres sources.
        let other = chosen.and_then(|media| match media.provider {
            ProviderId::Tmdb => Some((media.clone(), ProviderId::Tvdb)),
            ProviderId::Tvdb => Some((media.clone(), ProviderId::Tmdb)),
            ProviderId::AniList => None,
        });
        let switch = other.map(|(media, target)| {
            let label = tr_with(cx, "detail-switch", &[("provider", text(target.label()))]);
            Button::new("switch-source")
                .small()
                .label(label)
                .disabled(self.detail.searching || self.is_busy())
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.switch_source(media.clone(), target, window, cx);
                }))
        });
        v_flex()
            .gap_2()
            .child(section_title(tr(cx, "detail-source")))
            .child(
                RadioGroup::horizontal("detail-source")
                    .children(
                        sources
                            .iter()
                            .map(|s| Radio::new(s.label()).label(s.label())),
                    )
                    .selected_index(selected)
                    .on_change(cx.listener(move |this, index: &usize, window, cx| {
                        this.set_source(sources[*index], window, cx);
                    })),
            )
            // Dans sa propre ligne, pour ne pas prendre toute la largeur.
            .children(switch.map(|button| h_flex().child(button)))
    }

    pub(crate) fn render_detail(&self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let panel = v_flex()
            .id("detail")
            .w(px(330.))
            .h_full()
            .flex_shrink_0()
            .overflow_y_scroll()
            .border_l_1()
            .border_color(cx.theme().border)
            .p_4()
            .gap_4();
        let library = self.library.read(cx);
        let Some((entry, kind)) = self.current.zip(self.current_kind(library)) else {
            return panel
                .child(section_title(tr(cx, "detail-title")))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr(cx, "detail-empty")),
                )
                .into_any_element();
        };
        let media = self.current_media(library).cloned();
        let (fallback, summary, candidates, searching) = match entry {
            Entry::File(index) => {
                let Some(row) = library.row(index) else {
                    return panel.into_any_element();
                };
                (
                    row.file.file_name(),
                    file_summary(library, row, cx),
                    row.candidates.clone(),
                    row.status() == Status::Searching,
                )
            }
            Entry::Group(group) => (
                library
                    .group(group)
                    .map_or_else(String::new, |g| g.title.clone()),
                series_summary(library, group, cx),
                library.group_candidates(group),
                library.group_status(group).0 == Status::Searching,
            ),
        };
        let is_file = matches!(entry, Entry::File(_));
        let series_size = self
            .current_group(cx)
            .filter(|_| is_file)
            .map(|group| library.files(group).len());
        panel
            .child(self.render_identity(fallback, media.as_ref(), cx))
            .child(summary)
            .when(is_file && kind.is_episodic(), |this| {
                this.child(self.render_numbers(cx))
            })
            .when_some(series_size, |this, size| {
                this.child(
                    Checkbox::new("whole-series")
                        .label(tr_with(
                            cx,
                            "detail-whole-series",
                            &[("count", count(size))],
                        ))
                        .checked(self.detail.whole_series)
                        .on_change(cx.listener(|this, checked: &bool, _, cx| {
                            this.detail.whole_series = *checked;
                            cx.notify();
                        })),
                )
            })
            .child(self.render_tabs(cx))
            .map(|this| match self.detail.tab {
                DetailTab::Search => this
                    .child(self.render_kind(kind, cx))
                    .child(self.render_source(kind, media.as_ref(), cx))
                    .child(self.render_candidates(
                        &candidates,
                        media.as_ref(),
                        kind,
                        searching,
                        cx,
                    )),
                DetailTab::Tracks => this.child(self.render_tracks(cx)),
            })
            .into_any_element()
    }

    fn current_kind(&self, library: &Library) -> Option<MediaKind> {
        let index = match self.current? {
            Entry::File(index) => index,
            Entry::Group(group) => *library.files(group).first()?,
        };
        library.row(index).map(Row::kind)
    }

    fn render_identity(
        &self,
        fallback: String,
        media: Option<&MediaMatch>,
        cx: &Context<Self>,
    ) -> Div {
        let title = media.map_or(fallback, |m| m.title.clone());
        let subtitle = media.map(|m| {
            let year = m.year.map(|y| y.to_string());
            let original = m.original_title.clone().filter(|o| *o != m.title);
            let parts: Vec<_> = year.into_iter().chain(original).collect();
            parts.join(" · ")
        });
        let overview = media.and_then(|m| m.overview.clone());
        let poster = self.poster.as_ref().map(|(_, image)| image.clone());
        v_flex()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .items_start()
                    .when_some(poster, |this, image| {
                        this.child(
                            img(image)
                                .id("poster")
                                .aria_label(tr_with(
                                    cx,
                                    "detail-poster",
                                    &[("title", text(&title))],
                                ))
                                .w(px(92.))
                                .h(px(138.))
                                .flex_shrink_0()
                                .rounded(cx.theme().radius)
                                .object_fit(ObjectFit::Cover),
                        )
                    })
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_1()
                            .child(div().text_lg().font_semibold().child(title))
                            .when_some(subtitle, |this, subtitle| {
                                this.child(
                                    div()
                                        .text_sm()
                                        .text_color(cx.theme().muted_foreground)
                                        .child(subtitle),
                                )
                            }),
                    ),
            )
            .when_some(overview, |this, overview| {
                this.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .line_clamp(4)
                        .child(overview),
                )
            })
    }

    fn render_numbers(&self, cx: &mut Context<Self>) -> Div {
        let field = |key: &str, input: &Entity<InputState>| {
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(div().text_sm().child(tr(cx, key)))
                .child(Input::new(input).aria_label(tr(cx, key)))
        };
        v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .items_end()
                    .child(field("detail-season", &self.detail.season))
                    .child(field("detail-episodes", &self.detail.episodes))
                    .child(
                        Button::new("apply-numbers")
                            .label(tr(cx, "detail-apply"))
                            .on_click(cx.listener(|this, _, _, cx| this.apply_numbers(cx))),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr(cx, "detail-absolute")),
            )
    }

    fn render_candidates(
        &self,
        candidates: &[MediaMatch],
        chosen: Option<&MediaMatch>,
        kind: MediaKind,
        searching: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let empty = candidates.is_empty() && !searching;
        let cards: Vec<_> = candidates
            .iter()
            .enumerate()
            .map(|(ix, media)| {
                let active = chosen.is_some_and(|c| c.is_same(media));
                self.render_candidate(ix, media, active, cx)
            })
            .collect();
        v_flex()
            .gap_2()
            .child(section_title(tr(cx, "detail-search")))
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.detail.search).aria_label(tr(cx, "detail-search")),
                        ),
                    )
                    .child(
                        Button::new("search-title")
                            .label(tr(cx, "detail-search-action"))
                            .loading(self.detail.searching)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.search_title(window, cx)),
                            ),
                    ),
            )
            .child(section_title(tr(cx, "detail-candidates")))
            .when(empty, |this| {
                this.child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr(
                            cx,
                            if kind == MediaKind::Anime {
                                "detail-no-anime"
                            } else {
                                "detail-no-candidate"
                            },
                        )),
                )
            })
            .children(cards)
    }

    fn render_candidate(
        &self,
        ix: usize,
        media: &MediaMatch,
        active: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let facts: Vec<_> = media
            .year
            .map(|y| y.to_string())
            .into_iter()
            .chain([kind_label(media.kind, cx).to_string()])
            .chain([media.provider.label().to_owned()])
            .collect();
        let (choice, shown, opened) = (media.clone(), media.clone(), media.clone());
        let view = tr(cx, "sheet-view");
        h_flex()
            .gap_2()
            .p_2()
            .items_center()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(if active {
                cx.theme().primary
            } else {
                cx.theme().border
            })
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .items_start()
                    .gap_1()
                    .child(
                        v_flex()
                            .id(("candidate", ix))
                            .w_full()
                            .cursor_pointer()
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_sheet(&shown, active, window, cx);
                            }))
                            .child(div().text_sm().font_medium().child(media.title.clone()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(facts.join(" · ")),
                            ),
                    )
                    .child(
                        Button::new(("sheet", ix))
                            .link()
                            .xsmall()
                            .accessibility_label(format!("{view} : {}", media.title))
                            .label(view)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.open_sheet(&opened, active, window, cx);
                            })),
                    ),
            )
            .child(if active {
                h_flex()
                    .gap_1()
                    .flex_shrink_0()
                    .text_sm()
                    .child(Icon::new(IconName::Check).small())
                    .child(tr(cx, "detail-chosen"))
                    .into_any_element()
            } else {
                let label = tr(cx, "detail-choose");
                Button::new(("choose", ix))
                    .small()
                    .accessibility_label(format!("{label} : {}", media.title))
                    .label(label)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.choose_media(choice.clone(), cx);
                    }))
                    .into_any_element()
            })
    }
}

pub(crate) fn section_title(label: impl IntoElement) -> Div {
    div().text_sm().font_semibold().child(label)
}

fn file_summary(library: &Library, row: &Row, cx: &App) -> Div {
    let companions = row.file.companions.len();
    let new_name = library.new_name(row);
    v_flex()
        .gap_4()
        .child(
            v_flex()
                .gap_2()
                .child(name_line(tr(cx, "col-current"), row.file.file_name(), cx))
                .children(new_name.map(|name| name_line(tr(cx, "col-new"), name, cx))),
        )
        .child(
            v_flex()
                .gap_1()
                .text_sm()
                .child(status_badge(row.status(), cx))
                .children(explanation(row, cx))
                .when(companions > 0, |this| {
                    this.child(div().text_color(cx.theme().muted_foreground).child(tr_with(
                        cx,
                        "detail-companions",
                        &[("count", count(companions))],
                    )))
                }),
        )
}

fn series_summary(library: &Library, group: usize, cx: &App) -> Div {
    v_flex()
        .gap_1()
        .text_sm()
        .child(episode_count(library.files(group).len(), cx))
        .child(group_badge(library, group, cx))
        .child(
            div()
                .text_color(cx.theme().muted_foreground)
                .child(tr(cx, "detail-series-help")),
        )
}

/// Nom complet : le tableau peut l'avoir tronqué.
fn name_line(label: SharedString, name: String, cx: &App) -> Div {
    v_flex()
        .text_sm()
        .child(div().text_color(cx.theme().muted_foreground).child(label))
        .child(div().w_full().child(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_episode_lists() {
        assert_eq!(parse_episodes("3"), [3]);
        assert_eq!(parse_episodes("1, 2"), [1, 2]);
        assert_eq!(parse_episodes("4-6"), [4, 5, 6]);
        assert_eq!(parse_episodes("x, 9-1, 1-9999"), Vec::<u32>::new());
        assert_eq!(join(&[1, 2]), "1, 2");
    }
}
