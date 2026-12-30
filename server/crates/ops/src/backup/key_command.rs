//! `muselens-ops recovery-key`: what it does and says.
use super::*;
use sealing::Keys;
use serde_json::{Value, json};

#[derive(clap::Args)]
pub struct RecoveryKey {
    /// Show the key on the screen. If there is none, the first one is made. Keep it in a
    /// password manager
    #[arg(long, group = "key")]
    show: bool,
    /// The last six characters of the key that you kept. If they are right, backups are
    /// locked from the next one on
    #[arg(long, group = "key", value_name = "six characters")]
    saved: Option<String>,
    /// Change to a new key. Until you confirm that you kept it, the earlier key goes on
    /// locking. Old backups still open with the earlier key, so do not throw that away either
    #[arg(long, group = "key")]
    new: bool,
    /// Give this server a key that you kept elsewhere. The file with that key. - reads one
    /// line from the standard input
    #[arg(long, group = "key", value_name = "file")]
    enter_file: Option<PathBuf>,
}

impl RecoveryKey {
    /// Gives the facts and the line that tells them. `read` reads a secret from a file.
    pub fn run(
        self,
        settings: &DeploymentSettings,
        read: impl FnOnce(&Path) -> Result<String>,
    ) -> Result<(Value, String)> {
        let mut keys = Keys::of(settings)?;
        if self.show || self.new {
            if self.new || keys.shown().is_none() {
                keys.make()?;
            }
            return Ok(shown(&keys));
        }
        if let Some(end) = self.saved {
            keys.saved(&end)?;
        } else if let Some(file) = self.enter_file {
            keys.enter(&read(&file)?)?;
        }
        state(&keys)
    }
}

/// Whether the next backup is locked. Keys that cannot be read are told by the backup itself.
pub fn is_locking(settings: &DeploymentSettings) -> bool {
    Keys::of(settings).is_ok_and(|keys| keys.state().locked_to.is_some())
}

fn shown(keys: &Keys) -> (Value, String) {
    let key = keys.shown().unwrap_or_default();
    let waits = keys.state().waits;
    let next = if waits {
        "\nKeep it in a password manager, then: muselens-ops recovery-key --saved LAST-SIX-CHARACTERS\nIf this server and the key are both lost, nobody can open the locked backups."
    } else {
        "\nIf this server and the key are both lost, nobody can open the locked backups."
    };
    (
        json!({"result": "recovery-key", "key": key, "waits": waits}),
        format!("recovery-key {key}{next}"),
    )
}

fn state(keys: &Keys) -> Result<(Value, String)> {
    let state = keys.state();
    let locks = match (&state.locked_to, state.waits) {
        (Some(key), false) => format!(
            "backups are locked to {key}. If this server and the key are both lost, nobody can open them"
        ),
        (Some(key), true) => format!("backups are locked to {key}, a new key waits for --saved"),
        (None, true) => "backups are not locked, the key waits for --saved".into(),
        (None, false) => "backups are not locked, begin with --show".into(),
    };
    let mut facts =
        serde_json::to_value(&state).map_err(|_| Error::internal("Encoding failed."))?;
    facts["result"] = "recovery-key-state".into();
    Ok((facts, format!("recovery-key-state {locks}")))
}
