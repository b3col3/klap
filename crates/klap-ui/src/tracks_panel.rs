//! Pistes audio et sous-titres : choix par vidéo et réglages par type.

use std::collections::BTreeSet;

use gpui_kit::{
    AnyElement, App, Context, Div, ElementId, IntoElement, ParentElement as _, SharedString,
    Styled as _,
    component::{
        ActiveTheme as _, Disableable as _, Sizable as _, StyledExt as _,
        button::Button,
        checkbox::Checkbox,
        h_flex,
        radio::{Radio, RadioGroup},
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
};
use klap_domain::{Language, MediaKind, Track, TrackChoice, TrackKey, TrackKind};

use crate::{
    app::KlapApp,
    detail::section_title,
    i18n::{count, text, tr, tr_with},
    library::{Entry, Library, TrackInfo, TrackLine},
    messages::kind_label,
    settings_page::{help, section},
};

/// Langues toujours proposées dans les réglages.
const COMMON: [&str; 6] = ["fr", "en", "ja", "de", "es", "it"];

fn kind_name(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Audio => "tracks-audio",
        TrackKind::Subtitle => "tracks-subtitles",
    }
}

fn language_name(language: &Language, cx: &App) -> SharedString {
    if language.is_unknown() {
        tr(cx, "tracks-unknown")
    } else {
        language.native_name().to_owned().into()
    }
}

/// « E-AC-3 · 5.1 · forcés »
fn details(track: &Track, cx: &App) -> String {
    let channels = track.channels.map(|n| match n {
        1 => "1.0".to_owned(),
        2 => "2.0".to_owned(),
        6 => "5.1".to_owned(),
        8 => "7.1".to_owned(),
        n => format!("{n} ch"),
    });
    let mut parts = vec![track.codec.clone()];
    parts.extend(channels.filter(|_| track.kind == TrackKind::Audio));
    let subtitle = track.kind == TrackKind::Subtitle;
    for (shown, key) in [
        (subtitle && track.is_forced(), "tracks-forced"),
        (track.is_for_hearing_impaired(), "tracks-sdh"),
        (track.visual_impaired, "tracks-described"),
        (track.commentary, "tracks-commentary"),
    ] {
        if shown {
            parts.push(tr(cx, key).into());
        }
    }
    parts.retain(|p| !p.is_empty());
    parts.join(" · ")
}

impl KlapApp {
    fn change_tracks(
        &mut self,
        cx: &mut Context<Self>,
        change: impl Fn(&mut TrackChoice, &[TrackKey]),
    ) {
        let targets = self.targets(cx);
        self.library.update(cx, |library, cx| {
            library.choose_tracks(&targets, |choice, tracks| change(choice, tracks.keys()));
            library.refresh();
            cx.notify();
        });
        self.sync_table(cx);
    }

    pub(crate) fn render_tracks(&self, cx: &mut Context<Self>) -> AnyElement {
        let library = self.library.read(cx);
        let shown = match self.current {
            Some(Entry::Group(group)) => library.files(group).to_vec(),
            Some(Entry::File(index)) => vec![index],
            None => vec![],
        };
        if let [index] = shown[..]
            && let Some(note) = library.row(index).and_then(|r| note(&r.tracks, cx))
        {
            return muted(note, cx).into_any_element();
        }
        let chosen = shown
            .iter()
            .filter_map(|&i| library.row(i))
            .any(|r| !r.choice.is_empty());
        let lists = TrackKind::ALL.map(|kind| (kind, library.track_lines(&shown, kind)));
        v_flex()
            .gap_4()
            .children(
                lists
                    .into_iter()
                    .map(|(kind, lines)| self.render_track_list(kind, &lines, shown.len(), cx)),
            )
            .when(chosen, |this| {
                this.child(
                    h_flex().child(
                        Button::new("reset-tracks")
                            .small()
                            .label(tr(cx, "tracks-reset"))
                            .disabled(self.is_busy())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.change_tracks(cx, |choice, _| {
                                    *choice = TrackChoice::default()
                                });
                            })),
                    ),
                )
            })
            .into_any_element()
    }

    fn render_track_list(
        &self,
        kind: TrackKind,
        lines: &[TrackLine],
        files: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let editable = lines.iter().any(|l| l.editable);
        let launched = lines.iter().position(|l| l.launch);
        let busy = self.is_busy();
        let mut list = v_flex().gap_2().child(
            h_flex()
                .justify_between()
                .child(section_title(tr(cx, kind_name(kind))))
                .when(editable, |this| {
                    this.child(muted(tr(cx, "tracks-launch"), cx))
                }),
        );
        if lines.is_empty() {
            return list.child(muted(tr(cx, "tracks-none"), cx));
        }
        let id = |name: &str, index: usize| -> ElementId {
            SharedString::from(format!("{name}-{}-{index}", kind_name(kind))).into()
        };
        for (index, line) in lines.iter().enumerate() {
            let language = language_name(&line.track.language, cx);
            let name: SharedString = match &line.track.title {
                Some(title) => format!("{language} — {title}").into(),
                None => language,
            };
            let mut detail = details(&line.track, cx);
            if line.files < files {
                let partial = tr_with(
                    cx,
                    "tracks-partial",
                    &[("count", count(line.files)), ("total", count(files))],
                );
                detail = format!("{detail} · {partial}");
            }
            let (keep, launch) = (line.key.clone(), line.key.clone());
            let described = v_flex()
                .flex_1()
                .min_w_0()
                .text_sm()
                .child(div().w_full().child(name.clone()))
                .child(muted(detail, cx).text_xs());
            let label = tr_with(cx, "tracks-launch-label", &[("name", text(&name))]);
            list = list.child(
                h_flex()
                    .gap_2()
                    .items_start()
                    .when(line.editable, |this| {
                        this.child(
                            Checkbox::new(id("keep", index))
                                .accessibility_label(name)
                                .checked(line.keep == Some(true))
                                .indeterminate(line.keep.is_none())
                                .disabled(line.last || busy)
                                .on_change(cx.listener(move |this, checked: &bool, _, cx| {
                                    let (key, checked) = (keep.clone(), *checked);
                                    this.change_tracks(cx, |choice, keys| {
                                        if keys.contains(&key) {
                                            choice.keep.insert(key.clone(), checked);
                                        }
                                    });
                                })),
                        )
                    })
                    .child(described)
                    .when(line.editable, |this| {
                        this.child(
                            Radio::new(id("launch", index))
                                .accessibility_label(label)
                                .checked(launched == Some(index))
                                .disabled(line.keep == Some(false) || busy)
                                .on_change(cx.listener(move |this, _: &bool, _, cx| {
                                    let key = launch.clone();
                                    this.change_tracks(cx, |choice, keys| {
                                        if keys.contains(&key) {
                                            choice.launch.insert(kind, Some(key.clone()));
                                        }
                                    });
                                })),
                        )
                    }),
            );
        }
        if editable && kind == TrackKind::Subtitle {
            let label = tr(cx, "tracks-no-subtitle");
            list = list.child(
                h_flex()
                    .justify_between()
                    .text_sm()
                    .child(label.clone())
                    .child(
                        Radio::new("launch-none")
                            .accessibility_label(label)
                            .checked(launched.is_none())
                            .disabled(busy)
                            .on_change(cx.listener(move |this, _: &bool, _, cx| {
                                this.change_tracks(cx, |choice, _| {
                                    choice.launch.insert(kind, None);
                                });
                            })),
                    ),
            );
        }
        list
    }

    // --- Réglages -----------------------------------------------------------

    pub(crate) fn render_track_rules(&self, cx: &mut Context<Self>) -> Div {
        let found = found_languages(self.library.read(cx));
        let mut section = section("settings-tracks", cx)
            .child(help("settings-tracks-help", cx))
            .child(help("settings-tracks-auto", cx));
        for media in MediaKind::ALL {
            let mut block = v_flex()
                .gap_3()
                .child(div().text_sm().font_semibold().child(kind_label(media, cx)));
            for kind in TrackKind::ALL {
                block = block.child(self.render_languages(media, kind, &found, cx));
            }
            section = section.child(block);
        }
        section
    }

    fn render_languages(
        &self,
        media: MediaKind,
        kind: TrackKind,
        found: &BTreeSet<Language>,
        cx: &mut Context<Self>,
    ) -> Div {
        let rules = self.settings.tracks(media);
        let (kept, launched) = (rules.kept(kind), rules.launched(kind));
        let mut languages: Vec<Language> = COMMON.map(Language::new).into();
        for language in found.iter().chain(kept).chain(launched) {
            if !languages.contains(language) {
                languages.push(language.clone());
            }
        }
        let id = |name: &str, code: &str| -> SharedString {
            format!("{name}-{media:?}-{kind:?}-{code}")
                .to_lowercase()
                .into()
        };
        let title = match kind {
            TrackKind::Audio => "settings-tracks-audio",
            TrackKind::Subtitle => "settings-tracks-subtitles",
        };
        // On ne peut lancer qu'une langue gardée.
        let playable: Vec<Language> = languages
            .iter()
            .filter(|l| kept.is_empty() || kept.contains(l))
            .cloned()
            .collect();
        let selected = match launched {
            Some(language) => playable.iter().position(|l| l == language).map(|i| i + 1),
            None => Some(0),
        };
        let mut options =
            vec![Radio::new(id("launch", "unchanged")).label(tr(cx, "settings-tracks-unchanged"))];
        options.extend(
            playable
                .iter()
                .map(|l| Radio::new(id("launch", l.code())).label(language_name(l, cx))),
        );
        v_flex()
            .gap_1p5()
            .text_sm()
            .child(muted(tr(cx, title), cx))
            .child(
                h_flex()
                    .flex_wrap()
                    .gap_3()
                    .children(languages.iter().map(|language| {
                        let language = language.clone();
                        Checkbox::new(id("keep", language.code()))
                            .label(language_name(&language, cx))
                            .checked(kept.contains(&language))
                            .on_change(cx.listener(move |this, checked: &bool, window, cx| {
                                let (language, checked) = (language.clone(), *checked);
                                this.change_settings(window, cx, |s| {
                                    let rules = s.tracks_mut(media);
                                    if checked {
                                        rules.kept_mut(kind).insert(language);
                                    } else {
                                        rules.kept_mut(kind).remove(&language);
                                    }
                                    let kept = rules.kept(kind);
                                    let playable = rules
                                        .launched(kind)
                                        .is_none_or(|l| kept.is_empty() || kept.contains(l));
                                    if !playable {
                                        rules.set_launched(kind, None);
                                    }
                                });
                            }))
                    })),
            )
            .child(muted(tr(cx, "settings-tracks-launch"), cx))
            .child(
                RadioGroup::horizontal(id("launch", "group"))
                    .children(options)
                    .selected_index(selected)
                    .on_change(cx.listener(move |this, index: &usize, window, cx| {
                        let language = index.checked_sub(1).map(|i| playable[i].clone());
                        this.change_settings(window, cx, |s| {
                            s.tracks_mut(media).set_launched(kind, language);
                        });
                    })),
            )
    }
}

fn found_languages(library: &Library) -> BTreeSet<Language> {
    library
        .rows()
        .iter()
        .filter_map(|r| r.known_tracks())
        .flat_map(|t| &t.list)
        .map(|t| t.language.clone())
        .filter(|l| !l.is_unknown())
        .collect()
}

/// Raison pour laquelle les pistes d'une vidéo ne sont pas affichées.
fn note(tracks: &TrackInfo, cx: &App) -> Option<SharedString> {
    match tracks {
        TrackInfo::Known(_) => None,
        TrackInfo::Unread => Some("…".into()),
        TrackInfo::Unsupported => Some(tr(cx, "tracks-unsupported")),
        TrackInfo::Unreadable(detail) => Some(tr_with(
            cx,
            "tracks-unreadable",
            &[("detail", text(detail))],
        )),
    }
}

fn muted(label: impl IntoElement, cx: &App) -> Div {
    div()
        .text_sm()
        .text_color(cx.theme().muted_foreground)
        .child(label)
}
