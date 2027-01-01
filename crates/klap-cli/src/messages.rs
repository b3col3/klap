//! Phrases affichées dans le terminal.

use klap_application::{PreviewIssue, ProviderError, ReviewReason};
use klap_domain::{Blocker, EpisodeIssue, MediaKind, RenderError};

pub fn kind(kind: MediaKind) -> &'static str {
    match kind {
        MediaKind::Movie => "film",
        MediaKind::Series => "série",
        MediaKind::Anime => "anime",
    }
}

pub fn provider(error: &ProviderError) -> String {
    match error {
        ProviderError::MissingKey(p) => {
            format!("il manque la clé {p} : ajoutez-la dans Klap, ou utilisez --source tvdb")
        }
        ProviderError::Unauthorized(p) => format!("la clé {p} est refusée"),
        ProviderError::RateLimited(p) => format!("{p} limite les requêtes, réessayez plus tard"),
        ProviderError::Network(p, detail) => format!("{p} est injoignable ({detail})"),
        ProviderError::Invalid(p, detail) => format!("réponse inattendue de {p} ({detail})"),
    }
}

pub fn review(reason: &ReviewReason) -> String {
    match reason {
        ReviewReason::NoTitle => "aucun titre dans le nom du fichier".into(),
        ReviewReason::NoCandidate => "aucune œuvre ne correspond".into(),
        ReviewReason::Uncertain => "œuvre incertaine".into(),
        ReviewReason::Episode(EpisodeIssue::NoNumber) => "numéro d'épisode introuvable".into(),
        ReviewReason::Episode(EpisodeIssue::NotFound { season, number }) => match season {
            Some(season) => format!("épisode {number} de la saison {season} absent de la source"),
            None => format!("épisode n° {number} absent de la source"),
        },
    }
}

pub fn blocker(blocker: &Blocker) -> String {
    match blocker {
        Blocker::Duplicate(path) => {
            format!("une autre vidéo recevrait le même nom : {}", path.display())
        }
        Blocker::AlreadyExists(path) => format!("un fichier existe déjà : {}", path.display()),
    }
}

pub fn preview(issue: &PreviewIssue) -> String {
    match issue {
        PreviewIssue::Template(error) => format!("format de nommage invalide ({error})"),
        PreviewIssue::Render(RenderError::MissingValue(name)) => {
            format!("il manque une valeur pour {name}")
        }
        PreviewIssue::Render(RenderError::EmptyName) => "le nom obtenu est vide".into(),
    }
}
