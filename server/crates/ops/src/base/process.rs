//! Bounded subprocess execution. Child diagnostics never become operator output.

use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::{ErrorKind, Read, Write},
    os::fd::OwnedFd,
    process::Stdio,
    time::Duration,
};

use muselens_core::{Error, Result};
use tokio::{
    io::AsyncReadExt,
    process::{Child, Command},
};

const MAX_OUTPUT: u64 = 8 * 1024 * 1024;

fn quiet(program: &OsStr, arguments: &[OsString]) -> Command {
    let mut command = Command::new(program);
    command
        .args(arguments)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .kill_on_drop(true);
    // Compose reads the validated literal environment file; inherited settings must not override it.
    for (key, _) in std::env::vars_os() {
        if key
            .to_str()
            .is_some_and(|key| key.starts_with("MUSELENS_") || key.starts_with("COMPOSE_"))
        {
            command.env_remove(key);
        }
    }
    command
}
fn started(mut command: Command) -> Result<Child> {
    command
        .spawn()
        .map_err(|_| Error::unavailable("An operator command could not be started."))
}

pub async fn capture(
    program: &OsStr,
    arguments: &[OsString],
    timeout: Duration,
) -> Result<Vec<u8>> {
    let mut command = quiet(program, arguments);
    command.stdout(Stdio::piped());
    let mut child = started(command)?;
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

/// Hands `take` what the command writes, however much it is. It counts only when the command
/// ended well too. The container of a `run` ends with it, here and in `docker_in`.
pub async fn docker_out(
    arguments: &[OsString],
    timeout: Duration,
    take: impl FnOnce(File) -> Result<()> + Send + 'static,
) -> Result<()> {
    let (name, arguments) = named(arguments);
    let mut command = quiet(OsStr::new("docker"), &arguments);
    command.stdout(Stdio::piped());
    let mut child = started(command)?;
    let written = child
        .stdout
        .take()
        .and_then(|pipe| pipe.into_owned_fd().ok());
    ended(name.as_deref(), piped(child, written, timeout, take).await).await
}

/// Gives the command `from` to read. All of `from` is read, also when the command has enough
/// of it before: an error in it is one of this call.
pub async fn docker_in(
    arguments: &[OsString],
    timeout: Duration,
    mut from: Box<dyn Read + Send>,
) -> Result<()> {
    let (name, arguments) = named(arguments);
    let mut command = quiet(OsStr::new("docker"), &arguments);
    command.stdin(Stdio::piped());
    let mut child = started(command)?;
    let read = child
        .stdin
        .take()
        .and_then(|pipe| pipe.into_owned_fd().ok());
    let done = piped(child, read, timeout, move |pipe| {
        let mut pipe = Some(pipe);
        let mut part = vec![0; 64 * 1024];
        loop {
            let count = match from.read(&mut part) {
                Ok(0) => return Ok(()),
                Ok(count) => count,
                Err(error) if error.kind() == ErrorKind::Interrupted => continue,
                Err(_) => {
                    return Err(Error::conflict("The backup is damaged or cannot be read."));
                }
            };
            // The exit of the command tells whether it had enough.
            if pipe
                .as_mut()
                .is_some_and(|pipe| pipe.write_all(&part[..count]).is_err())
            {
                pipe = None;
            }
        }
    })
    .await;
    ended(name.as_deref(), done).await
}

/// Gives the container of a `run` a name, to end it by. That of an `exec` has an owner.
fn named(arguments: &[OsString]) -> (Option<String>, Vec<OsString>) {
    if arguments.first().is_none_or(|first| first != "run") {
        return (None, arguments.to_vec());
    }
    let name = format!("muselens-ops-{}", uuid::Uuid::new_v4());
    let mut arguments = arguments.to_vec();
    arguments.splice(1..1, ["--name".into(), OsString::from(&name)]);
    (Some(name), arguments)
}
/// Ending the command does not end its container, which would go on and hold its locks in the
/// database.
async fn ended(name: Option<&str>, done: Result<()>) -> Result<()> {
    if let (Some(name), Err(_)) = (name, &done) {
        let remove = self::arguments(&["rm", "--force", "--volumes", name]);
        let _ = docker(&remove, Duration::from_secs(60)).await;
    }
    done
}

async fn piped(
    mut child: Child,
    pipe: Option<OwnedFd>,
    timeout: Duration,
    work: impl FnOnce(File) -> Result<()> + Send + 'static,
) -> Result<()> {
    let pipe = pipe
        .map(File::from)
        .ok_or_else(|| Error::internal("The operator command channel is unavailable."))?;
    let work = tokio::task::spawn_blocking(move || work(pipe));
    let both = async {
        work.await
            .map_err(|_| Error::internal("An operator command could not be served."))??;
        let status = child
            .wait()
            .await
            .map_err(|_| Error::unavailable("An operator command could not be observed."))?;
        if status.success() {
            Ok(())
        } else {
            Err(Error::unavailable("An operator command failed."))
        }
    };
    // Without an answer in time the command is ended, and with it the pipe.
    tokio::time::timeout(timeout, both)
        .await
        .map_err(|_| Error::unavailable("An operator command exceeded its time bound."))?
}
