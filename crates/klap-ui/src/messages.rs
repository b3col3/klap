//! Traduction des états et des erreurs en phrases lisibles.

use gpui_kit::{App, SharedString};
use klap_application::{PreviewIssue, ProviderError, ReviewReason};
use klap_domain::{Blocker, EpisodeIssue, MediaKind, PlanStatus, RenderError, TemplateError};

use crate::{
    i18n::{text, tr, tr_with},
    library::{Row, RowState, Status},
};

pub fn status_label(status: Status, cx: &App) -> SharedString {
    tr(
        cx,
        match status {
            Status::Waiting => "status-waiting",
            Status::Searching => "status-searching",
            Status::Ready => "status-ready",
            Status::Unchanged => "status-unchanged",
            Status::Conflict => "status-conflict",
            Status::Incomplete => "status-incomplete",
            Status::Review => "status-review",
            Status::Failed => "status-failed",
        },
    )
}

pub fn kind_label(kind: MediaKind, cx: &App) -> SharedString {
    tr(
        cx,
        match kind {
            MediaKind::Movie => "kind-movie",
            MediaKind::Series => "kind-series",
            MediaKind::Anime => "kind-anime",
        },
    )
}

/// Ce qui empêche une ligne d'être renommée, s'il y a lieu.
pub fn explanation(row: &Row, cx: &App) -> Option<SharedString> {
    match &row.state {
        RowState::Review(ReviewReason::Uncertain) if row.candidates.len() == 1 => {
            Some(tr(cx, "review-single"))
        }
        RowState::Review(reason) => Some(review(reason, cx)),
        RowState::Failed(error) => Some(provider_error(error, cx)),
        RowState::Matched(_) => match row.target.as_ref()? {
            Err(issue) => Some(preview_issue(issue, cx)),
            Ok(item) => match &item.status {
                PlanStatus::Blocked(Blocker::Duplicate(_)) => Some(tr(cx, "conflict-duplicate")),
                PlanStatus::Blocked(Blocker::AlreadyExists(path)) => Some(tr_with(
                    cx,
                    "conflict-exists",
                    &[("path", text(path.display()))],
                )),
                PlanStatus::Ready | PlanStatus::Unchanged => {
                    row.new_tags().map(|_| tr(cx, "detail-tags"))
                }
            },
        },
        RowState::Waiting | RowState::Searching => None,
    }
}

fn review(reason: &ReviewReason, cx: &App) -> SharedString {
    match reason {
        ReviewReason::NoTitle => tr(cx, "review-no-title"),
        ReviewReason::NoCandidate => tr(cx, "review-no-candidate"),
        ReviewReason::Uncertain => tr(cx, "review-uncertain"),
        ReviewReason::Episode(EpisodeIssue::NoNumber) => tr(cx, "review-no-number"),
        ReviewReason::Episode(EpisodeIssue::NotFound { season, number }) => match season {
            Some(season) => tr_with(
                cx,
                "review-episode",
                &[("season", text(season)), ("number", text(number))],
            ),
            None => tr_with(cx, "review-episode-absolute", &[("number", text(number))]),
        },
    }
}

pub fn provider_error(error: &ProviderError, cx: &App) -> SharedString {
    let (key, provider, detail) = match error {
        ProviderError::MissingKey(p) => ("error-missing-key", p, ""),
        ProviderError::Unauthorized(p) => ("error-unauthorized", p, ""),
        ProviderError::RateLimited(p) => ("error-rate", p, ""),
        ProviderError::Network(p, detail) => ("error-network", p, detail.as_str()),
        ProviderError::Invalid(p, detail) => ("error-invalid", p, detail.as_str()),
    };
    tr_with(
        cx,
        key,
        &[("provider", text(provider)), ("detail", text(detail))],
    )
}

pub fn preview_issue(issue: &PreviewIssue, cx: &App) -> SharedString {
    match issue {
        PreviewIssue::Template(error) => template_error(error, cx),
        PreviewIssue::Render(RenderError::MissingValue(v)) => {
            tr_with(cx, "render-missing", &[("name", text(v))])
        }
        PreviewIssue::Render(RenderError::EmptyName) => tr(cx, "render-empty"),
    }
}

fn template_error(error: &TemplateError, cx: &App) -> SharedString {
    match error {
        TemplateError::Empty => tr(cx, "template-empty"),
        TemplateError::UnknownVariable(name) => tr_with(
            cx,
            "template-unknown",
            &[("name", text(format!("{{{name}}}")))],
        ),
        TemplateError::UnavailableVariable(v) => {
            tr_with(cx, "template-unavailable", &[("name", text(v))])
        }
        TemplateError::InvalidWidth(name) => tr_with(
            cx,
            "template-width",
            &[("name", text(format!("{{{name}}}")))],
        ),
        TemplateError::Unclosed(c) => tr_with(cx, "template-unclosed", &[("char", text(c))]),
        TemplateError::Unexpected(c) => tr_with(cx, "template-unexpected", &[("char", text(c))]),
        TemplateError::EmptyComponent => tr(cx, "template-component"),
        TemplateError::ConstantFileName => tr(cx, "template-constant"),
    }
}
