//! `muselens-ops recovery-key`: what it does and says.
use super::*;
use sealing::Keys;
use serde_json::{Value, json};

#[derive(clap::Args)]
pub struct RecoveryKey {
    /// 열쇠를 화면에 보이기. 없으면 처음 하나를 만듭니다. 비밀번호 관리 앱에 저장하세요
    #[arg(long, group = "key")]
    show: bool,
    /// 저장한 열쇠의 마지막 여섯 글자. 맞으면 다음 백업부터 잠급니다
    #[arg(long, group = "key", value_name = "여섯 글자")]
    saved: Option<String>,
    /// 새 열쇠로 바꾸기. 저장했다고 확인할 때까지는 전의 열쇠로 잠급니다. 옛 백업은 전의
    /// 열쇠로 계속 열리니 그것도 버리지 마세요
    #[arg(long, group = "key")]
    new: bool,
    /// 다른 곳에 저장해 둔 열쇠를 이 서버에 넣기. 그 열쇠가 든 파일. -면 표준 입력에서 한 줄을
    /// 읽습니다
    #[arg(long, group = "key", value_name = "파일")]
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
