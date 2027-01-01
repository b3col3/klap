use std::path::Path;

use hunch::Property;
use klap_application::NameParser;
use klap_domain::{MediaKind, ParsedName, ReleaseInfo};

/// Analyse des noms de fichiers par la bibliothèque `hunch`.
#[derive(Debug, Default)]
pub struct HunchParser;

impl NameParser for HunchParser {
    fn parse(&self, path: &Path) -> ParsedName {
        let path = without_shelf(path);
        let result = hunch::hunch(&join_marks(&path.to_string_lossy()));
        let text = |value: Option<&str>| value.map(str::to_owned);
        let number = |n: i32| u32::try_from(n).ok();

        let season = result.season().and_then(number);
        let episodes: Vec<u32> = result
            .all(Property::Episode)
            .iter()
            .filter_map(|e| e.parse().ok())
            .collect();

        ParsedName {
            kind: guess_kind(path, season, &episodes),
            title: result.title().unwrap_or_default().trim().to_owned(),
            year: result.year(),
            season,
            episodes: fill_range(episodes),
            release: ReleaseInfo {
                resolution: text(result.screen_size()),
                source: text(result.source()),
                codec: text(result.video_codec()),
                group: text(result.release_group()),
            },
        }
    }
}

/// « Films » ou « Séries » range des œuvres : ce n'est jamais un titre.
fn without_shelf(path: &Path) -> &Path {
    const SHELVES: [&str; 9] = [
        "film", "films", "movies", "série", "séries", "series", "tv shows", "anime", "animes",
    ];
    let mut parts = path.components();
    let first = parts.next().map(|c| c.as_os_str().to_string_lossy());
    let shelf = first.is_some_and(|c| SHELVES.contains(&c.to_lowercase().as_str()));
    if shelf && parts.clone().next().is_some() {
        parts.as_path()
    } else {
        path
    }
}

/// Écrit `S01E01-E02` au lieu de `S01-E01-E02`, dont `hunch` ne lit que le
/// premier épisode.
fn join_marks(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    let mut rest = name.chars().peekable();
    while let Some(c) = rest.next() {
        let digits = out.trim_end_matches(|c: char| c.is_ascii_digit());
        let season = digits.len() < out.len()
            && digits
                .strip_suffix(['s', 'S'])
                .is_some_and(|before| !before.ends_with(char::is_alphanumeric));
        if c == '-' && season && matches!(rest.peek(), Some('e' | 'E')) {
            let mut next = rest.clone();
            next.next();
            if next.next().is_some_and(|c| c.is_ascii_digit()) {
                continue;
            }
        }
        out.push(c);
    }
    out
}

/// Première estimation, corrigée ensuite par la source de métadonnées : une
/// numérotation sans saison ou un `[Groupe]` en tête signalent un anime.
fn guess_kind(path: &Path, season: Option<u32>, episodes: &[u32]) -> MediaKind {
    if episodes.is_empty() {
        return if season.is_some() {
            MediaKind::Series
        } else {
            MediaKind::Movie
        };
    }
    let tagged = path
        .file_name()
        .is_some_and(|n| n.to_string_lossy().starts_with('['));
    if tagged || season.is_none() {
        MediaKind::Anime
    } else {
        MediaKind::Series
    }
}

/// `E01-E03` désigne aussi l'épisode 2.
fn fill_range(mut episodes: Vec<u32>) -> Vec<u32> {
    episodes.sort_unstable();
    episodes.dedup();
    match episodes.as_slice() {
        [first, last] if (2..=10).contains(&(last - first)) => (*first..=*last).collect(),
        _ => episodes,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_real_names() {
        use MediaKind::{Anime, Movie, Series};
        type Expected = (
            &'static str,
            MediaKind,
            &'static str,
            Option<i32>,
            Option<u32>,
            &'static [u32],
        );
        let cases: [Expected; 20] = [
            (
                "The.Matrix.1999.1080p.BluRay.x264-GROUP.mkv",
                Movie,
                "The Matrix",
                Some(1999),
                None,
                &[],
            ),
            ("1917.2019.1080p.mkv", Movie, "1917", Some(2019), None, &[]),
            (
                "Blade.Runner.2049.2017.mkv",
                Movie,
                "Blade Runner 2049",
                Some(2017),
                None,
                &[],
            ),
            (
                "Your Name. (2016).mkv",
                Movie,
                "Your Name",
                Some(2016),
                None,
                &[],
            ),
            (
                "The.Walking.Dead.S05E03.720p.x264-X.mkv",
                Series,
                "The Walking Dead",
                None,
                Some(5),
                &[3],
            ),
            (
                "Dark/Season 02/03 - Ghosts.mkv",
                Series,
                "Dark",
                None,
                Some(2),
                &[3],
            ),
            ("Dark/S01E01E02.mkv", Series, "Dark", None, Some(1), &[1, 2]),
            ("24.S01E01.mkv", Series, "24", None, Some(1), &[1]),
            (
                "Doctor.Who.2005.S00E05.mkv",
                Series,
                "Doctor Who",
                Some(2005),
                Some(0),
                &[5],
            ),
            ("S01E01.mkv", Series, "", None, Some(1), &[1]),
            (
                "[SubsPlease] Sousou no Frieren - 12 (1080p) [ABCD1234].mkv",
                Anime,
                "Sousou no Frieren",
                None,
                None,
                &[12],
            ),
            (
                "[Group] One Piece - 1071 [720p].mkv",
                Anime,
                "One Piece",
                None,
                None,
                &[1071],
            ),
            (
                "[SubsPlease] Jujutsu Kaisen S2 - 14 (1080p).mkv",
                Anime,
                "Jujutsu Kaisen",
                None,
                Some(2),
                &[14],
            ),
            (
                "Naruto Shippuden - 034 VOSTFR.mp4",
                Anime,
                "Naruto Shippuden",
                None,
                None,
                &[34],
            ),
            // Noms donnés par Klap lui-même.
            ("Films/Matrix.mkv", Movie, "Matrix", None, None, &[]),
            (
                "Séries/Dark/Saison 01/Dark - S01-E01 - Secrets.mkv",
                Series,
                "Dark",
                None,
                Some(1),
                &[1],
            ),
            (
                "Animes/Frieren/Saison 01/Frieren - S01-E12.mkv",
                Series,
                "Frieren",
                None,
                Some(1),
                &[12],
            ),
            (
                "Dark - S01-E01-E02 - A & B.mkv",
                Series,
                "Dark",
                None,
                Some(1),
                &[1, 2],
            ),
            (
                "Dark - S01-E01-E04.mkv",
                Series,
                "Dark",
                None,
                Some(1),
                &[1, 2, 3, 4],
            ),
            ("Séries/S01E01.mkv", Series, "", None, Some(1), &[1]),
        ];
        for (name, kind, title, year, season, episodes) in cases {
            let p = HunchParser.parse(Path::new(name));
            assert_eq!(
                (
                    p.kind,
                    p.title.as_str(),
                    p.year,
                    p.season,
                    p.episodes.as_slice()
                ),
                (kind, title, year, season, episodes),
                "{name}"
            );
        }
    }

    #[test]
    fn fills_episode_ranges() {
        assert_eq!(fill_range(vec![3, 1]), [1, 2, 3]);
        assert_eq!(fill_range(vec![1, 2]), [1, 2]);
        assert_eq!(fill_range(vec![]), Vec::<u32>::new());
    }
}
