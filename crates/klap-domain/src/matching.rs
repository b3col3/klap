use crate::{MediaKind, MediaMatch, ParsedName};

const CONFIDENT: f64 = 0.85;
const CLEAR_LEAD: f64 = 0.05;
/// Ressemblance accordée à une proposition unique dont seul le sous-titre manque.
const MAIN_TITLE_ONLY: f64 = 0.90;

/// Décision prise sur une liste de candidats classés.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Le premier candidat s'impose.
    Confident,
    /// Plusieurs candidats se valent, ou aucun ne ressemble assez.
    Uncertain,
    NoCandidate,
}

/// Forme comparable d'un titre : minuscules, sans accents ni ponctuation.
pub fn normalize(title: &str) -> String {
    let mut out = String::with_capacity(title.len());
    for c in title.chars().flat_map(char::to_lowercase) {
        match c {
            '\'' | '’' | '`' => {}
            '&' => out.push_str(" and "),
            'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => out.push('a'),
            'ç' | 'č' | 'ć' => out.push('c'),
            'è' | 'é' | 'ê' | 'ë' | 'ē' | 'ě' => out.push('e'),
            'ì' | 'í' | 'î' | 'ï' | 'ī' => out.push('i'),
            'ñ' | 'ń' => out.push('n'),
            'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => out.push('o'),
            'ù' | 'ú' | 'û' | 'ü' | 'ū' => out.push('u'),
            'ý' | 'ÿ' => out.push('y'),
            'š' | 'ś' => out.push('s'),
            'ž' | 'ź' | 'ż' => out.push('z'),
            'ł' => out.push('l'),
            'œ' => out.push_str("oe"),
            'æ' => out.push_str("ae"),
            'ß' => out.push_str("ss"),
            c if c.is_alphanumeric() => out.push(c),
            _ => out.push(' '),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Mots qui en disent peu sur l'œuvre : leur absence compte peu.
const MINOR_WORDS: [&str; 24] = [
    "the", "a", "an", "of", "and", "le", "la", "les", "l", "de", "du", "des", "d", "et", "un",
    "une", "der", "die", "das", "el", "no", "wa", "to", "in",
];
/// Ressemblance minimale pour voir dans deux mots une simple faute de frappe.
const SAME_WORD: f64 = 0.75;
/// Plafond quand les numéros diffèrent : « Rocky II » n'est pas « Rocky III ».
const OTHER_NUMBER: f64 = 0.80;

/// Mots d'un titre, chiffres romains convertis. « V » n'en est un qu'à la fin,
/// pour épargner « V pour Vendetta » ou « Batman v Superman ».
fn words(title: &str) -> Vec<String> {
    let title = normalize(title);
    let words: Vec<&str> = title.split(' ').filter(|w| !w.is_empty()).collect();
    let last = words.len().saturating_sub(1);
    words
        .iter()
        .enumerate()
        .map(|(position, word)| {
            let roman = ["ii", "iii", "iv", "v", "vi", "vii", "viii", "ix"]
                .iter()
                .position(|r| r == word)
                .filter(|_| position > 0 && (*word != "v" || position == last));
            match (roman, word.parse::<u32>()) {
                (Some(index), _) => (index + 2).to_string(),
                (None, Ok(number)) => number.to_string(),
                _ => (*word).to_owned(),
            }
        })
        .collect()
}

fn is_number(word: &str) -> bool {
    word.bytes().all(|b| b.is_ascii_digit())
}

/// Ressemblance entre deux titres, de 0 à 1.
///
/// La meilleure de deux mesures : la distance d'édition sur le titre entier
/// supporte les fautes de frappe, les mots en commun supportent un article
/// oublié ou un ordre différent.
pub fn similarity(a: &str, b: &str) -> f64 {
    let (a, b) = (words(a), words(b));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let best = edit_similarity(&a.join(" "), &b.join(" ")).max(shared_words(&a, &b));
    let numbers = |words: &[String]| {
        let mut found: Vec<String> = words.iter().filter(|w| is_number(w)).cloned().collect();
        found.sort_unstable();
        found
    };
    if numbers(&a) == numbers(&b) {
        best
    } else {
        best.min(OTHER_NUMBER)
    }
}

/// Coefficient de Dice pondéré, où chaque mot ne sert qu'une fois.
fn shared_words(a: &[String], b: &[String]) -> f64 {
    let weight = |word: &str| {
        if MINOR_WORDS.contains(&word) {
            0.3
        } else {
            1.0
        }
    };
    let mut left: Vec<&String> = b.iter().collect();
    let mut shared = 0.0;
    for word in a {
        let best = left
            .iter()
            .enumerate()
            .map(|(index, other)| (index, edit_similarity(word, other)))
            .max_by(|x, y| x.1.total_cmp(&y.1));
        let Some((index, likeness)) = best else {
            break;
        };
        if likeness == 1.0 || (likeness >= SAME_WORD && !is_number(word)) {
            shared += likeness * (weight(word) + weight(left[index]));
            left.swap_remove(index);
        }
    }
    let total: f64 = a.iter().chain(b).map(|w| weight(w)).sum();
    shared / total
}

/// Distance de Levenshtein ramenée entre 0 (rien en commun) et 1 (identiques).
fn edit_similarity(a: &str, b: &str) -> f64 {
    if a == b {
        return 1.0;
    }
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    1.0 - levenshtein(&a, &b) as f64 / a.len().max(b.len()).max(1) as f64
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut diagonal = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let substitution = diagonal + usize::from(ca != cb);
            diagonal = row[j + 1];
            row[j + 1] = substitution.min(diagonal + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

/// Titre sans son sous-titre : « Hell Mode: The Hardcore… » donne « Hell Mode ».
fn main_title(title: &str) -> &str {
    let end = [":", "：", "～", "〜", " - ", " – ", " — "]
        .iter()
        .filter_map(|separator| title.find(separator))
        .min()
        .unwrap_or(title.len());
    title[..end].trim()
}

fn names_main_title(titles: &[String], candidate: &MediaMatch) -> bool {
    candidate.all_titles().any(|known| {
        let known = normalize(main_title(known));
        !known.is_empty() && titles.iter().any(|wanted| normalize(wanted) == known)
    })
}

fn score(
    parsed: &ParsedName,
    titles: &[String],
    candidate: &MediaMatch,
    preferred: Option<MediaKind>,
    alone: bool,
) -> f64 {
    let mut best = candidate
        .all_titles()
        .flat_map(|known| titles.iter().map(move |wanted| similarity(wanted, known)))
        .fold(0.0, f64::max);
    // Les fichiers omettent souvent le sous-titre. Sans concurrent, ce n'est
    // pas ambigu ; avec plusieurs suites possibles, l'utilisateur tranche.
    if alone && names_main_title(titles, candidate) {
        best = best.max(MAIN_TITLE_ONLY);
    }
    let year_penalty = match (parsed.year, candidate.year) {
        (Some(a), Some(b)) => match a.abs_diff(b) {
            0 => 0.0,
            1 => 0.04,
            // L'année d'un épisode est souvent celle de la saison, pas de la série.
            _ if parsed.kind.is_episodic() => 0.10,
            _ => 0.30,
        },
        (Some(_), None) => 0.06,
        _ => 0.0,
    };
    let kind_penalty = if preferred.is_some_and(|kind| kind != candidate.kind) {
        0.10
    } else {
        0.0
    };
    (best - year_penalty - kind_penalty).max(0.0)
}

/// Classe les candidats du plus au moins probable. `titles` regroupe le titre
/// lu dans le nom du fichier et ses variantes connues.
///
/// À titre égal, un anime passe devant une série si l'on cherche un anime. La
/// réciproque ne vaut que si l'utilisateur a choisi « Série » (`kind_locked`) :
/// le nom du fichier seul ne distingue pas bien les deux.
pub fn rank(
    parsed: &ParsedName,
    titles: &[String],
    candidates: Vec<MediaMatch>,
    kind_locked: bool,
) -> Vec<(f64, MediaMatch)> {
    let preferred = match parsed.kind {
        MediaKind::Anime => Some(MediaKind::Anime),
        MediaKind::Series if kind_locked => Some(MediaKind::Series),
        _ => None,
    }
    .filter(|kind| candidates.iter().any(|c| c.kind == *kind));
    let alone = candidates.len() == 1;
    let mut ranked: Vec<_> = candidates
        .into_iter()
        .map(|c| (score(parsed, titles, &c, preferred, alone), c))
        .collect();
    // Tri stable : à score égal, l'ordre de pertinence de la source est gardé.
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0));
    ranked
}

pub fn judge(ranked: &[(f64, MediaMatch)]) -> Verdict {
    match ranked {
        [] => Verdict::NoCandidate,
        [(best, _), rest @ ..] => {
            let lead = rest.first().map_or(1.0, |(second, _)| best - second);
            if *best >= CONFIDENT && lead >= CLEAR_LEAD {
                Verdict::Confident
            } else {
                Verdict::Uncertain
            }
        }
    }
}

/// Suites courantes d'animes ; « I » seul est trop ambigu.
fn roman(word: &str) -> Option<u32> {
    let index = ["II", "III", "IV", "V"].iter().position(|r| *r == word)?;
    u32::try_from(index + 2).ok()
}

/// Sépare « Titre 2nd Season » ou « Titre S2 » en titre et numéro de saison.
pub fn split_season_suffix(title: &str) -> (String, Option<u32>) {
    let words: Vec<&str> = title.split_whitespace().collect();
    let number = |w: &str| w.parse::<u32>().ok().filter(|n| (1..100).contains(n));
    let ordinal = |w: &str| {
        let w = w.to_ascii_lowercase();
        ["st", "nd", "rd", "th"]
            .iter()
            .find_map(|s| w.strip_suffix(s))
            .and_then(number)
    };
    let is_season = |w: &str| w.eq_ignore_ascii_case("season") || w.eq_ignore_ascii_case("saison");

    let found = match words.as_slice() {
        [head @ .., s, n] if is_season(s) => number(n).map(|n| (head, n)),
        [head @ .., n, s] if is_season(s) => ordinal(n).map(|n| (head, n)),
        [head @ .., s] => s
            .strip_prefix(['S', 's'])
            .and_then(number)
            .or_else(|| roman(s))
            .map(|n| (head, n)),
        [] => None,
    };
    match found {
        Some((head, n)) if !head.is_empty() => (
            head.join(" ").trim_end_matches([' ', '-', ':']).to_owned(),
            Some(n),
        ),
        _ => (title.trim().to_owned(), None),
    }
}

/// Clé commune aux épisodes d'une même série, d'après leurs noms de fichiers.
/// `None` pour un film ou un titre illisible.
pub fn series_key(parsed: &ParsedName) -> Option<String> {
    let title = normalize(&split_season_suffix(&parsed.title).0);
    if !parsed.kind.is_episodic() || title.is_empty() {
        return None;
    }
    Some(match parsed.year {
        Some(year) => format!("{title}|{year}"),
        None => title,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ProviderId, ReleaseInfo};

    fn parsed(title: &str, year: Option<i32>) -> ParsedName {
        ParsedName {
            kind: MediaKind::Movie,
            title: title.into(),
            year,
            season: None,
            episodes: vec![],
            release: ReleaseInfo::default(),
        }
    }

    fn candidate(title: &str, year: i32) -> MediaMatch {
        MediaMatch {
            provider: ProviderId::Tmdb,
            id: format!("{title}{year}"),
            kind: MediaKind::Movie,
            title: title.into(),
            original_title: None,
            aliases: vec![],
            year: Some(year),
            overview: None,
            poster_url: None,
            links: crate::Links::default(),
        }
    }

    fn decide(p: &ParsedName, c: Vec<MediaMatch>) -> (Verdict, Option<i32>) {
        let ranked = rank(p, std::slice::from_ref(&p.title), c, false);
        (judge(&ranked), ranked.first().and_then(|r| r.1.year))
    }

    #[test]
    fn normalizes_titles() {
        assert_eq!(normalize("L’Été : Œuvre & Cie"), "lete oeuvre and cie");
        assert!(similarity("Amélie", "amelie") > 0.99);
        assert!(similarity("進撃の巨人", "進撃の巨人") > 0.99);
        assert!(similarity("Dark", "Friends") < 0.5);
    }

    #[test]
    fn compares_real_titles() {
        let same = [
            ("Walking Dead", "The Walking Dead"),
            ("Rocky 2", "Rocky II"),
            ("Spider-Man: No Way Home", "Spiderman No Way Home"),
            (
                "Asterix Obelix contre Cesar",
                "Astérix & Obélix contre César",
            ),
            (
                "Lord of the Rings The Two Towers",
                "The Lord of the Rings: The Two Towers",
            ),
            (
                "The Two Towers - The Lord of the Rings",
                "The Lord of the Rings: The Two Towers",
            ),
            ("Shingeki no Kyojin", "Shingeki no Kyoujin"),
            ("Odyssee", "L'Odyssée"),
        ];
        for (a, b) in same {
            assert!(similarity(a, b) >= CONFIDENT, "{a} / {b}");
        }
        let different = [
            ("Rocky II", "Rocky III"),
            ("Dune 2", "Dune 3"),
            ("Dark", "Dark Matter"),
            ("Shameless", "Shameless US"),
            ("Black Clover", "Mugyutto! Black Clover"),
            ("Alien", "Aliens"),
            ("Dreamland", "Welcome to Dreamland"),
            ("Naruto", "Naruto Shippuden"),
        ];
        for (a, b) in different {
            assert!(similarity(a, b) < CONFIDENT, "{a} / {b}");
        }
        // Limites connues : une faute refusée, un mot voisin accepté. Le vrai
        // titre, s'il est proposé, passe devant.
        assert!(similarity("Freiren", "Frieren") < CONFIDENT);
        assert!(similarity("The Office", "The Officer") > CONFIDENT);
        assert!(similarity("The Office", "The Office") > similarity("The Office", "The Officer"));
        assert!(similarity("Batman v Superman", "Batman vs Superman") > CONFIDENT);
    }

    #[test]
    fn a_chosen_kind_decides_between_homonyms() {
        let anime = MediaMatch {
            kind: MediaKind::Anime,
            ..candidate("One Piece", 1999)
        };
        let series = MediaMatch {
            kind: MediaKind::Series,
            ..candidate("One Piece", 2023)
        };
        let first = |kind, locked| {
            let parsed = ParsedName {
                kind,
                ..parsed("One Piece", None)
            };
            let titles = [parsed.title.clone()];
            let ranked = rank(
                &parsed,
                &titles,
                vec![anime.clone(), series.clone()],
                locked,
            );
            (judge(&ranked), ranked[0].1.kind)
        };
        assert_eq!(
            first(MediaKind::Anime, false),
            (Verdict::Confident, MediaKind::Anime)
        );
        assert_eq!(
            first(MediaKind::Series, true),
            (Verdict::Confident, MediaKind::Series)
        );
        assert_eq!(first(MediaKind::Series, false).0, Verdict::Uncertain);
    }

    #[test]
    fn the_year_separates_homonyms() {
        let films = || vec![candidate("Dune", 1984), candidate("Dune", 2021)];
        assert_eq!(
            decide(&parsed("Dune", Some(2021)), films()),
            (Verdict::Confident, Some(2021))
        );
        assert_eq!(decide(&parsed("Dune", None), films()).0, Verdict::Uncertain);
    }

    #[test]
    fn refuses_weak_matches() {
        let weak = decide(&parsed("Dark", None), vec![candidate("Dark Matter", 2024)]);
        assert_eq!(weak.0, Verdict::Uncertain);
        assert_eq!(
            decide(&parsed("Dune", None), vec![]).0,
            Verdict::NoCandidate
        );
    }

    #[test]
    fn a_single_candidate_may_only_lack_its_subtitle() {
        let verdict = |title, year, candidates| decide(&parsed(title, year), candidates).0;
        let hell_mode = || candidate("Hell Mode: The Hardcore Gamer Dominates", 2026);
        assert_eq!(
            verdict("Hell Mode", None, vec![hell_mode()]),
            Verdict::Confident
        );
        assert_eq!(
            verdict("Hell Mode", Some(2026), vec![hell_mode()]),
            Verdict::Confident
        );
        assert_eq!(
            verdict("Hell Mode", Some(1999), vec![hell_mode()]),
            Verdict::Uncertain
        );
        let other = candidate("Hell Mode: Origins", 2020);
        assert_eq!(
            verdict("Hell Mode", None, vec![hell_mode(), other]),
            Verdict::Uncertain
        );
    }

    #[test]
    fn cuts_subtitles() {
        assert_eq!(main_title("Dune: Part Two"), "Dune");
        assert_eq!(main_title("ヘルモード ～やり込み好き～"), "ヘルモード");
        assert_eq!(main_title("Mission - Impossible"), "Mission");
        assert_eq!(main_title("Spider-Man"), "Spider-Man");
    }

    #[test]
    fn episodes_of_a_series_share_a_key() {
        let key = |title, year, kind| {
            series_key(&ParsedName {
                kind,
                ..parsed(title, year)
            })
        };
        let series = |title, year| key(title, year, MediaKind::Series);
        assert!(series("Hell Mode", None).is_some());
        assert_eq!(series("HELL  mode!", None), series("Hell Mode", None));
        assert_eq!(series("Mob Psycho S2", None), series("Mob Psycho", None));
        assert_eq!(
            key("Hell Mode", None, MediaKind::Anime),
            series("Hell Mode", None)
        );
        assert_ne!(
            series("Doctor Who", Some(1963)),
            series("Doctor Who", Some(2005))
        );
        assert_eq!(key("Dune", None, MediaKind::Movie), None);
        assert_eq!(series(" - ", None), None);
    }

    #[test]
    fn extracts_season_suffixes() {
        let split = |t| split_season_suffix(t);
        assert_eq!(split("Mob Psycho S2"), ("Mob Psycho".into(), Some(2)));
        assert_eq!(split("Frieren 2nd Season"), ("Frieren".into(), Some(2)));
        assert_eq!(split("Titan - Season 3"), ("Titan".into(), Some(3)));
        assert_eq!(
            split("Mob Psycho 100 III"),
            ("Mob Psycho 100".into(), Some(3))
        );
        assert_eq!(split("Season 3"), ("Season 3".into(), None));
        assert_eq!(split("Se7en"), ("Se7en".into(), None));
    }
}
