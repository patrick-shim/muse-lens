//! `muselens`: everything that the screens of the server and of the app can do, for a
//! terminal and for programs. The commands ask the same addresses and requests that the
//! screens ask, so they meet the same rules, limits and records.
mod app;
mod licenses;
mod logs;
mod outcome;
mod profiles;
mod server;
mod show;

pub use outcome::{Exit, Out};
pub use server::routes::{ROUTES, Route};

use clap::{CommandFactory, FromArgMatches};
use serde_json::json;
use std::{ffi::OsString, path::Path, time::Instant};

/// 화면 없이 MuseLens의 서버와 앱을 쓰고 지켜봅니다.
///
/// 끝날 때의 값: 0 됨, 1 거절되거나 실패, 2 잘못 적음, 3 연결되지 않음, 4 주인이 정해야 함, 5 기다리다 시간이 다 됨.
#[derive(clap::Parser)]
#[command(name = "muselens", version = scrapper_core::PRODUCT_LINE.as_str())]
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
    let parsed = Cli::command()
        .try_get_matches_from(arguments)
        .and_then(|matches| Ok((path(&matches), Cli::from_arg_matches(&matches)?)));
    let (path, cli) = match parsed {
        Ok(parsed) => parsed,
        Err(error) => {
            let _ = error.print();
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
        Part::Licenses => (None, licenses::run(&out)),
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

/// Which command ran and how it ended. Who changed what is in the records of the server.
fn record(folder: &Path, command: &str, exit: Exit, code: &str, started: Instant) {
    let level = if exit == Exit::Ok { "INFO" } else { "WARN" };
    let elapsed = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
    let fields = json!({"code": "command_finished", "command": command, "exit": exit as u8,
        "result": code, "elapsed_ms": elapsed});
    let _ = scrapper_logs::append(folder, "cli", level, fields);
}
