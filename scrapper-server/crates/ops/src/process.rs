//! Bounded subprocess execution. Child diagnostics never become operator output.

use std::{
    ffi::{OsStr, OsString},
    process::Stdio,
    time::Duration,
};

use scrapper_core::{Error, Result};
use tokio::{io::AsyncReadExt, process::Command};

const MAX_OUTPUT: u64 = 8 * 1024 * 1024;

pub async fn capture(
    program: &OsStr,
    arguments: &[OsString],
    timeout: Duration,
) -> Result<Vec<u8>> {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    // Compose reads the validated literal environment file; inherited settings must not override it.
    for (key, _) in std::env::vars_os() {
        if key
            .to_str()
            .is_some_and(|key| key.starts_with("SCRAPPER_") || key.starts_with("COMPOSE_"))
        {
            command.env_remove(key);
        }
    }
    let mut child = command
        .spawn()
        .map_err(|_| Error::unavailable("An operator command could not be started."))?;
    let stdout = child
        .stdout
        .take()
        .ok_or_else(|| Error::internal("The operator command output channel is unavailable."))?;
    let task = async {
        let mut output = Vec::new();
        stdout
            .take(MAX_OUTPUT + 1)
            .read_to_end(&mut output)
            .await
            .map_err(|_| Error::unavailable("An operator command output could not be read."))?;
        if output.len() as u64 > MAX_OUTPUT {
            let _ = child.kill().await;
            return Err(Error::unavailable(
                "An operator command exceeded its output bound.",
            ));
        }
        let status = child
            .wait()
            .await
            .map_err(|_| Error::unavailable("An operator command could not be observed."))?;
        if !status.success() {
            return Err(Error::unavailable("An operator command failed."));
        }
        Ok(output)
    };
    tokio::time::timeout(timeout, task)
        .await
        .map_err(|_| Error::unavailable("An operator command exceeded its time bound."))?
}

pub fn arguments(values: &[&str]) -> Vec<OsString> {
    values.iter().map(OsString::from).collect()
}

pub async fn docker(arguments: &[OsString], timeout: Duration) -> Result<Vec<u8>> {
    capture(OsStr::new("docker"), arguments, timeout).await
}
