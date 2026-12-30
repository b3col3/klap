use fluent_bundle::{FluentArgs, FluentBundle, FluentResource, FluentValue};
use gpui_kit::{App, Global, SharedString};
use unic_langid::{LanguageIdentifier, langid};

const FR: &str = include_str!("../locales/fr.ftl");
const EN: &str = include_str!("../locales/en.ftl");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    French,
    English,
}

impl Language {
    /// Choix de l'utilisateur, sinon langue du système, sinon anglais.
    pub fn resolve(choice: Option<&str>) -> Self {
        let code = choice
            .map(str::to_owned)
            .or_else(sys_locale::get_locale)
            .unwrap_or_default();
        if code.to_lowercase().starts_with("fr") {
            Self::French
        } else {
            Self::English
        }
    }

    pub fn code(self) -> &'static str {
        match self {
            Self::French => "fr",
            Self::English => "en",
        }
    }
}

pub struct I18n {
    bundle: FluentBundle<FluentResource>,
}

impl Global for I18n {}

impl I18n {
    pub fn new(language: Language) -> Self {
        let (id, source): (LanguageIdentifier, _) = match language {
            Language::French => (langid!("fr"), FR),
            Language::English => (langid!("en"), EN),
        };
        let resource = FluentResource::try_new(source.to_owned()).unwrap_or_else(|(partial, e)| {
            tracing::error!(?e, "translation file has errors");
            partial
        });
        let mut bundle = FluentBundle::new(vec![id]);
        bundle.set_use_isolating(false);
        if let Err(error) = bundle.add_resource(resource) {
            tracing::error!(?error, "duplicate translations");
        }
        Self { bundle }
    }

    fn format(&self, key: &str, args: Option<&FluentArgs<'_>>) -> SharedString {
        let Some(pattern) = self.bundle.get_message(key).and_then(|m| m.value()) else {
            tracing::error!(key, "missing translation");
            return key.to_owned().into();
        };
        let mut errors = Vec::new();
        let text = self.bundle.format_pattern(pattern, args, &mut errors);
        if !errors.is_empty() {
            tracing::error!(key, ?errors, "translation failed");
        }
        text.into_owned().into()
    }
}

pub fn tr(cx: &App, key: &str) -> SharedString {
    cx.global::<I18n>().format(key, None)
}

pub fn tr_with<'a>(cx: &App, key: &str, args: &[(&'a str, FluentValue<'a>)]) -> SharedString {
    let args: FluentArgs<'_> = args.iter().cloned().collect();
    cx.global::<I18n>().format(key, Some(&args))
}

/// Argument textuel d'une traduction.
pub fn text(value: impl ToString) -> FluentValue<'static> {
    FluentValue::from(value.to_string())
}

pub fn count(value: usize) -> FluentValue<'static> {
    FluentValue::from(value)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use super::*;

    fn keys(source: &str) -> BTreeSet<&str> {
        source
            .lines()
            .filter(|l| l.starts_with(|c: char| c.is_ascii_lowercase()))
            .filter_map(|l| l.split_once(" =").map(|(k, _)| k))
            .collect()
    }

    #[test]
    fn both_languages_have_the_same_keys() {
        assert_eq!(keys(FR), keys(EN));
        assert!(FluentResource::try_new(FR.to_owned()).is_ok());
        assert!(FluentResource::try_new(EN.to_owned()).is_ok());
    }

    #[test]
    fn plurals_and_fallback() {
        let fr = I18n::new(Language::French);
        let args: FluentArgs<'_> = [("count", count(3))].into_iter().collect();
        assert_eq!(fr.format("renamed", Some(&args)), "3 vidéos renommées");
        assert_eq!(fr.format("absent", None), "absent");
        assert_eq!(Language::resolve(Some("fr")), Language::French);
        assert_eq!(Language::resolve(Some("en")), Language::English);
    }
}
