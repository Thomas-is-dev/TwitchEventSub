use std::sync::OnceLock;

mod en;
mod fr;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    English,
    French,
}

fn select_language<'a>(locales: impl IntoIterator<Item = &'a str>) -> Language {
    for locale in locales {
        let language = locale
            .split(['-', '_', '.', '@'])
            .next()
            .unwrap_or_default();
        if language.eq_ignore_ascii_case("fr") {
            return Language::French;
        }
        if language.eq_ignore_ascii_case("en") {
            return Language::English;
        }
    }
    Language::English
}

pub fn language() -> Language {
    static LANGUAGE: OnceLock<Language> = OnceLock::new();
    *LANGUAGE.get_or_init(|| {
        let locales: Vec<String> = sys_locale::get_locales().collect();
        select_language(locales.iter().map(String::as_str))
    })
}

macro_rules! tr_in {
    ($language:expr, $key:ident $(, $arg:expr)* $(,)?) => {
        match $language {
            $crate::i18n::Language::English => $crate::english!($key $(, $arg)*),
            $crate::i18n::Language::French => $crate::french!($key $(, $arg)*),
        }
    };
}

macro_rules! tr {
    ($key:ident $(, $arg:expr)* $(,)?) => {
        tr_in!($crate::i18n::language(), $key $(, $arg)*)
    };
}

#[cfg(test)]
#[path = "../tests/unit/i18n.rs"]
mod tests;
