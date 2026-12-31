//! How a command ends and how it tells what it found.
use crate::Consent;
use muselens_language::say;
use serde_json::{Value, json};
use std::{
    ffi::OsString,
    io::Write,
    process::ExitCode,
    sync::{Mutex, OnceLock},
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exit {
    Ok = 0,
    /// The server or the app refused, or the work failed.
    Refused = 1,
    /// The command itself is wrong.
    Usage = 2,
    /// The server or the app cannot be reached.
    Away = 3,
    /// Only the owner can go on: `--yes`, a sign-in or a choice in the window.
    Owner = 4,
    /// The time to wait ran out.
    Late = 5,
}

impl From<Exit> for ExitCode {
    fn from(exit: Exit) -> Self {
        Self::from(exit as u8)
    }
}

#[derive(Debug)]
pub struct Failure {
    pub exit: Exit,
    /// Stable name of the reason.
    pub code: String,
    pub message: String,
    /// What is known about it.
    pub facts: Value,
}

pub type Done = Result<(), Failure>;

impl Failure {
    pub fn new(exit: Exit, code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            exit,
            code: code.into(),
            message: message.into(),
            facts: Value::Null,
        }
    }
    pub fn usage(message: impl Into<String>) -> Self {
        Self::new(Exit::Usage, "usage", message)
    }
    pub fn away(message: impl Into<String>) -> Self {
        Self::new(Exit::Away, "not_reachable", message)
    }
    /// It was asked and went away before its answer, so nobody knows whether it did the work.
    pub fn cut_off(message: impl Into<String>) -> Self {
        Self::new(Exit::Away, "cut_off", message)
    }
    /// The server or the app said no, or the work failed. `code` is the stable name of the reason.
    pub fn refused(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self::new(Exit::Refused, code, message)
    }
    pub fn unexpected(message: impl Into<String>) -> Self {
        Self::refused("unexpected_answer", message)
    }
    pub fn with(mut self, facts: Value) -> Self {
        self.facts = facts;
        self
    }
}

/// Stop before something that cannot be taken back, unless it was agreed to with `--yes`.
pub fn agreed(yes: Consent, what: impl Into<String>, facts: Value) -> Done {
    if yes.yes {
        return Ok(());
    }
    let message = say!(
        "{what} Nothing has been changed yet. Add --yes to continue.",
        what = what.into()
    );
    Err(Failure::new(Exit::Owner, "confirmation_needed", message).with(facts))
}

/// Whether JSON was asked for, for a command that could not even be read.
pub fn wants_json(arguments: &[OsString]) -> bool {
    arguments
        .iter()
        .take_while(|word| *word != "--")
        .any(|word| word == "--json")
}

/// What a person can use of the facts. Of a refusal of the server the words above already say the
/// rest, and the name stands behind them.
fn known(facts: &Value) -> String {
    let mut facts = facts.clone();
    if let Some(all) = facts.as_object_mut()
        && all.get("answer").is_some_and(Value::is_object)
    {
        all.remove("status");
        if let Some(answer) = all.get_mut("answer").and_then(Value::as_object_mut) {
            answer.retain(|name, _| !["code", "retryable"].contains(&name.as_str()));
        }
    }
    crate::words::facts(&facts)
}

/// Where the answers go: words for a person, or one JSON object per line for a program.
pub struct Out {
    json: OnceLock<bool>,
    sink: Mutex<Box<dyn Write + Send>>,
}

impl Out {
    pub fn to(sink: Box<dyn Write + Send>) -> Self {
        Self {
            json: OnceLock::new(),
            sink: Mutex::new(sink),
        }
    }
    pub fn as_json(&self, json: bool) {
        let _ = self.json.set(json);
    }
    pub fn json(&self) -> bool {
        self.json.get().copied().unwrap_or(false)
    }
    pub fn tell(&self, facts: &Value, words: impl FnOnce() -> String) {
        let text = if self.json() {
            facts.to_string()
        } else {
            words()
        };
        self.line(&text);
    }
    fn line(&self, text: &str) {
        if let Ok(mut sink) = self.sink.lock() {
            // A reader that has seen enough, such as `head`, is no failure.
            let _ = writeln!(sink, "{}", text.trim_end());
            let _ = sink.flush();
        }
    }
    pub fn fail(&self, failure: &Failure) {
        if self.json() {
            self.line(
                &json!({"error": {"code": failure.code, "message": failure.message,
                    "facts": failure.facts}})
                .to_string(),
            );
        } else {
            let known = known(&failure.facts);
            if !known.is_empty() {
                self.line(&known);
            }
            eprintln!("{} ({})", failure.message, failure.code);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_person_reads_only_what_the_words_do_not_say() {
        let facts = json!({"status": 409, "answer": {"code": "conflict", "retryable": false, "message": "Why"}});
        assert_eq!(known(&facts), "answer.message: Why\n");
        assert_eq!(known(&json!({"status": 3})), "status: 3\n");
        assert_eq!(known(&Value::Null), "");
    }
}
