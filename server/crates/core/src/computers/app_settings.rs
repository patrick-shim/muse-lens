//! The settings of the apps: every one of them with its values, its default and when a change
//! begins to count. The screens and the commands get the same list from the contract
//! generator, so a setting is added here and nowhere else.
//!
//! The value for one computer comes before the value for all of them, and that one before the
//! default. The library keeps every change with its number, its time and who made it.
//! Passwords and keys are no settings and never come here.
mod captions;

use captions::model;
pub use captions::{CaptionComputers, here};

use crate::{
    Result,
    contracts::app_settings::{
        AppSettingChange, AppSettingFrom, AppSettingValue, AppSettings, AppSettingsChange,
        ComputerSettings, SettingsOfComputers,
    },
};
use muselens_language::{DEFAULT, Language, phrase};
use serde_json::{Value, json};
use std::collections::BTreeMap;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Switch,
    Words(&'static [&'static str]),
    /// Minutes, and 0 for never.
    Minutes(&'static [i64]),
    Megabytes(&'static [i64]),
    /// Hours, and never fewer than the least of them.
    Hours(&'static [i64]),
    /// An address of the computer itself, so that photos never leave it by this.
    OwnAddress,
    /// The name of a model of Ollama.
    Model,
    CaptionComputers,
}

/// When a change begins to count, also in the middle of a collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Applies {
    AtOnce,
    NextStart,
    NextJob,
}
impl Applies {
    pub fn name(self) -> &'static str {
        match self {
            Self::AtOnce => "at_once",
            Self::NextStart => "next_start",
            Self::NextJob => "next_job",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Default {
    Switch(bool),
    Word(&'static str),
    Number(i64),
    CaptionComputers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AppSetting {
    pub name: &'static str,
    pub kind: Kind,
    default: Default,
    words: &'static str,
    pub applies: Applies,
}

/// The setting that chooses the language.
pub const LANGUAGE: &str = "language";

/// Where Ollama listens on the computer it runs on, unless its owner changed that.
pub const OWN_OLLAMA: &str = "http://127.0.0.1:11434";

pub const APP_SETTINGS: &[AppSetting] = &[
    // The value for all computers is also the language of the server.
    AppSetting {
        name: LANGUAGE,
        kind: Kind::Words(&[Language::English.name(), Language::Korean.name()]),
        default: Default::Word(DEFAULT.name()),
        words: "Language",
        applies: Applies::AtOnce,
    },
    AppSetting {
        name: "theme",
        kind: Kind::Words(&["system", "light", "dark"]),
        default: Default::Word("system"),
        words: "Appearance",
        applies: Applies::AtOnce,
    },
    AppSetting {
        name: "ticker",
        kind: Kind::Switch,
        default: Default::Switch(true),
        words: "Show the ticker below the menu",
        applies: Applies::AtOnce,
    },
    AppSetting {
        name: "notify",
        kind: Kind::Switch,
        default: Default::Switch(true),
        words: "Notify me when collecting is done",
        applies: Applies::AtOnce,
    },
    AppSetting {
        name: "auto_minimize",
        kind: Kind::Minutes(&[0, 1, 3, 5]),
        default: Default::Number(1),
        words: "Minimize the window when it is not used",
        applies: Applies::AtOnce,
    },
    AppSetting {
        name: "start_minimized",
        kind: Kind::Switch,
        default: Default::Switch(true),
        words: "Start minimized",
        applies: Applies::NextStart,
    },
    AppSetting {
        name: "auto_resume",
        kind: Kind::Switch,
        default: Default::Switch(true),
        words: "Continue collecting when the app starts",
        applies: Applies::NextStart,
    },
    AppSetting {
        name: "detailed_tracing",
        kind: Kind::Switch,
        default: Default::Switch(false),
        words: "Keep detailed logs",
        applies: Applies::NextJob,
    },
    AppSetting {
        name: "send_logs",
        kind: Kind::Switch,
        default: Default::Switch(true),
        words: "Send logs to the server",
        applies: Applies::AtOnce,
    },
    AppSetting {
        name: "log_level",
        kind: Kind::Words(&["debug", "info", "warn", "error"]),
        default: Default::Word("info"),
        words: "Level of the logs sent to the server",
        applies: Applies::AtOnce,
    },
    AppSetting {
        name: "log_keep_mb",
        kind: Kind::Megabytes(&[10, 20, 50, 100]),
        default: Default::Number(20),
        words: "Size of the logs kept while the server is away (MB)",
        applies: Applies::AtOnce,
    },
    AppSetting {
        name: "caption_computers",
        kind: Kind::CaptionComputers,
        default: Default::CaptionComputers,
        words: "Computers that write captions",
        applies: Applies::AtOnce,
    },
    AppSetting {
        name: "ollama_address",
        kind: Kind::OwnAddress,
        default: Default::Word(OWN_OLLAMA),
        words: "Address of Ollama on this computer when captions are first turned on",
        applies: Applies::AtOnce,
    },
    // The model that wrote the best captions in our own comparison.
    AppSetting {
        name: "caption_model",
        kind: Kind::Model,
        default: Default::Word("qwen4:35b-a3b"),
        words: "Model suggested when captions are first turned on",
        applies: Applies::AtOnce,
    },
    // It protects the account, so it is on no screen and can only be made longer.
    AppSetting {
        name: "limit_rest_hours",
        kind: Kind::Hours(&[8, 12, 16, 24]),
        default: Default::Number(8),
        words: "Hours of rest when Instagram refuses requests. The next refusals in a row double and triple it",
        applies: Applies::AtOnce,
    },
];

impl AppSetting {
    pub fn named(name: &str) -> Option<&'static Self> {
        APP_SETTINGS.iter().find(|setting| setting.name == name)
    }
    /// What it is called.
    pub fn words(&self) -> &'static str {
        phrase(self.words)
    }
    pub fn default(&self) -> Value {
        match self.default {
            Default::Switch(on) => json!(on),
            Default::Word(word) => json!(word),
            Default::Number(number) => json!(number),
            Default::CaptionComputers => json!(CaptionComputers::default()),
        }
    }
    pub fn accepts(&self, value: &Value) -> bool {
        match self.kind {
            Kind::Switch => value.is_boolean(),
            Kind::Words(words) => value.as_str().is_some_and(|word| words.contains(&word)),
            Kind::Minutes(numbers) | Kind::Megabytes(numbers) | Kind::Hours(numbers) => {
                value.as_i64().is_some_and(|one| numbers.contains(&one))
            }
            Kind::OwnAddress => value.as_str().is_some_and(here),
            Kind::Model => value.as_str().is_some_and(model),
            Kind::CaptionComputers => CaptionComputers::good(value),
        }
    }
}

/// What is set in one place: a value for each name. A setting without one follows the next
/// place.
pub type Set = BTreeMap<String, Value>;

/// Every setting as a computer has it. A stored value that this server does not take, as after
/// the way back to an earlier one, counts as none.
pub fn effective(all: &Set, computer: &Set) -> BTreeMap<String, AppSettingValue> {
    let settings = APP_SETTINGS.iter().map(|setting| {
        let set = |place: &Set| {
            place
                .get(setting.name)
                .filter(|value| setting.accepts(value))
                .cloned()
        };
        let (value, from) = if let Some(value) = set(computer) {
            (value, AppSettingFrom::Computer)
        } else if let Some(value) = set(all) {
            (value, AppSettingFrom::All)
        } else {
            (setting.default(), AppSettingFrom::Default)
        };
        (setting.name.to_owned(), AppSettingValue { value, from })
    });
    settings.collect()
}

/// The wishes that this server takes, and the names of the others. A later app may know a
/// setting or a value that this server does not, and keeps it until the server does.
pub fn sorted<W>(
    wishes: &BTreeMap<String, W>,
    value: impl Fn(&W) -> Option<&Value>,
) -> (Vec<(&str, &W)>, Vec<String>) {
    let mut taken = Vec::new();
    let mut refused = Vec::new();
    for (name, wish) in wishes {
        let known = AppSetting::named(name)
            .is_some_and(|setting| value(wish).is_none_or(|value| setting.accepts(value)));
        if known {
            taken.push((name.as_str(), wish));
        } else {
            refused.push(name.clone());
        }
    }
    (taken, refused)
}

/// The language that somebody chose for all computers. The server speaks it, too.
pub fn language(all: &BTreeMap<String, AppSettingValue>) -> Option<Language> {
    let held = all.get(LANGUAGE)?;
    let chosen = held.from != AppSettingFrom::Default;
    chosen
        .then(|| held.value.as_str().and_then(Language::named))
        .flatten()
}

/// Where a setting is set.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place {
    All,
    Computer(Uuid),
}
impl From<Option<Uuid>> for Place {
    fn from(computer: Option<Uuid>) -> Self {
        computer.map_or(Self::All, Self::Computer)
    }
}

#[async_trait::async_trait]
pub trait AppSettingsStore: Send + Sync {
    async fn of(&self, computer: Uuid) -> Result<AppSettings>;
    /// What arrives last counts. The answer is what then holds for this computer.
    async fn sent(&self, computer: Uuid, change: &AppSettingsChange) -> Result<AppSettings>;
    async fn overview(&self) -> Result<SettingsOfComputers>;
    /// Sets a value for all computers, unless somebody ever set one there, also when it was
    /// left to the default later.
    async fn settle(&self, name: &str, value: &Value, actor: &str) -> Result<()>;
    /// Refused as a whole when one of the wishes is not good. The same request counts once.
    async fn set(
        &self,
        place: Place,
        wishes: &BTreeMap<String, Option<Value>>,
        request: Uuid,
        actor: &str,
    ) -> Result<SettingsOfComputers>;
    /// The changes of one setting in one place, newest first.
    async fn history(&self, place: Place, name: &str) -> Result<Vec<AppSettingChange>>;
}

/// The computers with what is set for them, for the administrator.
pub fn overview(all: Set, computers: Vec<(Uuid, String, bool, Set)>) -> SettingsOfComputers {
    let computers = computers
        .into_iter()
        .map(|(id, name, connected, set)| ComputerSettings {
            id,
            name,
            connected,
            settings: effective(&all, &set),
        })
        .collect();
    SettingsOfComputers {
        all: effective(&all, &Set::new()),
        computers,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn set(values: &[(&str, Value)]) -> Set {
        values
            .iter()
            .map(|(name, value)| ((*name).to_owned(), value.clone()))
            .collect()
    }

    #[test]
    fn every_setting_takes_its_default_and_has_a_name_of_its_own() {
        for (at, setting) in APP_SETTINGS.iter().enumerate() {
            assert!(setting.accepts(&setting.default()), "{}", setting.name);
            assert!(!setting.accepts(&Value::Null) && !setting.accepts(&json!("no such one")));
            assert_eq!(
                APP_SETTINGS.iter().position(|one| one.name == setting.name),
                Some(at)
            );
            assert!(!setting.name.contains('/') && !setting.words.is_empty());
        }
    }

    #[test]
    fn what_protects_the_account_and_the_photos_cannot_be_set_lower() {
        let takes = |name: &str, value: Value| AppSetting::named(name).unwrap().accepts(&value);
        for hours in [json!(0), json!(1), json!(7), json!("8")] {
            assert!(!takes("limit_rest_hours", hours));
        }
        assert!(takes("limit_rest_hours", json!(24)));
        assert!(takes("ollama_address", json!("http://127.0.0.1:12000")));
        for away in [
            "http://192.168.0.10:11434",
            "https://example.com",
            "http://127.0.0.1:11434/",
            "http://127.0.0.1:11434/api",
        ] {
            assert!(!takes("ollama_address", json!(away)), "{away}");
        }
        assert!(takes("caption_model", json!("other/model:8b")));
        assert!(!takes("caption_model", json!("model:cloud")));
    }

    #[test]
    fn the_computer_comes_before_all_and_all_before_the_default() {
        let all = set(&[("theme", json!("dark")), ("ticker", json!(false))]);
        let one = set(&[("theme", json!("light")), ("auto_minimize", json!(5))]);
        let found = effective(&all, &one);
        let of = |name: &str| (found[name].value.clone(), found[name].from);
        assert_eq!(of("theme"), (json!("light"), AppSettingFrom::Computer));
        assert_eq!(of("ticker"), (json!(false), AppSettingFrom::All));
        assert_eq!(of("auto_minimize"), (json!(5), AppSettingFrom::Computer));
        assert_eq!(of("notify"), (json!(true), AppSettingFrom::Default));
        assert_eq!(found.len(), APP_SETTINGS.len());
    }

    #[test]
    fn the_server_speaks_what_was_chosen_for_all_computers() {
        let spoken = |all: Set| language(&effective(&all, &Set::new()));
        assert_eq!(spoken(Set::new()), None);
        assert_eq!(spoken(set(&[("language", json!("fr"))])), None);
        for each in Language::ALL {
            let all = set(&[("language", json!(each.name()))]);
            assert_eq!(spoken(all), Some(each));
        }
    }

    #[test]
    fn a_stored_value_that_is_not_good_here_counts_as_none() {
        let all = set(&[("auto_minimize", json!(3)), ("later", json!(1))]);
        let one = set(&[("auto_minimize", json!(10)), ("theme", json!("sepia"))]);
        let found = effective(&all, &one);
        assert_eq!(found["auto_minimize"].value, json!(3));
        assert_eq!(found["theme"].from, AppSettingFrom::Default);
        assert!(!found.contains_key("later"));
    }

    #[test]
    fn what_this_server_does_not_know_is_named_and_the_rest_is_taken() {
        let wishes = BTreeMap::from([
            ("theme".to_owned(), Some(json!("dark"))),
            ("ticker".to_owned(), None),
            ("later".to_owned(), Some(json!(1))),
            ("auto_minimize".to_owned(), Some(json!(10))),
        ]);
        let (taken, refused) = sorted(&wishes, Option::as_ref);
        assert_eq!(taken, [("theme", &Some(json!("dark"))), ("ticker", &None)]);
        assert_eq!(refused, ["auto_minimize", "later"]);
    }
}
