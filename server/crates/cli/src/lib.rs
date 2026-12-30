//! `muselens`: everything that the screens of the server and of the app can do, for a
//! terminal and for programs. The commands ask the same addresses and requests that the
//! screens ask, so they meet the same rules, limits and records.
mod app;
mod server;
mod shared;

use muselens_core::computers::app_folder;
use muselens_language::say;
use muselens_terminal::{
    Speech, help,
    outcome::{self, Failure},
};
pub use outcome::{Exit, Out};
pub use server::routes::{ROUTES, Route};

use clap::{CommandFactory, FromArgMatches, error::ErrorKind};
use serde_json::json;
use std::{ffi::OsString, path::Path, time::Instant};

/// Use and watch the server and the app of MuseLens without a screen.
///
/// How it ends: 0 done, 1 refused or failed, 2 written wrongly, 3 not reachable, 4 the owner has
/// to decide, 5 waited too long.
#[derive(clap::Parser)]
#[command(name = "muselens", version = muselens_core::BOTH_LINE.as_str())]
struct Cli {
    /// Answer with one JSON object per line
    #[arg(long, global = true)]
    json: bool,
    #[command(flatten)]
    _speech: Speech,
    #[command(subcommand)]
    part: Part,
}

#[derive(clap::Subcommand)]
enum Part {
    /// What the admin screens of the server do
    Server(Box<server::ServerArguments>),
    /// What the app on this computer does
    App(Box<app::AppArguments>),
    /// Software of others that comes with it, and its licenses
    Licenses,
    /// Let Tab complete commands. Put what it prints into the settings of your shell. For
    /// zsh: source <(muselens completions zsh)
    Completions {
        /// Your shell
        #[arg(value_enum)]
        shell: clap_complete::Shell,
    },
}

/// Ends with Ctrl+C, so that a command that watches can sign out.
pub(crate) async fn interrupted() {
    if tokio::signal::ctrl_c().await.is_err() {
        std::future::pending::<()>().await;
    }
}

/// Every command by its words, for the tests that ask whether one is missing.
pub fn commands() -> Vec<String> {
    fn add(command: &clap::Command, before: &str, all: &mut Vec<String>) {
        for below in command.get_subcommands() {
            let words = format!("{before} {}", below.get_name());
            if below.has_subcommands() {
                add(below, &words, all);
            } else {
                all.push(words.trim_start().to_owned());
            }
        }
    }
    let mut all = Vec::new();
    add(&Cli::command(), "", &mut all);
    all
}

/// The words of the command without what was written after them, such as names.
fn path(matches: &clap::ArgMatches) -> String {
    let mut words = Vec::new();
    let mut at = matches;
    while let Some((word, below)) = at.subcommand() {
        words.push(word);
        at = below;
    }
    words.join(" ")
}

pub async fn run(arguments: impl IntoIterator<Item = OsString>, out: Out) -> Exit {
    let arguments: Vec<OsString> = arguments.into_iter().collect();
    Speech::hear(&arguments, || {
        muselens_language::told().or_else(|| app_folder::language(&app_folder::installed()?))
    });
    let json = outcome::wants_json(&arguments);
    let parsed = help::spoken(Cli::command())
        .try_get_matches_from(arguments)
        .and_then(|matches| Ok((path(&matches), Cli::from_arg_matches(&matches)?)));
    let (path, cli) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => {
            if error.kind() == ErrorKind::DisplayHelpOnMissingArgumentOrSubcommand && !json {
                let _ = error.print();
            } else if error.use_stderr() {
                // A program that asked for JSON gets it, also when it wrote the command wrongly.
                out.as_json(json);
                out.fail(&Failure::usage(help::wrong(&error)));
                if !json {
                    if let Some(usage) = help::usage(&error) {
                        eprintln!("{}", say!("Usage: {usage}", usage = usage));
                    }
                    eprintln!("{}", say!("Add --help for an explanation."));
                }
            } else {
                let _ = error.print();
            }
            return if error.use_stderr() {
                Exit::Usage
            } else {
                Exit::Ok
            };
        }
    };
    out.as_json(cli.json);
    let started = Instant::now();
    let (folder, done) = match cli.part {
        Part::Server(arguments) => (
            arguments.logs_folder.clone(),
            server::run(*arguments, &out).await,
        ),
        Part::App(arguments) => (arguments.logs(), app::run(*arguments, &out).await),
        Part::Licenses => (None, shared::licenses::run(&out)),
        Part::Completions { shell } => (None, completions(shell, &out)),
    };
    let (exit, code) = match &done {
        Ok(()) => (Exit::Ok, "done"),
        Err(failure) => (failure.exit, failure.code.as_str()),
    };
    if let Some(folder) = folder.filter(|_| !path.ends_with("logs")) {
        record(&folder, &path, exit, code, started);
    }
    if let Err(failure) = done {
        out.fail(&failure);
    }
    exit
}

fn completions(shell: clap_complete::Shell, out: &Out) -> outcome::Done {
    let mut script = Vec::new();
    clap_complete::generate(shell, &mut Cli::command(), "muselens", &mut script);
    let script = String::from_utf8_lossy(&script);
    out.tell(&json!({"script": script}), || script.to_string());
    Ok(())
}

/// Which command ran and how it ended. Who changed what is in the records of the server.
fn record(folder: &Path, command: &str, exit: Exit, code: &str, started: Instant) {
    let level = if exit == Exit::Ok { "INFO" } else { "WARN" };
    let elapsed = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let fields = json!({"code": "command_finished", "command": command, "exit": exit as u8,
        "result": code, "elapsed_ms": elapsed});
    let _ = muselens_logs::append(folder, "cli", level, fields);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commands_keep_the_rules_of_commands_md() {
        assert_eq!(muselens_terminal::rules::broken(&Cli::command()), [""; 0]);
    }

    #[test]
    fn the_commands_are_those_of_the_list() {
        let list = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/commands.txt"));
        assert_eq!(
            muselens_terminal::rules::changed(&Cli::command(), list).unwrap(),
            [""; 0]
        );
    }

    #[test]
    fn every_help_is_translated() {
        assert_eq!(help::untranslated(&Cli::command()), [""; 0]);
    }

    #[test]
    fn no_help_has_english_that_clap_wrote() {
        fn look(command: &mut clap::Command) {
            let told = command.render_long_help().to_string();
            for english in [
                "Usage",
                "Options",
                "Commands",
                "Arguments",
                "Print",
                "[default",
                "[possible",
            ] {
                assert!(!told.contains(english), "{english}: {told}");
            }
            for below in command.get_subcommands_mut() {
                if below.get_name() != "help" {
                    look(below);
                }
            }
        }
        look(&mut help::spoken(Cli::command()));
    }

    #[test]
    fn every_shell_gets_a_script_that_knows_the_commands() {
        use clap::ValueEnum;
        for shell in clap_complete::Shell::value_variants() {
            let mut script = Vec::new();
            clap_complete::generate(*shell, &mut Cli::command(), "muselens", &mut script);
            let script = String::from_utf8(script).unwrap();
            assert!(script.contains("until-idle"), "{shell}");
        }
    }
}
