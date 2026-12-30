//! One way to answer, to end and to name commands, for every program of MuseLens that has
//! some. COMMANDS.md tells the rules in words; `rules::broken` finds what does not keep them.
pub mod help;
pub mod outcome;
pub mod person;
pub mod rules;
pub mod words;

use muselens_language::Language;
use std::ffi::OsString;

/// The language of one command. `Speech::hear` has to come before anything is said.
#[derive(Debug, clap::Args)]
pub struct Speech {
    /// Language of the answers and the help. When left out, that of MUSELENS_LANGUAGE, or of
    /// the server or the app on this computer
    #[arg(long, global = true, value_name = "language", value_parser = ["en", "ko"])]
    pub language: Option<String>,
}
impl Speech {
    /// Speaks as what was written asks for, also when the rest of it is wrong. A name that is no
    /// language is refused with the other options. `chosen` is asked when neither the command nor
    /// the environment says anything.
    pub fn hear(written: &[OsString], chosen: impl FnOnce() -> Option<Language>) {
        if let Some(language) = Self::named(written)
            .or_else(muselens_language::asked)
            .or_else(chosen)
        {
            muselens_language::speak(language);
        }
    }
    /// The last one counts, as with every option.
    fn named(written: &[OsString]) -> Option<Language> {
        let mut found = None;
        let mut words = written.iter().take_while(|word| *word != "--");
        while let Some(word) = words.next().map(|word| word.to_string_lossy()) {
            let name = match word.strip_prefix("--language") {
                Some("") => words.next().map(|name| name.to_string_lossy().into_owned()),
                Some(rest) => rest.strip_prefix('=').map(str::to_owned),
                None => None,
            };
            if let Some(language) = name.as_deref().and_then(Language::named) {
                found = Some(language);
            }
        }
        found
    }
}

/// To wait for the end of what a command begins.
#[derive(Debug, clap::Args)]
pub struct Wait {
    /// Wait until it has ended
    #[arg(long)]
    pub wait: bool,
    /// Longest time to wait with --wait, in seconds
    #[arg(
        long,
        value_name = "seconds",
        default_value_t = 3600,
        requires = "wait"
    )]
    pub timeout: u64,
}

impl Wait {
    /// How long to wait. Nothing at all when it was not asked for.
    pub fn time(&self) -> std::time::Duration {
        std::time::Duration::from_secs(if self.wait { self.timeout } else { 0 })
    }
}

/// How much of a long list to show.
#[derive(Debug, Clone, Copy, clap::Args)]
pub struct Pages {
    /// How many pages. 0 for all
    #[arg(long, default_value_t = 1)]
    pub pages: u32,
}

impl Pages {
    /// The pages to ask for. A list also ends where the server has no more.
    pub fn each(self) -> std::ops::Range<u32> {
        0..if self.pages == 0 {
            u32::MAX
        } else {
            self.pages
        }
    }
}

/// The owner's word for what cannot be taken back. See `outcome::agreed`.
#[derive(Debug, Clone, Copy, clap::Args)]
pub struct Consent {
    /// Really do it. Without this it only tells what would change and changes nothing
    #[arg(long)]
    pub yes: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_command_line_names_the_language_wherever_it_stands() {
        let named = |line: &str| {
            let words: Vec<OsString> = line.split(' ').map(Into::into).collect();
            Speech::named(&words)
        };
        for (line, expected) in [
            ("muselens app status", None),
            ("muselens --language en app status", Some(Language::English)),
            ("muselens app status --language=ko", Some(Language::Korean)),
            (
                "muselens --language en app --language ko",
                Some(Language::Korean),
            ),
            ("muselens --language fr", None),
            ("muselens app -- --language en", None),
            ("muselens --language", None),
        ] {
            assert_eq!(named(line), expected, "{line}");
        }
    }
}
