mod anilist;
mod http;
mod tmdb;
mod tvdb;

pub use anilist::AniList;
pub use http::{HttpError, http_client};
pub use tmdb::Tmdb;
pub use tvdb::Tvdb;

fn non_empty(text: Option<String>) -> Option<String> {
    text.map(|t| t.trim().to_owned()).filter(|t| !t.is_empty())
}

/// Une œuvre d'animation est un anime si elle vient du Japon, de Chine, de
/// Corée ou de Taïwan, comme chez `AniList`. Codes ISO de deux ou trois lettres.
fn is_anime_origin<'a>(codes: impl IntoIterator<Item = &'a str>) -> bool {
    codes.into_iter().any(|code| {
        matches!(
            code,
            "ja" | "zh" | "ko" | "JP" | "CN" | "KR" | "TW" | "jpn" | "zho" | "kor" | "chn" | "twn"
        )
    })
}

/// Année d'une date `AAAA-MM-JJ`.
fn year(date: Option<&str>) -> Option<i32> {
    date?.get(..4)?.parse().ok()
}

/// « Épisode 5 » n'est pas un titre, seulement un texte de remplissage.
fn real_title(title: Option<String>) -> Option<String> {
    non_empty(title).filter(|t| {
        let mut words = t.split_whitespace();
        let first = words.next().unwrap_or_default().to_lowercase();
        let generic = matches!(
            first.as_str(),
            "épisode" | "episode" | "folge" | "episodio" | "tba" | "tbd"
        );
        !(generic && words.all(|w| w.chars().all(|c| c.is_ascii_digit() || c == '#')))
            && !is_japanese_placeholder(t)
    })
}

/// `第5話`
fn is_japanese_placeholder(title: &str) -> bool {
    title
        .strip_prefix('第')
        .and_then(|t| t.strip_suffix('話'))
        .is_some_and(|n| n.trim().chars().all(char::is_numeric))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placeholders_are_not_titles() {
        for text in ["", " ", "Épisode 5", "Episode 12", "TBA", "第5話"] {
            assert_eq!(real_title(Some(text.into())), None, "{text}");
        }
        for text in ["Secrets", "Episode of Bardock", "第一話 始まり"] {
            assert!(real_title(Some(text.into())).is_some(), "{text}");
        }
        assert_eq!(year(Some("1999-03-31")), Some(1999));
        assert_eq!(year(Some("")), None);
    }
}
