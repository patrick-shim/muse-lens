//! `muselens`: everything that the screens of the server and of the app can do, for a
//! terminal and for programs. The commands ask the same addresses and requests that the
//! screens ask, so they meet the same rules, limits and records.
mod app;
mod server;
mod shared;

use muselens_terminal::{
    korean,
    outcome::{self, Failure},
};
pub use outcome::{Exit, Out};
pub use server::routes::{ROUTES, Route};

use clap::{CommandFactory, FromArgMatches, error::ErrorKind};
use serde_json::json;
use std::{ffi::OsString, path::Path, time::Instant};

/// 화면 없이 MuseLens의 서버와 앱을 쓰고 지켜봅니다.
///
/// 끝날 때의 값: 0 됨, 1 거절되거나 실패, 2 잘못 적음, 3 연결되지 않음, 4 주인이 정해야 함, 5 기다리다 시간이 다 됨.
#[derive(clap::Parser)]
#[command(name = "muselens", version = muselens_core::BOTH_LINE.as_str())]
struct Cli {
    /// 답을 한 줄에 JSON 하나로
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    part: Part,
}

#[derive(clap::Subcommand)]
enum Part {
    /// 서버의 관리 화면에서 하는 일
    Server(Box<server::ServerArguments>),
    /// 이 컴퓨터의 앱에서 하는 일
    App(Box<app::AppArguments>),
    /// 함께 들어 있는 다른 사람의 소프트웨어와 라이선스
    Licenses,
    /// 누르던 명령을 Tab으로 마저 적게 하기. 나온 글을 셸의 설정에 넣습니다. zsh 예: source <(muselens completions zsh)
    Completions {
        /// 쓰는 셸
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
    let json = outcome::wants_json(&arguments);
    let parsed = korean::spoken(Cli::command())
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
                out.fail(&Failure::usage(korean::wrong(&error)));
                if !json {
                    if let Some(usage) = korean::usage(&error) {
                        eprintln!("쓰는 법: {usage}");
                    }
                    eprintln!("--help를 붙이면 설명을 봅니다.");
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

    /// Others have these in their own programs. Before 1.00.00 a changed line is a decision;
    /// after it a line may only be added. `MUSELENS_WRITE=1` writes the list anew.
    #[test]
    fn the_commands_are_those_of_the_list() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/commands.txt");
        let now = muselens_terminal::rules::written(&Cli::command());
        if std::env::var_os("MUSELENS_WRITE").is_some() {
            std::fs::write(path, &now).unwrap();
        }
        let kept = std::fs::read_to_string(path).unwrap();
        let only = |here: &str, there: &str| -> Vec<String> {
            let there: Vec<&str> = there.lines().collect();
            here.lines()
                .filter(|line| !there.contains(line))
                .map(ToOwned::to_owned)
                .collect()
        };
        assert_eq!(only(&kept, &now), [""; 0], "gone or changed");
        assert_eq!(only(&now, &kept), [""; 0], "not in commands.txt yet");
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
        look(&mut korean::spoken(Cli::command()));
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
