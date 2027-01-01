use gpui_kit::{
    AnyElement, Context, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _,
    component::{
        ActiveTheme as _, Disableable as _, IconName, Sizable as _, StyledExt as _,
        button::Button,
        empty::{Empty, EmptyDescription, EmptyHeader, EmptyTitle},
        h_flex,
        tag::Tag,
        v_flex,
    },
    div,
    prelude::FluentBuilder as _,
    px,
};
use jiff::{Timestamp, tz::TimeZone};
use klap_application::Batch;

use crate::{
    app::KlapApp,
    i18n::{count, tr, tr_with},
};

const SHOWN_BATCHES: usize = 50;
const SHOWN_MOVES: usize = 8;

fn date(id: u64) -> String {
    i64::try_from(id)
        .ok()
        .and_then(|ms| Timestamp::from_millisecond(ms).ok())
        .map(|t| {
            t.to_zoned_datetime(TimeZone::system())
                .strftime("%d/%m/%Y %H:%M")
                .to_string()
        })
        .unwrap_or_default()
}

impl KlapApp {
    pub(crate) fn render_history(&self, cx: &mut Context<Self>) -> AnyElement {
        let batches: Vec<&Batch> = self
            .batches
            .iter()
            .rev()
            .filter(|b| b.undone || !b.net_moves().is_empty())
            .take(SHOWN_BATCHES)
            .collect();
        if batches.is_empty() {
            return Empty::new()
                .size_full()
                .header(
                    EmptyHeader::new()
                        .title(EmptyTitle::new().child(tr(cx, "history-empty-title")))
                        .description(EmptyDescription::new().child(tr(cx, "history-empty-text"))),
                )
                .into_any_element();
        }
        let can_undo = self.batches.iter().any(Batch::can_undo);
        let cards: Vec<_> = batches
            .iter()
            .map(|b| render_batch(b, self.is_moving(), cx))
            .collect();
        v_flex()
            .id("history")
            .size_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(860.))
                    .p_6()
                    .gap_4()
                    .child(
                        h_flex()
                            .justify_between()
                            .child(div().text_xl().font_semibold().child(tr(cx, "nav-history")))
                            .when(can_undo, |this| {
                                this.child(
                                    Button::new("undo-last")
                                        .icon(IconName::Undo2)
                                        .label(tr(cx, "history-undo-last"))
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.undo(window, cx);
                                        })),
                                )
                            }),
                    )
                    .children(cards),
            )
            .into_any_element()
    }
}

fn render_batch(batch: &Batch, busy: bool, cx: &mut Context<KlapApp>) -> AnyElement {
    let (id, moves) = (batch.id, batch.moves());
    let name = |path: &std::path::Path| {
        path.file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    };
    let lines = moves.iter().take(SHOWN_MOVES).map(|m| {
        v_flex()
            .text_sm()
            .child(
                div()
                    .truncate()
                    .text_color(cx.theme().muted_foreground)
                    .child(name(&m.from)),
            )
            .child(div().truncate().child(format!("→ {}", name(&m.to))))
    });
    let more = moves.len().saturating_sub(SHOWN_MOVES);
    v_flex()
        .p_4()
        .gap_3()
        .border_1()
        .border_color(cx.theme().border)
        .rounded(cx.theme().radius)
        .child(
            h_flex()
                .gap_3()
                .items_center()
                .child(div().font_semibold().child(date(batch.id)))
                .child(
                    div()
                        .text_sm()
                        .text_color(cx.theme().muted_foreground)
                        .child(tr_with(
                            cx,
                            "history-count",
                            &[("count", count(moves.len()))],
                        )),
                )
                .when(batch.undone, |this| {
                    let state = if batch.redone {
                        "history-redone"
                    } else {
                        "history-undone"
                    };
                    this.child(Tag::secondary().small().child(tr(cx, state)))
                })
                .when(batch.can_redo(), |this| {
                    this.child(div().flex_1()).child(
                        Button::new(("redo", id))
                            .small()
                            .icon(IconName::Redo2)
                            .label(tr(cx, "history-redo"))
                            .disabled(busy)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                this.redo(id, window, cx);
                            })),
                    )
                }),
        )
        .children(lines)
        .when(more > 0, |this| {
            this.child(
                div()
                    .text_sm()
                    .text_color(cx.theme().muted_foreground)
                    .child(tr_with(cx, "history-more", &[("count", count(more))])),
            )
        })
        .into_any_element()
}
