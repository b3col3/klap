use std::collections::BTreeMap;

use crate::{Identification, MediaKind};

/// Niveaux définis par Matroska : série, saison, puis film ou épisode.
const SERIES: u64 = 70;
const SEASON: u64 = 60;
pub const WORK: u64 = 50;

const SUMMARY: &str = "SUMMARY";
const DATE: &str = "DATE_RELEASED";
const IDENTIFIERS: [&str; 3] = ["TMDB", "TVDB", "IMDB"];
/// Étiquettes que Klap sait remplir. Les autres ne sont jamais touchées.
const MANAGED: [&str; 7] = [
    "TITLE",
    "PART_NUMBER",
    DATE,
    SUMMARY,
    "TMDB",
    "TVDB",
    "IMDB",
];

/// Métadonnées inscrites dans une vidéo.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct VideoTags {
    /// Titre affiché par les lecteurs.
    pub title: Option<String>,
    /// Valeur de chaque étiquette, par niveau et par nom.
    pub values: BTreeMap<(u64, String), String>,
}

impl VideoTags {
    /// Ce qu'il faut inscrire dans un fichier identifié.
    pub fn new(identification: &Identification) -> Self {
        let Identification {
            media,
            kind,
            episodes,
        } = identification;
        let mut tags = Self::default();
        let top = if kind.is_episodic() { SERIES } else { WORK };
        tags.set(top, "TITLE", Some(media.title.clone()));
        if !kind.is_episodic() {
            tags.set(top, DATE, media.year.map(|y| y.to_string()));
        }
        tags.set(top, SUMMARY, media.overview.clone());
        let links = media.known_links();
        let section = if *kind == MediaKind::Movie {
            "movie"
        } else {
            "tv"
        };
        tags.set(top, "TMDB", links.tmdb.map(|id| format!("{section}/{id}")));
        tags.set(top, "TVDB", links.tvdb);
        tags.set(top, "IMDB", links.imdb);

        tags.title = clean(&media.title);
        if let (true, Some(first)) = (kind.is_episodic(), episodes.first()) {
            let mut titles: Vec<&str> = Vec::new();
            for title in episodes.iter().filter_map(|e| e.title.as_deref()) {
                if !titles.contains(&title) {
                    titles.push(title);
                }
            }
            let title = clean(&titles.join(" & "));
            tags.set(SEASON, "PART_NUMBER", Some(first.season.to_string()));
            tags.set(WORK, "PART_NUMBER", Some(first.number.to_string()));
            tags.set(WORK, "TITLE", title.clone());
            let year = first.aired.as_deref().and_then(|date| date.get(..4));
            tags.set(WORK, DATE, year.map(Into::into));
            tags.title = title.or_else(|| {
                let (season, number) = (first.season, first.number);
                clean(&format!("{} - S{season:02}E{number:02}", media.title))
            });
        }
        tags
    }

    /// Ce qu'il reste à inscrire dans un fichier ; `None` s'il est à jour.
    pub fn missing(identification: &Identification, current: &Self) -> Option<Self> {
        Some(Self::new(identification)).filter(|tags| !tags.is_written_in(current))
    }

    fn set(&mut self, level: u64, name: &str, value: Option<String>) {
        if let Some(value) = value.and_then(|v| clean(&v)) {
            self.values.insert((level, name.to_owned()), value);
        }
    }

    pub fn is_managed(name: &str) -> bool {
        MANAGED.contains(&name)
    }

    /// L'année de la série, inscrite par une version précédente, passerait pour
    /// celle de l'épisode.
    pub fn is_outdated(&self, level: u64, name: &str) -> bool {
        let episodic = self.values.keys().any(|(level, _)| *level == SERIES);
        episodic && level == SERIES && name == DATE
    }

    /// Vrai si le fichier contient déjà ces informations. Un résumé reformulé
    /// en ligne ne justifie pas de réécrire toute une vidéo.
    pub fn is_written_in(&self, current: &Self) -> bool {
        let mut written = current.values.keys();
        self.title == current.title
            && !written.any(|(level, name)| self.is_outdated(*level, name))
            && self.values.iter().all(|(key, value)| {
                let found = current.values.get(key);
                found.is_some_and(|f| f == value || key.1 == SUMMARY)
            })
    }

    /// Vrai si `current` décrit une autre œuvre : rien n'est alors à garder.
    pub fn contradicts(&self, current: &Self) -> bool {
        self.values.iter().any(|(key, value)| {
            IDENTIFIERS.contains(&key.1.as_str())
                && current.values.get(key).is_some_and(|found| found != value)
        })
    }
}

/// Ni espace aux bords, ni caractère nul, qui termine un texte Matroska.
fn clean(text: &str) -> Option<String> {
    let text = text.replace('\0', "").replace("\r\n", "\n");
    Some(text.trim().to_owned()).filter(|t| !t.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Episode, Links, MediaMatch, ProviderId};

    fn identified(kind: MediaKind, episodes: Vec<Episode>) -> Identification {
        Identification {
            media: MediaMatch {
                provider: ProviderId::Tvdb,
                id: "334824".into(),
                kind,
                title: "Dark".into(),
                original_title: None,
                aliases: vec![],
                year: Some(2017),
                overview: Some(" Résumé. ".into()),
                poster_url: None,
                links: Links {
                    tmdb: Some("70523".into()),
                    ..Links::default()
                },
            },
            kind,
            episodes,
        }
    }

    fn lines(tags: &VideoTags) -> Vec<String> {
        let line =
            |((level, name), value): (&(u64, String), &String)| format!("{level} {name}={value}");
        tags.values.iter().map(line).collect()
    }

    #[test]
    fn describes_an_episode_and_its_series() {
        let episode = |number, title: Option<&str>| Episode {
            season: 1,
            number,
            absolute: None,
            title: title.map(Into::into),
            id: None,
            aired: (number == 1).then(|| "2018-01-05".into()),
        };
        let two = vec![episode(1, Some("Secrets")), episode(2, Some("Mensonges"))];
        let tags = VideoTags::new(&identified(MediaKind::Series, two));
        assert_eq!(tags.title.as_deref(), Some("Secrets & Mensonges"));
        assert_eq!(
            lines(&tags),
            [
                "50 DATE_RELEASED=2018",
                "50 PART_NUMBER=1",
                "50 TITLE=Secrets & Mensonges",
                "60 PART_NUMBER=1",
                "70 SUMMARY=Résumé.",
                "70 TITLE=Dark",
                "70 TMDB=tv/70523",
                "70 TVDB=334824",
            ]
        );
        let untitled = VideoTags::new(&identified(MediaKind::Anime, vec![episode(5, None)]));
        assert_eq!(untitled.title.as_deref(), Some("Dark - S01E05"));
        assert!(
            !lines(&untitled).iter().any(|l| l.contains("DATE")),
            "no year rather than a wrong one"
        );
        let mut old = tags.clone();
        old.set(SERIES, DATE, Some("2017".into()));
        assert!(tags.is_written_in(&tags) && !tags.is_written_in(&old));
    }

    #[test]
    fn rewrites_only_what_matters() {
        let wanted = VideoTags::new(&identified(MediaKind::Movie, vec![]));
        assert!(wanted.values.contains_key(&(WORK, "TMDB".into())));
        let mut current = wanted.clone();
        current.set(WORK, SUMMARY, Some("Autre résumé".into()));
        current.set(WORK, "IMDB", Some("tt1".into()));
        assert!(wanted.is_written_in(&current) && !wanted.contradicts(&current));
        current.set(WORK, "TVDB", Some("1".into()));
        assert!(!wanted.is_written_in(&current) && wanted.contradicts(&current));
        assert!(!wanted.is_written_in(&VideoTags::default()));
    }
}
