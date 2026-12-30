/// Limite par élément de chemin. Les systèmes acceptent 255 octets ; la marge
/// couvre l'extension et les suffixes de sous-titres (`.fr.forced.srt`).
const MAX_BYTES: usize = 220;

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

/// Rend un nom de fichier ou de dossier valide sous Linux, macOS et Windows.
///
/// Les règles de Windows s'appliquent partout : une médiathèque est souvent
/// sur un disque partagé. Le résultat peut être vide.
pub fn sanitize_component(raw: &str) -> String {
    let mut text = String::with_capacity(raw.len());
    for c in raw.chars() {
        match c {
            ':' if text.is_empty() || text.ends_with(char::is_whitespace) => text.push('-'),
            ':' => text.push_str(" -"),
            '/' | '\\' | '|' => text.push('-'),
            '"' => text.push('\''),
            '?' | '*' | '<' | '>' => {}
            c if c.is_whitespace() => text.push(' '),
            c if c.is_control() || is_invisible(c) => {}
            c => text.push(c),
        }
    }

    let mut out = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.len() > MAX_BYTES {
        out.truncate(out.floor_char_boundary(MAX_BYTES));
    }
    let out = out
        .trim_start_matches(['.', ' '])
        .trim_end_matches(['.', ' ']);

    let base = out.split('.').next().unwrap_or_default().trim_end();
    if RESERVED.iter().any(|r| r.eq_ignore_ascii_case(base)) {
        return format!("_{out}");
    }
    out.to_owned()
}

/// Marques de direction et espaces sans chasse : elles rendraient un nom trompeur.
fn is_invisible(c: char) -> bool {
    matches!(c, '\u{200B}'..='\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2060}'..='\u{2069}' | '\u{FEFF}')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn replaces_forbidden_characters() {
        assert_eq!(sanitize_component("Alien : Romulus"), "Alien - Romulus");
        assert_eq!(
            sanitize_component("Mission: Impossible"),
            "Mission - Impossible"
        );
        assert_eq!(sanitize_component("AC/DC \"Live\"?"), "AC-DC 'Live'");
        assert_eq!(sanitize_component("a\u{202E}b\n c\t"), "ab c");
    }

    #[test]
    fn neutralises_traversal_and_reserved_names() {
        assert_eq!(sanitize_component(".."), "");
        assert_eq!(sanitize_component("../../etc"), "-..-etc");
        assert_eq!(sanitize_component("con"), "_con");
        assert_eq!(sanitize_component("NUL.txt"), "_NUL.txt");
        assert_eq!(sanitize_component("Fin..."), "Fin");
    }

    #[test]
    fn truncates_on_a_character_boundary() {
        let out = sanitize_component(&"é".repeat(300));
        assert!(out.len() <= MAX_BYTES && out.chars().all(|c| c == 'é'));
    }
}
