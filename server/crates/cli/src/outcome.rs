//! How a command ends and how it tells what it found.
use serde_json::{Value, json};
use std::{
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
    pub fn unexpected(message: impl Into<String>) -> Self {
        Self::new(Exit::Refused, "unexpected_answer", message)
    }
    pub fn with(mut self, facts: Value) -> Self {
        self.facts = facts;
        self
    }
}

/// Stop before something that cannot be taken back, unless it was agreed to with `--yes`.
pub fn agreed(yes: bool, what: impl Into<String>, facts: Value) -> Done {
    if yes {
        return Ok(());
    }
    let message = format!(
        "{} 아직 아무것도 바꾸지 않았습니다. 이대로 하려면 --yes를 붙이세요.",
        what.into()
    );
    Err(Failure::new(Exit::Owner, "confirmation_needed", message).with(facts))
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
    pub(crate) fn as_json(&self, json: bool) {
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
    pub(crate) fn fail(&self, failure: &Failure) {
        if self.json() {
            self.line(
                &json!({"error": {"code": failure.code, "message": failure.message,
                    "facts": failure.facts}})
                .to_string(),
            );
        } else {
            if !failure.facts.is_null() {
                self.line(&crate::show::facts(&failure.facts));
            }
            eprintln!("{} ({})", failure.message, failure.code);
        }
    }
}
