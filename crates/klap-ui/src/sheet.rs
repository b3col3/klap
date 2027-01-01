//! Fiche d'une proposition, ouverte par-dessus la fenêtre avant de choisir.

use std::sync::Arc;

use gpui_kit::{
    AppContext as _, Context, Image, ImageFormat, InteractiveElement as _, IntoElement, ObjectFit,
    ParentElement as _, Render, StatefulInteractiveElement as _, Styled as _, StyledImage as _,
    Task, Window,
    component::{
        ActiveTheme as _, StyledExt as _, WindowExt as _,
        button::{Button, ButtonVariants as _},
        h_flex, v_flex,
    },
    div, img,
    prelude::FluentBuilder as _,
    px,
};
use klap_domain::MediaMatch;

use crate::{
    Services,
    app::KlapApp,
    i18n::{text, tr, tr_with},
    messages::kind_label,
};

/// Télécharge une affiche ; `None` si elle est absente ou injoignable.
pub(crate) fn fetch_poster(
    services: &Services,
    url: String,
) -> impl Future<Output = Option<Arc<Image>>> + use<> {
    let images = services.images.clone();
    let job = services
        .runtime
        .spawn(async move { images.fetch(&url).await });
    async move {
        let bytes = job.await.ok()??;
        let format = if bytes.starts_with(b"\x89PNG") {
            ImageFormat::Png
        } else if bytes.starts_with(b"RIFF") {
            ImageFormat::Webp
        } else {
            ImageFormat::Jpeg
        };
        Some(Arc::new(Image::from_bytes(format, bytes)))
    }
}

/// Une vue par ouverture : une affiche tardive ne peut pas changer de fiche.
struct MediaSheet {
    media: MediaMatch,
    poster: Option<Arc<Image>>,
    _poster_task: Task<()>,
}

impl MediaSheet {
    fn new(media: MediaMatch, services: &Services, cx: &mut Context<Self>) -> Self {
        let poster = media.poster_url.clone().map(|u| fetch_poster(services, u));
        let task = poster.map_or(Task::ready(()), |poster| {
            cx.spawn(async move |this, cx| {
                let poster = poster.await;
                let _ = this.update(cx, |this, cx| {
                    this.poster = poster;
                    cx.notify();
                });
            })
        });
        Self {
            media,
            poster: None,
            _poster_task: task,
        }
    }
}

impl Render for MediaSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let media = &self.media;
        let muted = cx.theme().muted_foreground;
        let facts: Vec<String> = media
            .year
            .map(|y| y.to_string())
            .into_iter()
            .chain([
                kind_label(media.kind, cx).to_string(),
                media.provider.label().to_owned(),
            ])
            .collect();
        let mut others: Vec<&str> = Vec::new();
        for title in media.all_titles().skip(1) {
            if title != media.title && !others.contains(&title) {
                others.push(title);
            }
        }
        let others = (!others.is_empty()).then(|| others.join(" · "));
        h_flex()
            .gap_4()
            .items_start()
            .when_some(self.poster.clone(), |this, image| {
                this.child(
                    img(image)
                        .id("sheet-poster")
                        .aria_label(tr_with(
                            cx,
                            "detail-poster",
                            &[("title", text(&media.title))],
                        ))
                        .w(px(180.))
                        .h(px(270.))
                        .flex_shrink_0()
                        .rounded(cx.theme().radius)
                        .object_fit(ObjectFit::Contain),
                )
            })
            .child(
                v_flex()
                    .id("sheet-text")
                    .flex_1()
                    .min_w_0()
                    .max_h(px(320.))
                    .overflow_y_scroll()
                    .gap_3()
                    .text_sm()
                    .child(div().text_color(muted).child(facts.join(" · ")))
                    .when_some(others, |this, others| {
                        this.child(
                            v_flex()
                                .gap_1()
                                .child(div().font_semibold().child(tr(cx, "sheet-titles")))
                                .child(div().text_color(muted).child(others)),
                        )
                    })
                    .child(media.overview.clone().map_or_else(
                        || div().text_color(muted).child(tr(cx, "sheet-no-overview")),
                        |overview| div().child(overview),
                    )),
            )
    }
}

impl KlapApp {
    /// Montre tout ce que la source sait d'une proposition.
    pub(crate) fn open_sheet(
        &mut self,
        media: &MediaMatch,
        active: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if window.has_active_dialog(cx) {
            return;
        }
        let sheet = cx.new(|cx| MediaSheet::new(media.clone(), &self.services, cx));
        let (app, media) = (cx.weak_entity(), media.clone());
        window.open_dialog(cx, move |dialog, _, cx| {
            let (app, choice, url) = (app.clone(), media.clone(), media.page_url());
            let provider = text(media.provider.label());
            dialog
                .title(media.title.clone())
                .w(px(640.))
                .child(sheet.clone())
                .footer(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .child(
                            Button::new("sheet-open")
                                .ghost()
                                .label(tr_with(cx, "sheet-open", &[("provider", provider)]))
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                        .child(div().flex_1())
                        .child(
                            Button::new("sheet-close")
                                .label(tr(cx, "sheet-close"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .when(!active, |this| {
                            this.child(
                                Button::new("sheet-choose")
                                    .primary()
                                    .label(tr(cx, "detail-choose"))
                                    .on_click(move |_, window, cx| {
                                        window.close_dialog(cx);
                                        let _ = app.update(cx, |app, cx| {
                                            app.choose_media(choice.clone(), cx);
                                        });
                                    }),
                            )
                        }),
                )
        });
    }
}
