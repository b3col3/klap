use thiserror::Error;

use crate::{Episode, ParsedName};

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum EpisodeIssue {
    #[error("no episode number in the file name")]
    NoNumber,
    #[error("episode {number} (season {season:?}) was not found")]
    NotFound { season: Option<u32>, number: u32 },
}

/// Retrouve les épisodes désignés par un nom de fichier.
///
/// Sans saison, le numéro est absolu : il est comparé à la numérotation
/// absolue de la source si elle existe, sinon au cumul des saisons. Un numéro
/// introuvable est signalé, jamais remplacé par une supposition.
pub fn resolve_episodes(
    parsed: &ParsedName,
    known: &[Episode],
) -> Result<Vec<Episode>, EpisodeIssue> {
    if parsed.episodes.is_empty() {
        return Err(EpisodeIssue::NoNumber);
    }

    let mut regular: Vec<Episode> = known.iter().filter(|e| e.season > 0).cloned().collect();
    regular.sort_by_key(|e| (e.season, e.number));
    regular.dedup_by_key(|e| (e.season, e.number));
    // Une numérotation absolue partielle fausserait la recherche.
    if regular.iter().any(|e| e.absolute.is_none()) {
        for (index, episode) in regular.iter_mut().enumerate() {
            episode.absolute = u32::try_from(index + 1).ok();
        }
    }

    let absolute = |n: u32| regular.iter().find(|e| e.absolute == Some(n));
    parsed
        .episodes
        .iter()
        .map(|&number| {
            let found = match parsed.season {
                None => absolute(number),
                Some(0) => known.iter().find(|e| e.season == 0 && e.number == number),
                Some(season) => regular
                    .iter()
                    .find(|e| e.season == season && e.number == number)
                    // « S01E30 » d'un anime dont la saison 1 compte 25 épisodes.
                    .or_else(|| (season == 1).then(|| absolute(number)).flatten()),
            };
            found.cloned().ok_or(EpisodeIssue::NotFound {
                season: parsed.season,
                number,
            })
        })
        .collect()
}

/// Le même épisode dans la liste d'une autre source, quand aucun identifiant
/// ne les relie : d'après sa date, seulement si elle est sans ambiguïté, ou
/// d'après son numéro si les deux sources découpent pareillement la série
/// jusque-là.
pub fn counterpart<'a>(
    episode: &Episode,
    siblings: &[Episode],
    others: &'a [Episode],
) -> Option<&'a Episode> {
    let special = episode.season == 0;
    if let Some(date) = &episode.aired {
        let same_day = |e: &&Episode| (e.season == 0) == special && e.aired.as_ref() == Some(date);
        let mut found = others.iter().filter(same_day);
        if let (Some(only), None) = (found.next(), found.next())
            && siblings.iter().filter(same_day).count() == 1
        {
            return Some(only);
        }
    }
    let size = |list: &[Episode], season| list.iter().filter(|e| e.season == season).count();
    let alike = (1..=episode.season).all(|s| size(siblings, s) == size(others, s));
    others
        .iter()
        .filter(|_| alike && !special)
        .find(|e| (e.season, e.number) == (episode.season, episode.number))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MediaKind, ReleaseInfo};

    fn known(with_absolute: bool) -> Vec<Episode> {
        let mut absolute = 0;
        let mut all = vec![episode(0, 1, None)];
        for (season, count) in [(1, 25), (2, 12)] {
            for number in 1..=count {
                absolute += 1;
                all.push(episode(season, number, with_absolute.then_some(absolute)));
            }
        }
        all
    }

    fn episode(season: u32, number: u32, absolute: Option<u32>) -> Episode {
        Episode {
            season,
            number,
            absolute,
            title: None,
            id: None,
            aired: None,
        }
    }

    fn find(
        season: Option<u32>,
        episodes: &[u32],
        known: &[Episode],
    ) -> Result<Vec<(u32, u32)>, EpisodeIssue> {
        let parsed = ParsedName {
            kind: MediaKind::Anime,
            title: "x".into(),
            year: None,
            season,
            episodes: episodes.to_vec(),
            release: ReleaseInfo::default(),
        };
        resolve_episodes(&parsed, known).map(|e| e.iter().map(|e| (e.season, e.number)).collect())
    }

    #[test]
    fn resolves_season_and_absolute_numbers() {
        for with_absolute in [true, false] {
            let known = known(with_absolute);
            assert_eq!(find(Some(2), &[3], &known), Ok(vec![(2, 3)]));
            assert_eq!(find(None, &[27], &known), Ok(vec![(2, 2)]));
            assert_eq!(find(Some(1), &[26], &known), Ok(vec![(2, 1)]));
            assert_eq!(find(Some(0), &[1], &known), Ok(vec![(0, 1)]));
            assert_eq!(find(Some(1), &[1, 2], &known), Ok(vec![(1, 1), (1, 2)]));
        }
    }

    #[test]
    fn never_guesses() {
        let known = known(false);
        assert!(find(None, &[99], &known).is_err());
        assert!(find(Some(2), &[20], &known).is_err());
        assert_eq!(find(None, &[], &known), Err(EpisodeIssue::NoNumber));
    }

    #[test]
    fn matches_episodes_of_another_source_only_when_certain() {
        let dated = |season, number, date: &str| Episode {
            aired: Some(date.into()),
            ..episode(season, number, None)
        };
        // Bleach : la saison 17 de l'une est la saison 2 de l'autre.
        let tvdb = [
            dated(2, 1, "2005-03-01"),
            dated(17, 1, "2022-10-11"),
            dated(17, 2, "2022-10-18"),
            dated(17, 3, "2023-07-08"),
            dated(17, 4, "2023-07-08"),
        ];
        let tmdb = [
            dated(1, 1, "2005-03-01"),
            dated(2, 1, "2022-10-11"),
            dated(2, 2, "2022-10-18"),
            dated(2, 3, "2023-07-08"),
        ];
        let find = |episode: &Episode, from, to| {
            counterpart(episode, from, to).map(|e: &Episode| (e.season, e.number))
        };
        assert_eq!(find(&tvdb[2], &tvdb, &tmdb), Some((2, 2)));
        assert_eq!(find(&tmdb[2], &tmdb, &tvdb), Some((17, 2)));
        assert_eq!(find(&tvdb[0], &tvdb, &tmdb), Some((1, 1)));
        assert_eq!(find(&tvdb[3], &tvdb, &tmdb), None, "two episodes that day");
        let undated = episode(2, 1, None);
        assert_eq!(find(&undated, &tvdb, &tmdb), None, "the seasons differ");

        // Diffusion d'un seul coup, mais même découpage partout.
        let netflix = [dated(1, 1, "2017-12-01"), dated(1, 2, "2017-12-01")];
        assert_eq!(find(&netflix[1], &netflix, &netflix), Some((1, 2)));
    }
}
