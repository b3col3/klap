use std::fmt;

use thiserror::Error;

use crate::{Episode, Identification, MediaKind, ReleaseInfo, sanitize_component};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Variable {
    Title,
    Series,
    OriginalTitle,
    Year,
    Season,
    Episode,
    Absolute,
    Resolution,
    Source,
    Codec,
    Group,
}

impl Variable {
    pub const ALL: [Self; 11] = [
        Self::Title,
        Self::Series,
        Self::OriginalTitle,
        Self::Year,
        Self::Season,
        Self::Episode,
        Self::Absolute,
        Self::Resolution,
        Self::Source,
        Self::Codec,
        Self::Group,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::Title => "title",
            Self::Series => "series",
            Self::OriginalTitle => "original_title",
            Self::Year => "year",
            Self::Season => "season",
            Self::Episode => "episode",
            Self::Absolute => "absolute",
            Self::Resolution => "resolution",
            Self::Source => "source",
            Self::Codec => "codec",
            Self::Group => "group",
        }
    }

    pub fn is_available_for(self, kind: MediaKind) -> bool {
        kind.is_episodic()
            || !matches!(
                self,
                Self::Series | Self::Season | Self::Episode | Self::Absolute
            )
    }

    fn is_numeric(self) -> bool {
        matches!(self, Self::Season | Self::Episode | Self::Absolute)
    }
}

impl fmt::Display for Variable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{{{}}}", self.name())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum TemplateError {
    #[error("template is empty")]
    Empty,
    #[error("unknown variable {{{0}}}")]
    UnknownVariable(String),
    #[error("variable {0} is not available for this media type")]
    UnavailableVariable(Variable),
    #[error("invalid number format in {{{0}}}")]
    InvalidWidth(String),
    #[error("unclosed '{0}'")]
    Unclosed(char),
    #[error("unexpected '{0}'")]
    Unexpected(char),
    #[error("empty folder or file name")]
    EmptyComponent,
    #[error("the file name contains no variable")]
    ConstantFileName,
}

#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum RenderError {
    #[error("no value for {0}")]
    MissingValue(Variable),
    #[error("the resulting name is empty")]
    EmptyName,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Token {
    Text(String),
    Value {
        variable: Variable,
        width: usize,
    },
    /// `<…>` : omise si l'une de ses variables n'a pas de valeur.
    Optional(Vec<Token>),
}

/// Modèle de nommage validé, par exemple
/// `{series}/Saison {season:02}/{series} - S{season:02}E{episode:02}< - {title}>`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RenameTemplate {
    components: Vec<Vec<Token>>,
}

impl RenameTemplate {
    pub fn parse(source: &str, kind: MediaKind) -> Result<Self, TemplateError> {
        if source.trim().is_empty() {
            return Err(TemplateError::Empty);
        }

        let mut components = vec![Vec::new()];
        let mut section: Option<Vec<Token>> = None;
        let mut chars = source.chars();

        while let Some(c) = chars.next() {
            match c {
                '<' if section.is_some() => return Err(TemplateError::Unexpected('<')),
                '<' => section = Some(Vec::new()),
                '>' => {
                    let tokens = section.take().ok_or(TemplateError::Unexpected('>'))?;
                    last(&mut components).push(Token::Optional(tokens));
                }
                '/' if section.is_some() => return Err(TemplateError::Unexpected('/')),
                '/' => components.push(Vec::new()),
                '}' => return Err(TemplateError::Unexpected('}')),
                '{' => {
                    let mut body = String::new();
                    loop {
                        match chars.next() {
                            Some('}') => break,
                            Some(c) if c != '{' => body.push(c),
                            _ => return Err(TemplateError::Unclosed('{')),
                        }
                    }
                    let token = parse_variable(&body, kind)?;
                    section
                        .as_mut()
                        .unwrap_or(last(&mut components))
                        .push(token);
                }
                c => push_text(section.as_mut().unwrap_or(last(&mut components)), c),
            }
        }

        if section.is_some() {
            return Err(TemplateError::Unclosed('<'));
        }
        if components.iter().any(|tokens| is_blank(tokens)) {
            return Err(TemplateError::EmptyComponent);
        }
        if !has_variable(last(&mut components)) {
            return Err(TemplateError::ConstantFileName);
        }
        Ok(Self { components })
    }

    /// Dossiers puis nom de fichier sans extension, déjà nettoyés.
    pub fn render(
        &self,
        identification: &Identification,
        release: &ReleaseInfo,
    ) -> Result<Vec<String>, RenderError> {
        self.components
            .iter()
            .map(|tokens| render_component(tokens, identification, release))
            .collect()
    }

    /// Nom de fichier seul, sans extension.
    pub fn render_file_name(
        &self,
        identification: &Identification,
        release: &ReleaseInfo,
    ) -> Result<String, RenderError> {
        let tokens = self.components.last().ok_or(RenderError::EmptyName)?;
        render_component(tokens, identification, release)
    }
}

fn last(components: &mut Vec<Vec<Token>>) -> &mut Vec<Token> {
    if components.is_empty() {
        components.push(Vec::new());
    }
    let index = components.len() - 1;
    &mut components[index]
}

fn push_text(tokens: &mut Vec<Token>, c: char) {
    if let Some(Token::Text(text)) = tokens.last_mut() {
        text.push(c);
    } else {
        tokens.push(Token::Text(c.to_string()));
    }
}

fn is_blank(tokens: &[Token]) -> bool {
    tokens
        .iter()
        .all(|t| matches!(t, Token::Text(text) if sanitize_component(text).is_empty()))
}

fn has_variable(tokens: &[Token]) -> bool {
    tokens.iter().any(|t| match t {
        Token::Value { .. } => true,
        Token::Optional(inner) => has_variable(inner),
        Token::Text(_) => false,
    })
}

fn parse_variable(body: &str, kind: MediaKind) -> Result<Token, TemplateError> {
    let (name, width) = match body.split_once(':') {
        Some((name, width)) => (name.trim(), Some(width.trim())),
        None => (body.trim(), None),
    };
    let variable = Variable::ALL
        .into_iter()
        .find(|v| v.name() == name)
        .ok_or_else(|| TemplateError::UnknownVariable(name.to_owned()))?;
    if !variable.is_available_for(kind) {
        return Err(TemplateError::UnavailableVariable(variable));
    }
    let width = match width {
        None => 1,
        Some(w) => w
            .parse::<usize>()
            .ok()
            .filter(|w| (1..=6).contains(w) && variable.is_numeric())
            .ok_or_else(|| TemplateError::InvalidWidth(body.to_owned()))?,
    };
    Ok(Token::Value { variable, width })
}

fn render_component(
    tokens: &[Token],
    identification: &Identification,
    release: &ReleaseInfo,
) -> Result<String, RenderError> {
    let name = sanitize_component(&render_tokens(tokens, identification, release)?);
    if name.is_empty() {
        return Err(RenderError::EmptyName);
    }
    Ok(name)
}

fn render_tokens(
    tokens: &[Token],
    identification: &Identification,
    release: &ReleaseInfo,
) -> Result<String, RenderError> {
    let mut out = String::new();
    for token in tokens {
        match token {
            Token::Text(text) => out.push_str(text),
            Token::Value { variable, width } => out.push_str(
                &value(*variable, *width, identification, release)
                    .filter(|v| !v.trim().is_empty())
                    .ok_or(RenderError::MissingValue(*variable))?,
            ),
            Token::Optional(inner) => {
                if let Ok(text) = render_tokens(inner, identification, release) {
                    out.push_str(&text);
                }
            }
        }
    }
    Ok(out)
}

fn value(
    variable: Variable,
    width: usize,
    identification: &Identification,
    release: &ReleaseInfo,
) -> Option<String> {
    let media = &identification.media;
    let episodes = &identification.episodes;
    match variable {
        Variable::Title if identification.kind.is_episodic() => episode_titles(episodes),
        Variable::Title | Variable::Series => Some(media.title.clone()),
        Variable::OriginalTitle => media.original_title.clone(),
        Variable::Year => media.year.map(|y| y.to_string()),
        Variable::Season => episodes.first().map(|e| format!("{:0width$}", e.season)),
        Variable::Episode => numbers(episodes.iter().map(|e| Some(e.number)), width, "-E"),
        Variable::Absolute => numbers(episodes.iter().map(|e| e.absolute), width, "-"),
        Variable::Resolution => release.resolution.clone(),
        Variable::Source => release.source.clone(),
        Variable::Codec => release.codec.clone(),
        Variable::Group => release.group.clone(),
    }
}

/// `01`, ou `01-E03` : seuls le premier et le dernier épisode sont écrits.
fn numbers(
    values: impl Iterator<Item = Option<u32>>,
    width: usize,
    separator: &str,
) -> Option<String> {
    let values = values.collect::<Option<Vec<_>>>()?;
    let first = values.first()?;
    let last = values.last()?;
    Some(if first == last {
        format!("{first:0width$}")
    } else {
        format!("{first:0width$}{separator}{last:0width$}")
    })
}

fn episode_titles(episodes: &[Episode]) -> Option<String> {
    let mut titles: Vec<&str> = Vec::new();
    for episode in episodes {
        let title = episode.title.as_deref()?;
        if !titles.contains(&title) {
            titles.push(title);
        }
    }
    (!titles.is_empty()).then(|| titles.join(" & "))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{MediaMatch, ProviderId};

    const EPISODE: &str =
        "{series}/Saison {season:02}/{series} - S{season:02}E{episode:02}< - {title}>";

    fn identification(kind: MediaKind, title: &str, episodes: Vec<Episode>) -> Identification {
        Identification {
            media: MediaMatch {
                provider: ProviderId::Tmdb,
                id: "1".into(),
                kind,
                title: title.into(),
                original_title: None,
                aliases: vec![],
                year: Some(1999),
                overview: None,
                poster_url: None,
                links: crate::Links::default(),
            },
            kind,
            episodes,
        }
    }

    fn episode(number: u32, title: Option<&str>) -> Episode {
        Episode {
            season: 1,
            number,
            absolute: Some(number),
            title: title.map(Into::into),
            id: None,
            aired: None,
        }
    }

    fn render(template: &str, id: &Identification) -> Result<String, RenderError> {
        RenameTemplate::parse(template, id.kind)
            .unwrap()
            .render(id, &ReleaseInfo::default())
            .map(|c| c.join("/"))
    }

    #[test]
    fn renders_movies() {
        let mut id = identification(MediaKind::Movie, "Matrix", vec![]);
        let template = "{title}< ({year})>/{title}< ({year})>< [{resolution}]>";
        assert_eq!(
            render(template, &id).unwrap(),
            "Matrix (1999)/Matrix (1999)"
        );
        id.media.year = None;
        assert_eq!(render(template, &id).unwrap(), "Matrix/Matrix");
    }

    #[test]
    fn renders_episodes() {
        let one = identification(MediaKind::Series, "Dark", vec![episode(1, Some("Secrets"))]);
        assert_eq!(
            render(EPISODE, &one).unwrap(),
            "Dark/Saison 01/Dark - S01E01 - Secrets"
        );
        let several = identification(
            MediaKind::Series,
            "Dark",
            vec![episode(1, Some("A")), episode(2, Some("B"))],
        );
        assert_eq!(
            render(EPISODE, &several).unwrap(),
            "Dark/Saison 01/Dark - S01E01-E02 - A & B"
        );
        let untitled = identification(MediaKind::Anime, "Dark", vec![episode(12, None)]);
        assert_eq!(
            render(EPISODE, &untitled).unwrap(),
            "Dark/Saison 01/Dark - S01E12"
        );
    }

    #[test]
    fn a_slash_in_a_title_never_creates_a_folder() {
        let id = identification(MediaKind::Movie, "../Face/Off", vec![]);
        assert_eq!(render("{title}", &id).unwrap(), "-Face-Off");
    }

    #[test]
    fn reports_missing_values() {
        let id = identification(MediaKind::Series, "Dark", vec![]);
        assert_eq!(
            render("{series} {episode}", &id),
            Err(RenderError::MissingValue(Variable::Episode))
        );
    }

    #[test]
    fn rejects_invalid_templates() {
        let parse = |s| RenameTemplate::parse(s, MediaKind::Movie).unwrap_err();
        assert_eq!(parse("  "), TemplateError::Empty);
        assert_eq!(parse("{foo}"), TemplateError::UnknownVariable("foo".into()));
        assert_eq!(parse("{title"), TemplateError::Unclosed('{'));
        assert_eq!(parse("{title}<a"), TemplateError::Unclosed('<'));
        assert_eq!(parse("{title}>"), TemplateError::Unexpected('>'));
        assert_eq!(parse("{title}<a/b>"), TemplateError::Unexpected('/'));
        assert_eq!(parse("/{title}"), TemplateError::EmptyComponent);
        assert_eq!(parse("../{title}"), TemplateError::EmptyComponent);
        assert_eq!(parse("{title}/film"), TemplateError::ConstantFileName);
        assert_eq!(
            parse("{title:02}"),
            TemplateError::InvalidWidth("title:02".into())
        );
        assert_eq!(
            parse("{season}"),
            TemplateError::UnavailableVariable(Variable::Season)
        );
    }
}
