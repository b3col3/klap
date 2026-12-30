use gpui_kit::{
    AnyElement, App, Context, Div, Entity, Hsla, InteractiveElement as _, IntoElement,
    ParentElement as _, SharedString, Stateful, StatefulInteractiveElement as _, Styled as _,
    WeakEntity, Window,
    component::{
        ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _, StyledExt as _,
        button::{Button, ButtonVariants as _},
        checkbox::Checkbox,
        empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle},
        h_flex,
        table::{Column, ColumnSort, TableDelegate, TableState},
        tooltip::Tooltip,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};

use klap_domain::TrackKind;

use crate::{
    app::KlapApp,
    i18n::{count, text, tr, tr_with},
    library::{Entry, Library, Row, SortKey, Status},
    messages::{explanation, status_label},
};

const SELECT: usize = 0;
const STATUS: usize = 1;
const CURRENT: usize = 2;
const NEW: usize = 3;
const TRACKS: usize = 4;
const SOURCE: usize = 5;

pub struct FilesTable {
    app: WeakEntity<KlapApp>,
    library: Entity<Library>,
}

impl FilesTable {
    pub fn new(app: WeakEntity<KlapApp>, library: Entity<Library>) -> Self {
        Self { app, library }
    }

    /// Série ou fichier affiché à une ligne du tableau.
    pub fn entry(&self, row_ix: usize, cx: &App) -> Option<Entry> {
        self.library.read(cx).visible().get(row_ix).copied()
    }

    fn cell(&self, row_ix: usize, col_ix: usize, cx: &App) -> Option<SharedString> {
        let library = self.library.read(cx);
        let row = match *library.visible().get(row_ix)? {
            Entry::File(index) => library.row(index)?,
            Entry::Group(group) => return group_cell(library, group, col_ix, cx),
        };
        match col_ix {
            CURRENT => Some(row.file.file_name().into()),
            NEW => library.new_name(row).map(Into::into),
            SOURCE => row
                .identification()
                .map(|i| i.media.provider.label().into()),
            STATUS => Some(status_label(row.status(), cx)),
            TRACKS => track_counts(row).map(|counts| track_summary(counts, cx)),
            _ => None,
        }
    }
}

/// Pistes audio gardées, sous-titres gardés, pistes retirées.
fn track_counts(row: &Row) -> Option<[usize; 3]> {
    let tracks = row.known_tracks()?;
    let [audio, subtitles] = TrackKind::ALL.map(|kind| tracks.kept(kind));
    Some([audio, subtitles, tracks.edit.remove.len()])
}

/// « 1 audio · 2 ST (−5) »
fn track_summary([audio, subtitles, removed]: [usize; 3], cx: &App) -> SharedString {
    let kept = tr_with(
        cx,
        "tracks-kept",
        &[("audio", count(audio)), ("subtitles", count(subtitles))],
    );
    match removed {
        0 => kept,
        _ => format!("{kept} (−{removed})").into(),
    }
}

fn group_cell(library: &Library, group: usize, col_ix: usize, cx: &App) -> Option<SharedString> {
    match col_ix {
        CURRENT => {
            let known = library.group(group)?;
            let episodes = episode_count(known.members.len(), cx);
            Some(format!("{} · {episodes}", known.title).into())
        }
        NEW => {
            let Some(media) = library.group_media(group) else {
                let mixed = library.is_mixed(group);
                return mixed.then(|| tr(cx, "series-mixed"));
            };
            Some(match media.year {
                Some(year) => format!("{} ({year})", media.title).into(),
                None => media.title.clone().into(),
            })
        }
        SOURCE => Some(library.group_media(group)?.provider.label().into()),
        STATUS => Some(group_status_label(library, group, cx)),
        TRACKS => {
            let files = library.files(group).iter();
            let mut all = files.map(|&i| track_counts(library.row(i)?));
            let first = all.next()??;
            let same = all.all(|other| other == Some(first));
            Some(if same {
                track_summary(first, cx)
            } else {
                tr(cx, "tracks-mixed")
            })
        }
        _ => None,
    }
}

pub fn episode_count(episodes: usize, cx: &App) -> SharedString {
    tr_with(cx, "series-episodes", &[("count", count(episodes))])
}

fn group_status_label(library: &Library, group: usize, cx: &App) -> SharedString {
    match library.group_status(group) {
        (status, 0) => status_label(status, cx),
        (_, attention) => tr_with(cx, "series-review", &[("count", count(attention))]),
    }
}

/// Statut résumé d'une série : « 3 à vérifier », sinon celui de ses épisodes.
pub fn group_badge(library: &Library, group: usize, cx: &App) -> Div {
    badge(
        library.group_status(group).0,
        group_status_label(library, group, cx),
        cx,
    )
}

pub fn status_style(status: Status, cx: &App) -> (IconName, Hsla) {
    let theme = cx.theme();
    // Teintes foncées en clair et claires en sombre, pour rester lisibles (AA).
    let (green, amber, red) = if theme.is_dark() {
        (0x4ade80, 0xfbbf24, 0xf87171)
    } else {
        (0x15803d, 0xa14a07, 0xb91c1c)
    };
    let color = |hex| Hsla::from(gpui_kit::rgb(hex));
    match status {
        Status::Ready => (IconName::CircleCheck, color(green)),
        Status::Review | Status::Incomplete => (IconName::TriangleAlert, color(amber)),
        Status::Conflict | Status::Failed => (IconName::CircleX, color(red)),
        Status::Unchanged => (IconName::Check, theme.muted_foreground),
        Status::Searching => (IconName::LoaderCircle, theme.muted_foreground),
        Status::Waiting => (IconName::Minus, theme.muted_foreground),
    }
}

pub fn status_badge(status: Status, cx: &App) -> Div {
    badge(status, status_label(status, cx), cx)
}

fn badge(status: Status, label: SharedString, cx: &App) -> Div {
    let (icon, color) = status_style(status, cx);
    h_flex()
        .gap_1p5()
        .items_center()
        .text_color(color)
        .child(Icon::new(icon).small())
        .child(label)
}

impl FilesTable {
    fn render_group_cell(&self, group: usize, col_ix: usize, cx: &App) -> AnyElement {
        let library = self.library.read(cx);
        let Some(known) = library.group(group) else {
            return div().into_any_element();
        };
        let app = self.app.clone();
        match col_ix {
            SELECT => {
                let (checked, selectable) = library.group_checked(group);
                let name = text(&known.title);
                h_flex()
                    .h_full()
                    .items_center()
                    .child(
                        Checkbox::new(("select-series", group))
                            .accessibility_label(tr_with(cx, "select-series", &[("name", name)]))
                            .checked(checked == Some(true))
                            .indeterminate(checked.is_none())
                            .disabled(!selectable)
                            .on_change(move |checked, _, cx| {
                                let checked = *checked;
                                let _ = app.update(cx, |app, cx| {
                                    app.check_group(group, checked, cx);
                                });
                            }),
                    )
                    .into_any_element()
            }
            STATUS => group_badge(library, group, cx).into_any_element(),
            CURRENT => {
                let collapsed = known.collapsed;
                let (icon, action) = if collapsed {
                    (IconName::ChevronRight, "series-unfold")
                } else {
                    (IconName::ChevronDown, "series-fold")
                };
                let name = text(&known.title);
                h_flex()
                    .w_full()
                    .min_w_0()
                    .gap_1()
                    .items_center()
                    .child(
                        Button::new(("fold", group))
                            .ghost()
                            .xsmall()
                            .icon(icon)
                            .accessibility_label(tr_with(cx, action, &[("name", name)]))
                            .on_click(move |_, window, cx| {
                                let _ = app.update(cx, |app, cx| {
                                    app.fold(group, !collapsed, window, cx);
                                });
                            }),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_semibold()
                            .child(known.title.clone()),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_color(cx.theme().muted_foreground)
                            .child(episode_count(known.members.len(), cx)),
                    )
                    .into_any_element()
            }
            _ => div()
                .w_full()
                .truncate()
                .text_color(cx.theme().muted_foreground)
                .child(group_cell(library, group, col_ix, cx).unwrap_or_else(|| "—".into()))
                .into_any_element(),
        }
    }
}

impl TableDelegate for FilesTable {
    fn columns_count(&self, _: &App) -> usize {
        6
    }

    fn rows_count(&self, cx: &App) -> usize {
        self.library.read(cx).visible().len()
    }

    fn column(&self, col_ix: usize, cx: &App) -> Column {
        let column = |key: &'static str, width: f32| Column::new(key, tr(cx, key)).width(px(width));
        match col_ix {
            SELECT => column("col-select", 44.)
                .resizable(false)
                .movable(false)
                .selectable(false),
            CURRENT => column("col-current", 230.).sortable(),
            NEW => column("col-new", 270.).sortable(),
            STATUS => column("col-status", 120.).sortable(),
            TRACKS => column("col-tracks", 150.),
            _ => column("col-source", 80.),
        }
    }

    fn perform_sort(
        &mut self,
        col_ix: usize,
        sort: ColumnSort,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) {
        let key = match col_ix {
            CURRENT => SortKey::Current,
            NEW => SortKey::New,
            _ => SortKey::Status,
        };
        let sort = match sort {
            ColumnSort::Ascending => Some((key, true)),
            ColumnSort::Descending => Some((key, false)),
            ColumnSort::Default => None,
        };
        self.library.update(cx, |library, cx| {
            library.set_sort(sort);
            cx.notify();
        });
        // Le tableau est en cours de modification : la sélection suit juste après.
        let app = self.app.clone();
        cx.defer(move |cx| {
            let _ = app.update(cx, |app, cx| app.sync_table(cx));
        });
    }

    fn render_th(
        &mut self,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        if col_ix != SELECT {
            return self.column(col_ix, cx).name.into_any_element();
        }
        let checked = self.library.read(cx).visible_checked();
        let app = self.app.clone();
        Checkbox::new("select-all")
            .accessibility_label(tr(cx, "select-all"))
            .checked(checked == Some(true))
            .indeterminate(checked.is_none())
            .on_change(move |checked, _, cx| {
                let checked = *checked;
                let _ = app.update(cx, |app, cx| app.check_visible(checked, cx));
            })
            .into_any_element()
    }

    fn render_tr(
        &mut self,
        row_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> Stateful<Div> {
        let series = matches!(self.entry(row_ix, cx), Some(Entry::Group(_)));
        div()
            .id(("file", row_ix))
            .when(series, |this| this.bg(cx.theme().muted))
    }

    fn render_td(
        &mut self,
        row_ix: usize,
        col_ix: usize,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let library = self.library.read(cx);
        let index = match library.visible().get(row_ix) {
            Some(Entry::Group(group)) => {
                return self.render_group_cell(*group, col_ix, cx);
            }
            Some(Entry::File(index)) => Some(*index),
            None => None,
        };
        let Some((index, row)) = index.and_then(|i| Some((i, library.row(i)?))) else {
            return div().into_any_element();
        };
        let status = row.status();
        match col_ix {
            SELECT => {
                let app = self.app.clone();
                let name = text(row.file.file_name());
                let checkbox = Checkbox::new(("select", index))
                    .accessibility_label(tr_with(cx, "select-file", &[("name", name)]))
                    .checked(row.checked)
                    .disabled(row.identification().is_none())
                    .on_change(move |checked, _, cx| {
                        let checked = *checked;
                        let _ = app.update(cx, |app, cx| app.check(index, checked, cx));
                    });
                h_flex()
                    .h_full()
                    .items_center()
                    .child(checkbox)
                    .into_any_element()
            }
            STATUS => {
                let reason = explanation(row, cx);
                status_badge(status, cx)
                    .id(("status", index))
                    .when_some(reason, |this, reason| {
                        this.tooltip(move |window, cx| {
                            Tooltip::new(reason.clone()).build(window, cx)
                        })
                    })
                    .into_any_element()
            }
            _ => {
                let muted =
                    matches!(col_ix, SOURCE | TRACKS) || (col_ix == NEW && status != Status::Ready);
                let label = self.cell(row_ix, col_ix, cx).unwrap_or_else(|| "—".into());
                let full = label.clone();
                div()
                    .id((
                        if col_ix == NEW { "new" } else { "text" },
                        index * 8 + col_ix,
                    ))
                    .w_full()
                    .truncate()
                    .when(col_ix == CURRENT && row.group.is_some(), |this| this.pl_6())
                    .when(muted, |this| this.text_color(cx.theme().muted_foreground))
                    .when(col_ix != SOURCE, |this| {
                        this.tooltip(move |window, cx| Tooltip::new(full.clone()).build(window, cx))
                    })
                    .child(label)
                    .into_any_element()
            }
        }
    }

    fn cell_label(&self, row_ix: usize, col_ix: usize, cx: &App) -> Option<SharedString> {
        self.cell(row_ix, col_ix, cx)
    }

    fn cell_text(&self, row_ix: usize, col_ix: usize, cx: &App) -> String {
        self.cell(row_ix, col_ix, cx).unwrap_or_default().into()
    }

    fn render_empty(
        &mut self,
        _: &mut Window,
        cx: &mut Context<TableState<Self>>,
    ) -> impl IntoElement {
        let library = self.library.read(cx);
        let (title, body) = match (library.rows().is_empty(), library.has_subfolders()) {
            (true, true) => ("empty-title", "empty-text"),
            (true, false) => ("empty-title", "empty-direct"),
            (false, _) => ("no-result-title", "no-result-text"),
        };
        Empty::new().size_full().header(
            EmptyHeader::new()
                .title(EmptyTitle::new().child(tr(cx, title)))
                .description(EmptyDescription::new().child(tr(cx, body))),
        )
    }
}
