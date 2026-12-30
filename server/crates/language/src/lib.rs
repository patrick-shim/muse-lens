//! The language of what a person reads. English stands in the code, and `ko/*.json` has the
//! Korean for each phrase, so another language is one more folder. The screens read the same
//! file for the words of `core`. Logs, names and codes are never translated.
//!
//! `{name}` in a phrase stands for a value. `one|many` has a form for exactly one and another for
//! every other `{count}`; a language without the difference gives one form.
use std::{
    collections::HashMap,
    fmt::Display,
    path::Path,
    sync::{
        LazyLock,
        atomic::{AtomicU8, Ordering},
    },
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Language {
    English,
    Korean,
}
impl Language {
    pub const ALL: [Self; 2] = [Self::English, Self::Korean];
    /// As it stands in the settings and on the command line.
    pub const fn name(self) -> &'static str {
        match self {
            Self::English => "en",
            Self::Korean => "ko",
        }
    }
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|each| each.name() == name)
    }
}

/// Chooses the language of a program from the start, for example of the tests.
pub const VARIABLE: &str = "MUSELENS_LANGUAGE";
/// Without a choice.
pub const DEFAULT: Language = Language::English;
/// What everything spoke before there was a choice. Whoever used it then keeps it.
pub const BEFORE: Language = Language::Korean;

/// Names the file with the language of the server that runs beside this program. Its container
/// has one, as its commands know nothing else of what the owner chose.
const SERVER: &str = "MUSELENS_LANGUAGE_FILE";

/// The server tells the programs beside it what it speaks. It works as well without.
pub fn tell(language: Language) {
    if let Some(file) = std::env::var_os(SERVER) {
        tell_in(file.as_ref(), language);
    }
}
/// What the server beside this program speaks. None without one, and before it has begun.
pub fn told() -> Option<Language> {
    told_in(std::env::var_os(SERVER)?.as_ref())
}
fn tell_in(file: &Path, language: Language) {
    if told_in(file) != Some(language) {
        // Whole at once, as a command may read it just now.
        let whole = file.with_extension(std::process::id().to_string());
        let _ = std::fs::write(&whole, language.name()).and_then(|()| std::fs::rename(whole, file));
    }
}
fn told_in(file: &Path) -> Option<Language> {
    Language::named(&std::fs::read_to_string(file).ok()?)
}

/// What the environment of this program asks for.
pub fn asked() -> Option<Language> {
    std::env::var(VARIABLE)
        .ok()
        .as_deref()
        .and_then(Language::named)
}

static SPOKEN: LazyLock<AtomicU8> =
    LazyLock::new(|| AtomicU8::new(asked().unwrap_or(DEFAULT) as u8));

/// The language of this program from now on.
pub fn speak(language: Language) {
    SPOKEN.store(language as u8, Ordering::Relaxed);
}
pub fn spoken() -> Language {
    if SPOKEN.load(Ordering::Relaxed) == Language::Korean as u8 {
        Language::Korean
    } else {
        Language::English
    }
}

const KOREAN: [&str; 5] = [
    include_str!("../ko/core.json"),
    include_str!("../ko/terminal.json"),
    include_str!("../ko/cli.json"),
    include_str!("../ko/ops.json"),
    include_str!("../ko/server.json"),
];
static CATALOG: LazyLock<HashMap<String, String>> = LazyLock::new(|| {
    let read = |text| serde_json::from_str::<HashMap<_, _>>(text).unwrap_or_default();
    KOREAN.into_iter().flat_map(read).collect()
});

/// The English phrase in the language of this program. One that nobody translated stays English.
pub fn phrase(english: &'static str) -> &'static str {
    match spoken() {
        Language::English => english,
        Language::Korean => CATALOG.get(english).map_or(english, String::as_str),
    }
}

/// The words that a phrase has in the language of this program, for those that are only known
/// while it runs, such as a help that clap has put together. None when it is not translated.
pub fn translated(english: &str) -> Option<&'static str> {
    match spoken() {
        Language::English => None,
        Language::Korean => CATALOG.get(english).map(String::as_str),
    }
}

/// A phrase with its values. `say!` calls it.
pub fn filled(english: &'static str, values: &[(&str, &dyn Display)]) -> String {
    let words = phrase(english);
    let of = |name: &str| values.iter().find(|(own, _)| *own == name);
    // Without a count, a `|` is only itself, for example in a command to be copied.
    let forms = of("count").zip(words.split_once('|'));
    let words = match forms {
        Some(((_, count), (one, _))) if count.to_string() == "1" => one,
        Some((_, (_, many))) => many,
        None => words,
    };
    let mut said = String::with_capacity(words.len());
    let mut rest = words;
    // From left to right, so that a value with braces of its own is told as it is.
    while let Some((before, name, after)) = rest.split_once('{').and_then(|(before, after)| {
        after
            .split_once('}')
            .map(|(name, after)| (before, name, after))
    }) {
        said += before;
        match of(name) {
            Some((_, value)) => said += &value.to_string(),
            None => said += &format!("{{{name}}}"),
        }
        rest = after;
    }
    said + rest
}

/// `say!("Saved")`, or `say!("{count} photos of {who}", count = 3, who)` with a value for each name.
#[macro_export]
macro_rules! say {
    ($english:literal $(,)?) => { $crate::phrase($english) };
    ($english:literal, $($name:ident $(= $value:expr)?),+ $(,)?) => {
        $crate::filled($english, &[$((stringify!($name), $crate::say!(@value $name $(= $value)?))),+])
    };
    (@value $name:ident = $value:expr) => { &$value };
    (@value $name:ident) => { &$name };
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(phrase: &str) -> Vec<&str> {
        let mut names: Vec<_> = phrase
            .split('{')
            .skip(1)
            .filter_map(|part| part.split_once('}').map(|(name, _)| name))
            .collect();
        names.sort_unstable();
        names.dedup();
        names
    }

    #[test]
    fn every_phrase_is_translated_with_the_same_values() {
        // The same phrase may stand in several files, but always with the same words.
        for (english, korean) in KOREAN
            .into_iter()
            .flat_map(|text| serde_json::from_str::<HashMap<String, String>>(text).unwrap())
        {
            assert_eq!(CATALOG[&english], korean, "{english}");
        }
        for (english, korean) in CATALOG.iter() {
            assert!(!korean.trim().is_empty(), "{english}");
            assert_eq!(names(english), names(korean), "{english}");
        }
    }

    #[test]
    fn the_server_tells_what_it_speaks() {
        let file = std::env::temp_dir().join(format!("muselens-language-{}", std::process::id()));
        assert_eq!(told_in(&file), None);
        for language in Language::ALL {
            tell_in(&file, language);
            assert_eq!(told_in(&file), Some(language));
        }
        std::fs::remove_file(file).unwrap();
    }

    #[test]
    fn a_phrase_takes_its_values_and_its_number() {
        speak(Language::English);
        assert_eq!(say!("Paused"), "Paused");
        let photos = |count: u32| {
            say!(
                "{count} photo of {who}|{count} photos of {who}",
                count = count,
                who = "{count}"
            )
        };
        assert_eq!(photos(1), "1 photo of {count}");
        assert_eq!(photos(0), "0 photos of {count}");
        assert_eq!(say!("{left} of {count}", count = 2), "{left} of 2");
        assert_eq!(say!("{ops} units | sh", ops = "x"), "x units | sh");
        speak(Language::Korean);
        assert_eq!(say!("Paused"), "일시정지");
        assert_eq!(say!("Nobody translated this"), "Nobody translated this");
        assert_eq!(Language::named("ko"), Some(Language::Korean));
        assert_eq!(Language::named("fr"), None);
    }
}
