//! Starting the app without its window, and ending it.
use super::{channel, watch};
use crate::outcome::{Done, Exit, Failure, Out};
use muselens_core::computers::app_folder::refused;
use muselens_language::say;
use serde_json::{Value, json};
use std::{
    path::{Path, PathBuf},
    process::{Command, Stdio},
    time::Duration,
};
use tokio::time::Instant;

#[derive(clap::Args)]
pub(super) struct Start {
    /// Also open the window
    #[arg(long)]
    window: bool,
    /// Program to start. When left out, the app that this command belongs to
    #[arg(long, env = "MUSELENS_APP", hide_env_values = true)]
    program: Option<PathBuf>,
    /// Seconds to wait until it runs
    #[arg(long, value_name = "seconds", default_value_t = 60)]
    timeout: u64,
    /// More words for the program
    #[arg(last = true)]
    more: Vec<String>,
}

/// The app that this program was installed with.
fn own() -> Option<PathBuf> {
    let here = std::env::current_exe().ok()?.canonicalize().ok()?;
    let helpers = here.parent()?;
    if cfg!(target_os = "macos") {
        // MuseLens.app/Contents/Helpers/muselens
        let bundle = helpers.parent()?.parent()?;
        (bundle.extension()? == "app").then(|| bundle.to_owned())
    } else {
        // resources/helpers/muselens.exe
        let program = helpers.parent()?.parent()?.join("MuseLens.exe");
        program.is_file().then_some(program)
    }
}

fn command(program: &Path, words: &[String]) -> Command {
    // A bundle is opened by the system, so it runs as when the owner opens it.
    if program.extension().is_some_and(|kind| kind == "app") {
        let mut command = Command::new("/usr/bin/open");
        command.arg("-g").arg(program).arg("--args").args(words);
        return command;
    }
    let mut command = Command::new(program);
    command.args(words);
    // It outlives this program and its terminal.
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(&mut command, 0x0000_0008);
    command
}

/// Windows hands every open output on to a new program. The app would keep that of this
/// program open, and whoever reads it would wait until the app ends.
#[cfg(windows)]
#[expect(unsafe_code, reason = "the standard library has no way to say this")]
fn keep_own_output() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{HANDLE_FLAG_INHERIT, SetHandleInformation};
    let handles = [
        std::io::stdin().as_raw_handle(),
        std::io::stdout().as_raw_handle(),
        std::io::stderr().as_raw_handle(),
    ];
    for handle in handles {
        // SAFETY: these stay open as long as the program, and a missing one is only refused.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT, 0) };
    }
}
#[cfg(not(windows))]
fn keep_own_output() {}

/// How long a running app may take before it counts as one that does not answer.
const PATIENCE: Duration = Duration::from_secs(5);

/// The app of an installed copy, which keeps its data in one place whatever it is told.
fn installed(program: &Path) -> bool {
    program.ancestors().any(|part| {
        part.join("Contents")
            .join("Helpers")
            .join("muselens")
            .is_file()
            || part
                .join("resources")
                .join("helpers")
                .join("muselens.exe")
                .is_file()
    })
}

/// `now` tells the folder again, as the app may move it while it starts.
pub(super) async fn start(
    folder: &Path,
    now: impl Fn() -> Option<PathBuf>,
    options: Start,
    out: &Out,
) -> Done {
    let running = async || {
        let folder = now().unwrap_or_else(|| folder.to_owned());
        channel::ask(&folder, json!({"ask": "view"})).await
    };
    let tell = |answer: &Value, started: bool| {
        let facts = json!({"started": started, "version": answer["view"]["version"]});
        out.tell(&facts, || {
            let words = if started {
                say!("The app was started.")
            } else {
                say!("It is running already.")
            };
            words.into()
        });
    };
    // An app that is only slow would be ended by force when another copy of it starts.
    let answer = tokio::time::timeout(PATIENCE, running())
        .await
        .map_err(|_| {
            Failure::new(
                Exit::Away,
                "not_answering",
                say!("The app is running but does not answer. To not cut off its work, it was not started again. Try again in a while."),
            )
        })?;
    if let Ok(answer) = answer {
        if options.window {
            channel::ask(folder, json!({"ask": "open"})).await?;
        }
        tell(&answer, false);
        return Ok(());
    }
    let program = options.program.or_else(own).ok_or_else(|| {
        Failure::usage(say!(
            "The app was not found. Write where it is with --program."
        ))
    })?;
    if installed(&program) && super::usual().is_some_and(|usual| usual != folder) {
        return Err(Failure::usage(say!(
            "The installed app always uses its own data folder and cannot start with another one. Start it without --data and MUSELENS_APP_DATA."
        )));
    }
    // The app would say it only to who sits at this computer.
    if let Some(why) = refused(folder) {
        let said = why.words();
        let can = said.here().unwrap_or_default();
        let message = format!("{}. {} {can}", said.title, said.doing);
        return Err(
            Failure::new(Exit::Refused, why.name(), message).with(json!({"folder": folder}))
        );
    }
    let mut words = options.more;
    if !options.window {
        words.push("--hidden".into());
    }
    keep_own_output();
    let mut child = command(&program, &words)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|error| {
            Failure::usage(say!(
                "The app could not be started: {why}",
                why = crate::shared::show::why(&error)
            ))
        })?;
    let end = Instant::now() + Duration::from_secs(options.timeout);
    while Instant::now() < end {
        if let Ok(answer) = running().await {
            // It first looks for its server. When that takes long, it still was started.
            let known =
                |view: &Value| (view["engine"]["connection"] != "checking").then_some(Ok(()));
            let folder = now().unwrap_or_else(|| folder.to_owned());
            let _ = watch::until(&folder, 20, known).await;
            if options.window {
                // It starts minimized unless its settings say otherwise.
                channel::ask(&folder, json!({"ask": "open"})).await?;
            }
            tell(&answer, true);
            return Ok(());
        }
        if child
            .try_wait()
            .is_ok_and(|ended| ended.is_some_and(|status| !status.success()))
        {
            return Err(Failure::away(say!(
                "The app ended while it started. muselens app logs shows why."
            )));
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    Err(Failure::new(
        Exit::Late,
        "not_started",
        say!(
            "The app did not start in time. Open it with its window and see whether it asks something."
        ),
    ))
}

/// Ends the app and waits until it is gone. It stops running work safely first.
pub(super) async fn quit(folder: &Path, out: &Out) -> Done {
    let ended = async {
        let mut answers = channel::open(folder, json!({"ask": "quit"})).await?;
        while answers.next().await?.is_some() {}
        Ok(())
    };
    tokio::time::timeout(Duration::from_secs(120), ended)
        .await
        .map_err(|_| {
            Failure::new(
                Exit::Late,
                "still_closing",
                say!("The app is still finishing its work."),
            )
        })??;
    out.tell(&json!({"ended": true}), || {
        say!("The app has ended.").into()
    });
    Ok(())
}
