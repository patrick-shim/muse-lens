//! What the app asks of its updater. Both answer without the private channel of a run.
use muselens_client_engine::{
    app::bootstrap,
    base::error::{Kind, Result},
    server::api::ApiClient,
    upkeep::update::{
        Folder, Found, Install, Installed, Machine, Offer, Patience, install as replace,
        look as fetch,
    },
};
use muselens_core::CLIENT_BUILD;
use muselens_release::{Refused, Target, TrustedKeys};
use serde::Serialize;
use std::{
    ffi::OsString,
    io::{self, Read, Write},
    path::PathBuf,
    thread::sleep,
    time::{Duration, Instant},
};

#[derive(Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
enum Answer<'a> {
    /// This app knows no key, so it takes no updates.
    Off,
    None,
    /// The server has yet to get it ready.
    Coming {
        version: String,
    },
    /// A line of its own before the answer, as a package takes a while.
    Fetching {
        version: &'a str,
    },
    Ready(Offer),
    Failed {
        problem: &'static str,
    },
}

/// `update-look <bootstrap> <folder>` prints one line of JSON, and before it another one when
/// there is something to fetch.
pub fn look(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    let (Some(bootstrap), Some(folder), None) =
        (arguments.next(), arguments.next(), arguments.next())
    else {
        return 1;
    };
    let answer = match TrustedKeys::built_in() {
        Err(Refused::NoKey) => Answer::Off,
        Err(_) => return 1,
        Ok(keys) => match search(bootstrap.into(), Folder(folder.into()), &keys) {
            Ok(Found::Nothing) => Answer::None,
            Ok(Found::Coming(version)) => Answer::Coming { version },
            Ok(Found::Ready(offer)) => Answer::Ready(offer),
            Err(error) => Answer::Failed {
                problem: match error.kind {
                    Kind::Transport | Kind::Service => "server",
                    Kind::DiskFull => "no_space",
                    Kind::Bootstrap => "disk",
                    Kind::Validation => "not_genuine",
                    _ => "other",
                },
            },
        },
    };
    i32::from(tell(&answer).is_err())
}
fn tell(answer: &Answer) -> io::Result<()> {
    let line = serde_json::to_string(answer).unwrap_or_default();
    writeln!(io::stdout(), "{line}")
}
#[tokio::main(flavor = "current_thread")]
async fn search(path: PathBuf, folder: Folder, keys: &TrustedKeys) -> Result<Found> {
    let api = ApiClient::enrolled(&bootstrap::load(&path)?)?;
    let target = Target::of_this_app();
    fetch(&api, &folder, keys, CLIENT_BUILD, target, |version| {
        let _ = tell(&Answer::Fetching { version });
    })
    .await
}

/// `update-install <folder> <app> <data> <process> <build> [--hidden] [--resume]`
///
/// Without `--resume` it waits until the app that started it has ended: its end closes the
/// standard input, and then the process goes. It says `waiting` when it can do its work, so
/// that the app does not end for nothing. `build` is the app's, as this program may be the
/// copy that the version before made.
pub fn install(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    let mut next = || arguments.next().map(PathBuf::from);
    let (Some(folder), Some(app), Some(data)) = (next(), next(), next()) else {
        return 1;
    };
    let mut number = || next()?.to_str()?.parse::<u32>().ok();
    let (Some(process), Some(build)) = (number(), number()) else {
        return 1;
    };
    let (mut hidden, mut resume) = (false, false);
    for flag in arguments {
        match flag.to_str() {
            Some("--hidden") => hidden = true,
            Some("--resume") => resume = true,
            _ => return 1,
        }
    }
    let Some(machine) = Installed::new(&app, &folder) else {
        eprintln!("The app cannot be replaced where it is.");
        return 1;
    };
    if !resume {
        println!("waiting");
        let _ = io::stdin().read_to_end(&mut Vec::new());
        let began = Instant::now();
        while machine.alive(process) {
            if began.elapsed() > Duration::from_secs(60) {
                eprintln!("The app did not end.");
                return 1;
            }
            sleep(Duration::from_millis(200));
        }
    }
    let plan = Install {
        folder: Folder(folder),
        data,
        hidden,
        patience: Patience::default(),
    };
    let result = TrustedKeys::built_in()
        .map_err(io::Error::other)
        .and_then(|keys| {
            let target = Target::of_this_app();
            replace(&plan, &machine, &keys, target, build.into(), resume)
        });
    match result {
        Ok(last) => {
            eprintln!("{last:?}");
            0
        }
        Err(error) => {
            eprintln!("{error}");
            // The app ended for this, so it has to come back.
            if !resume {
                let shown = if hidden { "--hidden" } else { "--show" };
                let _ = machine.start(&["--not-updated", shown]);
            }
            1
        }
    }
}

/// `update-recover <app>` runs from the update folder, before anybody starts the app.
#[cfg(windows)]
pub fn repair(mut arguments: impl Iterator<Item = OsString>) -> i32 {
    let (Some(app), None) = (arguments.next(), arguments.next()) else {
        return 1;
    };
    let result = std::env::current_exe().and_then(|program| {
        let folder = program.parent().ok_or(io::ErrorKind::NotFound)?;
        let machine = Installed::broken(app.as_ref(), folder);
        muselens_client_engine::upkeep::update::recover(&Folder(folder.to_owned()), &machine)
    });
    i32::from(result.is_err())
}
