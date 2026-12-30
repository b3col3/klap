use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde::{Deserialize, Serialize};

/// Langue d'une piste, ramenée à son code court : `fre`, `fra` et `fr-CA`
/// désignent toutes `fr`.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
pub struct Language(String);

const UNKNOWN: &str = "und";

/// Code court, autres codes, nom dans la langue elle-même.
const LANGUAGES: [(&str, &[&str], &str); 36] = [
    ("fr", &["fre", "fra"], "Français"),
    ("en", &["eng"], "English"),
    ("ja", &["jpn"], "日本語"),
    ("de", &["ger", "deu"], "Deutsch"),
    ("es", &["spa"], "Español"),
    ("it", &["ita"], "Italiano"),
    ("pt", &["por"], "Português"),
    ("nl", &["dut", "nld"], "Nederlands"),
    ("ru", &["rus"], "Русский"),
    ("uk", &["ukr"], "Українська"),
    ("pl", &["pol"], "Polski"),
    ("cs", &["cze", "ces"], "Čeština"),
    ("sk", &["slo", "slk"], "Slovenčina"),
    ("hu", &["hun"], "Magyar"),
    ("ro", &["rum", "ron"], "Română"),
    ("bg", &["bul"], "Български"),
    ("el", &["gre", "ell"], "Ελληνικά"),
    ("hr", &["hrv"], "Hrvatski"),
    ("sr", &["srp"], "Српски"),
    ("sv", &["swe"], "Svenska"),
    ("no", &["nor", "nob", "nb"], "Norsk"),
    ("da", &["dan"], "Dansk"),
    ("fi", &["fin"], "Suomi"),
    ("tr", &["tur"], "Türkçe"),
    ("ar", &["ara"], "العربية"),
    ("he", &["heb"], "עברית"),
    ("hi", &["hin"], "हिन्दी"),
    ("ko", &["kor"], "한국어"),
    ("zh", &["chi", "zho", "cmn", "yue"], "中文"),
    ("th", &["tha"], "ไทย"),
    ("vi", &["vie"], "Tiếng Việt"),
    ("id", &["ind"], "Bahasa Indonesia"),
    ("ms", &["may", "msa"], "Bahasa Melayu"),
    ("ca", &["cat"], "Català"),
    ("eu", &["baq", "eus"], "Euskara"),
    ("fa", &["per", "fas"], "فارسی"),
];

impl Language {
    pub fn new(code: &str) -> Self {
        let code = code.trim().to_lowercase();
        let main = code.split(['-', '_']).next().unwrap_or_default();
        let known = LANGUAGES
            .iter()
            .find(|(short, others, _)| *short == main || others.contains(&main));
        Self(match known {
            Some((short, ..)) => (*short).to_owned(),
            None if main.is_empty() || matches!(main, "mul" | "mis" | "zxx") => UNKNOWN.to_owned(),
            None => main.to_owned(),
        })
    }

    pub fn code(&self) -> &str {
        &self.0
    }

    pub fn is_unknown(&self) -> bool {
        self.0 == UNKNOWN
    }

    /// Nom dans la langue elle-même, ou le code s'il n'est pas répertorié.
    pub fn native_name(&self) -> &str {
        LANGUAGES
            .iter()
            .find(|(short, ..)| *short == self.0)
            .map_or(&self.0, |(.., name)| name)
    }
}

impl From<String> for Language {
    fn from(code: String) -> Self {
        Self::new(&code)
    }
}

impl From<Language> for String {
    fn from(language: Language) -> Self {
        language.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum TrackKind {
    Audio,
    Subtitle,
}

impl TrackKind {
    pub const ALL: [Self; 2] = [Self::Audio, Self::Subtitle];
}

/// Piste audio ou de sous-titres d'une vidéo. Les autres (image, polices)
/// ne sont jamais proposées, donc jamais retirées.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Track {
    /// Numéro de la piste dans le fichier.
    pub number: u64,
    pub kind: TrackKind,
    pub codec: String,
    pub language: Language,
    pub title: Option<String>,
    /// Piste que le lecteur lance de lui-même.
    pub default: bool,
    pub forced: bool,
    pub hearing_impaired: bool,
    pub visual_impaired: bool,
    pub commentary: bool,
    pub channels: Option<u64>,
}

impl Track {
    fn title_has(&self, needles: &[&str]) -> bool {
        let title = self.title.as_deref().unwrap_or_default().to_lowercase();
        title
            .split(|c: char| !c.is_alphanumeric())
            .any(|word| needles.contains(&word))
    }

    /// Sous-titres limités aux passages en langue étrangère. Le titre passe
    /// avant la marque, souvent posée à tort sur des sous-titres complets.
    pub fn is_forced(&self) -> bool {
        const PARTIAL: [&str; 7] = [
            "forced", "forcé", "forcés", "force", "forces", "signs", "songs",
        ];
        if self.title_has(&PARTIAL) {
            true
        } else if self.title_has(&["full", "complet", "complets"]) {
            false
        } else {
            self.forced
        }
    }

    pub fn is_for_hearing_impaired(&self) -> bool {
        self.hearing_impaired || self.title_has(&["sdh", "cc", "malentendant", "malentendants"])
    }

    /// Audiodescription ou commentaire : jamais lancé de préférence.
    pub fn is_special(&self) -> bool {
        self.visual_impaired
            || self.commentary
            || self.title_has(&[
                "ad",
                "audiodescription",
                "commentary",
                "commentaire",
                "commentaires",
            ])
    }
}

/// Ce qui permet de retrouver « la même piste » d'un épisode à l'autre.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct TrackKey {
    pub kind: TrackKind,
    pub language: Language,
    title: String,
    forced: bool,
    /// Rang parmi les pistes par ailleurs identiques d'un même fichier.
    rank: usize,
}

pub fn track_keys(tracks: &[Track]) -> Vec<TrackKey> {
    let mut keys: Vec<TrackKey> = Vec::with_capacity(tracks.len());
    for track in tracks {
        let mut key = TrackKey {
            kind: track.kind,
            language: track.language.clone(),
            title: track.title.as_deref().unwrap_or_default().to_lowercase(),
            forced: track.forced,
            rank: 0,
        };
        while keys.contains(&key) {
            key.rank += 1;
        }
        keys.push(key);
    }
    keys
}

/// Préférences d'un type d'œuvre. Vides, elles ne changent rien aux vidéos.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct TrackRules {
    /// Langues à garder ; aucune : toutes.
    pub audio: BTreeSet<Language>,
    pub subtitles: BTreeSet<Language>,
    /// Langue lancée par le lecteur ; absente : comme dans la vidéo.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_audio: Option<Language>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_subtitles: Option<Language>,
}

impl TrackRules {
    pub fn kept(&self, kind: TrackKind) -> &BTreeSet<Language> {
        match kind {
            TrackKind::Audio => &self.audio,
            TrackKind::Subtitle => &self.subtitles,
        }
    }

    pub fn kept_mut(&mut self, kind: TrackKind) -> &mut BTreeSet<Language> {
        match kind {
            TrackKind::Audio => &mut self.audio,
            TrackKind::Subtitle => &mut self.subtitles,
        }
    }

    pub fn launched(&self, kind: TrackKind) -> Option<&Language> {
        match kind {
            TrackKind::Audio => self.default_audio.as_ref(),
            TrackKind::Subtitle => self.default_subtitles.as_ref(),
        }
    }

    pub fn set_launched(&mut self, kind: TrackKind, language: Option<Language>) {
        match kind {
            TrackKind::Audio => self.default_audio = language,
            TrackKind::Subtitle => self.default_subtitles = language,
        }
    }
}

/// Choix faits à la main sur une vidéo ; ils l'emportent sur les réglages.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackChoice {
    pub keep: HashMap<TrackKey, bool>,
    /// Piste à lancer ; `Some(None)` : aucune.
    pub launch: HashMap<TrackKind, Option<TrackKey>>,
}

impl TrackChoice {
    pub fn is_empty(&self) -> bool {
        self.keep.is_empty() && self.launch.is_empty()
    }
}

/// Sort d'une piste une fois la vidéo traitée.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TrackState {
    pub keep: bool,
    pub launch: bool,
}

/// Modifications à faire dans un fichier.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TrackEdit {
    pub remove: BTreeSet<u64>,
    /// Pistes dont la marque « par défaut » change.
    pub launch: BTreeMap<u64, bool>,
}

impl TrackEdit {
    pub fn new(tracks: &[Track], states: &[TrackState]) -> Self {
        let mut edit = Self::default();
        for (track, state) in tracks.iter().zip(states) {
            if !state.keep {
                edit.remove.insert(track.number);
            } else if state.launch != track.default {
                edit.launch.insert(track.number, state.launch);
            }
        }
        edit
    }

    pub fn is_empty(&self) -> bool {
        self.remove.is_empty() && self.launch.is_empty()
    }
}

/// Décide des pistes à garder et à lancer.
///
/// Un type représenté par une seule piste n'est jamais touché, et il reste
/// toujours au moins une piste audio.
pub fn select_tracks(
    tracks: &[Track],
    rules: &TrackRules,
    choice: &TrackChoice,
) -> Vec<TrackState> {
    let keys = track_keys(tracks);
    let mut states: Vec<TrackState> = tracks
        .iter()
        .map(|t| TrackState {
            keep: true,
            launch: t.default,
        })
        .collect();
    for kind in TrackKind::ALL {
        let all: Vec<usize> = (0..tracks.len())
            .filter(|&i| tracks[i].kind == kind)
            .collect();
        if all.len() < 2 {
            continue;
        }
        keep_languages(tracks, &all, rules.kept(kind), &mut states);
        for &i in &all {
            if let Some(&keep) = choice.keep.get(&keys[i]) {
                states[i].keep = keep;
            }
        }
        if kind == TrackKind::Audio && !all.iter().any(|&i| states[i].keep) {
            for &i in &all {
                states[i].keep = true;
            }
        }
        let kept: Vec<usize> = all.iter().copied().filter(|&i| states[i].keep).collect();

        // L'audio est décidé d'abord : les sous-titres en dépendent.
        let manual = choice.launch.get(&kind).and_then(|wanted| match wanted {
            Some(key) => kept.iter().copied().find(|&i| keys[i] == *key).map(Some),
            None => Some(None),
        });
        let decision = manual.or_else(|| {
            let wanted = rules.launched(kind);
            let lost =
                all.iter().any(|&i| tracks[i].default) && !kept.iter().any(|&i| tracks[i].default);
            let known = wanted.filter(|l| kept.iter().any(|&i| tracks[i].language == **l));
            if known.is_none() && !lost {
                return None;
            }
            let language = known.or_else(|| kept.first().map(|&i| &tracks[i].language))?;
            Some(match kind {
                TrackKind::Audio => pick_audio(tracks, &kept, language),
                TrackKind::Subtitle => {
                    pick_subtitle(tracks, &kept, language, spoken(tracks, &states))
                }
            })
        });
        if let Some(launched) = decision {
            for &i in &all {
                states[i].launch = Some(i) == launched;
            }
        }
    }
    states
}

/// Garde les langues voulues et les pistes de langue inconnue. Si aucune piste
/// ne convient, mieux vaut tout garder que tout perdre.
fn keep_languages(
    tracks: &[Track],
    all: &[usize],
    wanted: &BTreeSet<Language>,
    states: &mut [TrackState],
) {
    if all.iter().any(|&i| wanted.contains(&tracks[i].language)) {
        for &i in all {
            let language = &tracks[i].language;
            states[i].keep = language.is_unknown() || wanted.contains(language);
        }
    }
}

/// Langue audio que l'on entendra.
fn spoken<'a>(tracks: &'a [Track], states: &[TrackState]) -> Option<&'a Language> {
    let audio = || {
        tracks
            .iter()
            .zip(states)
            .filter(|(t, s)| t.kind == TrackKind::Audio && s.keep)
    };
    audio()
        .find(|(_, s)| s.launch)
        .or_else(|| audio().next())
        .map(|(t, _)| &t.language)
}

fn pick_audio(tracks: &[Track], kept: &[usize], language: &Language) -> Option<usize> {
    kept.iter()
        .copied()
        .filter(|&i| tracks[i].language == *language)
        .min_by_key(|&i| (tracks[i].is_special(), !tracks[i].default))
}

/// Sous-titres complets si l'on entend une autre langue, sinon seulement ceux
/// des passages étrangers, s'il y en a.
fn pick_subtitle(
    tracks: &[Track],
    kept: &[usize],
    language: &Language,
    spoken: Option<&Language>,
) -> Option<usize> {
    let known = || {
        kept.iter()
            .copied()
            .filter(|&i| tracks[i].language == *language)
    };
    if spoken == Some(language) {
        return known()
            .filter(|&i| tracks[i].is_forced())
            .min_by_key(|&i| !tracks[i].default);
    }
    known().min_by_key(|&i| {
        let track = &tracks[i];
        (
            track.is_forced(),
            track.is_special(),
            track.is_for_hearing_impaired(),
            !track.default,
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `a:fre*:VFF` : audio, français, par défaut ; `F` : marque « forcé ».
    fn tracks(source: &[&str]) -> Vec<Track> {
        source
            .iter()
            .zip(2..)
            .map(|(text, number)| {
                let mut parts = text.splitn(3, ':');
                let kind = match parts.next() {
                    Some("a") => TrackKind::Audio,
                    _ => TrackKind::Subtitle,
                };
                let code = parts.next().unwrap();
                Track {
                    number,
                    kind,
                    codec: String::new(),
                    language: Language::new(code.trim_end_matches(['*', 'F'])),
                    title: parts.next().map(Into::into),
                    default: code.contains('*'),
                    forced: code.contains('F'),
                    hearing_impaired: false,
                    visual_impaired: false,
                    commentary: false,
                    channels: None,
                }
            })
            .collect()
    }

    fn rules(audio: &[&str], subtitles: &[&str], launch: [Option<&str>; 2]) -> TrackRules {
        let set = |codes: &[&str]| codes.iter().map(|c| Language::new(c)).collect();
        TrackRules {
            audio: set(audio),
            subtitles: set(subtitles),
            default_audio: launch[0].map(Language::new),
            default_subtitles: launch[1].map(Language::new),
        }
    }

    /// Pistes gardées, `*` marquant celles qui sont lancées.
    fn result(tracks: &[Track], rules: &TrackRules, choice: &TrackChoice) -> Vec<String> {
        select_tracks(tracks, rules, choice)
            .iter()
            .zip(tracks)
            .filter(|(s, _)| s.keep)
            .map(|(s, t)| format!("{}{}", t.number, if s.launch { "*" } else { "" }))
            .collect()
    }

    const FALLOUT: [&str; 8] = [
        "a:fre*:French (France)",
        "a:fre:French (Canadien)",
        "a:eng",
        "s:fre*F:French (France) Forced",
        "s:fre:French (France)",
        "s:freF:French (Canadien) Forced",
        "s:fre:French (Canadien)",
        "s:eng:SDH",
    ];
    const ANIME: [&str; 7] = [
        "a:jpn*:Japanese",
        "a:eng*:English",
        "s:eng*:English",
        "s:engF:English (Signs)",
        "s:fre*:French",
        "s:ara*:Arabic",
        "s:chi*:Chinese (Simplified)",
    ];

    #[test]
    fn language_codes_are_equivalent() {
        for code in ["fre", "fra", "fr", "FR", "fr-CA", "fr_FR"] {
            assert_eq!(Language::new(code).code(), "fr", "{code}");
        }
        assert_eq!(Language::new("jpn").native_name(), "日本語");
        assert_eq!(Language::new("tlh").native_name(), "tlh");
        for code in ["", "und", "mul", "zxx"] {
            assert!(Language::new(code).is_unknown(), "{code}");
        }
    }

    #[test]
    fn nothing_changes_without_rules() {
        for source in [&FALLOUT[..], &ANIME[..]] {
            let tracks = tracks(source);
            let states = select_tracks(&tracks, &TrackRules::default(), &TrackChoice::default());
            assert!(TrackEdit::new(&tracks, &states).is_empty());
        }
    }

    #[test]
    fn keeps_the_wanted_languages() {
        let none = TrackChoice::default();
        let fallout = tracks(&FALLOUT);
        let french = rules(&["fr"], &["fr"], [Some("fr"), Some("fr")]);
        assert_eq!(
            result(&fallout, &french, &none),
            ["2*", "3", "5*", "6", "7", "8"],
            "forced subtitles go with French audio"
        );
        let original = rules(&["en"], &["fr"], [None, None]);
        assert_eq!(
            result(&fallout, &original, &none),
            ["4*", "5*", "6", "7", "8"],
            "a launched track that stays is not changed"
        );
        let original = rules(&["en"], &["fr"], [Some("en"), Some("fr")]);
        assert_eq!(
            result(&fallout, &original, &none),
            ["4*", "5", "6*", "7", "8"],
            "full subtitles go with foreign audio"
        );
        let anime = tracks(&ANIME);
        let japanese = rules(&["ja"], &["fr"], [Some("ja"), Some("fr")]);
        assert_eq!(result(&anime, &japanese, &none), ["2*", "6*"]);
        // Sans réglage de lancement, une seule piste reste ce qu'elle était.
        assert_eq!(
            result(&anime, &rules(&["ja"], &["zh"], [None, None]), &none),
            ["2*", "8*"]
        );
    }

    #[test]
    fn a_removed_default_is_replaced() {
        let tracks = tracks(&["a:eng*", "a:fre:VFF · AD", "a:fre:VFF", "s:eng*", "s:fre"]);
        let kept = result(
            &tracks,
            &rules(&["fr"], &["fr"], [None, None]),
            &TrackChoice::default(),
        );
        assert_eq!(kept, ["3", "4*", "6"], "no subtitle over French audio");
    }

    #[test]
    fn never_removes_too_much() {
        let none = TrackChoice::default();
        let german = rules(&["de"], &["de"], [Some("de"), Some("de")]);
        let fallout = tracks(&FALLOUT);
        let states = select_tracks(&fallout, &german, &none);
        assert!(TrackEdit::new(&fallout, &states).is_empty());

        let single = tracks(&["a:jpn", "s:eng"]);
        let states = select_tracks(&single, &german, &none);
        assert!(TrackEdit::new(&single, &states).is_empty());

        let unknown = tracks(&["a:und*", "a:fre", "a:eng"]);
        assert_eq!(
            result(&unknown, &rules(&["fr"], &[], [None, None]), &none),
            ["2*", "3"]
        );

        let mut choice = TrackChoice::default();
        for key in track_keys(&fallout) {
            choice.keep.insert(key, false);
        }
        let kept = result(&fallout, &TrackRules::default(), &choice);
        assert_eq!(kept, ["2*", "3", "4"], "audio always stays");
    }

    #[test]
    fn a_wrong_forced_mark_does_not_hide_full_subtitles() {
        let anime = tracks(&["a:jpn*", "s:freF:FR Signs", "s:fre*F:FR Full (Trebuchet)"]);
        let french = rules(&[], &[], [None, Some("fr")]);
        assert_eq!(
            result(&anime, &french, &TrackChoice::default()),
            ["2*", "3", "4*"]
        );
    }

    #[test]
    fn a_choice_wins_over_the_rules() {
        let fallout = tracks(&FALLOUT);
        let keys = track_keys(&fallout);
        let mut choice = TrackChoice::default();
        choice.keep.insert(keys[2].clone(), true);
        choice.keep.insert(keys[1].clone(), false);
        choice
            .launch
            .insert(TrackKind::Audio, Some(keys[2].clone()));
        choice.launch.insert(TrackKind::Subtitle, None);
        let french = rules(&["fr"], &["fr"], [Some("fr"), Some("fr")]);
        assert_eq!(
            result(&fallout, &french, &choice),
            ["2", "4*", "5", "6", "7", "8"]
        );
        // Un choix qui porte sur une piste retirée est ignoré.
        choice.keep.insert(keys[2].clone(), false);
        assert_eq!(result(&fallout, &french, &choice)[0], "2*");
    }

    #[test]
    fn twin_tracks_are_told_apart() {
        let keys = track_keys(&tracks(&["s:spa", "s:spa", "s:spa:Latin"]));
        assert_ne!(keys[0], keys[1]);
        assert_eq!(
            keys,
            track_keys(&tracks(&["s:es", "s:es-ES", "s:spa:latin"]))
        );
    }
}
