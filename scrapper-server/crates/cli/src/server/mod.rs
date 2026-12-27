//! `server`: the administration of the server.
mod client;
mod database;
mod jobs;
mod profiles;
pub mod routes;
mod setup;
mod watch;

use crate::{
    logs::{self, Logs},
    outcome::{Done, Failure, Out},
    profiles::ProfileCommand,
    show,
};
use client::{Place, Server};
use std::path::PathBuf;

#[derive(clap::Args)]
pub struct ServerArguments {
    #[command(flatten)]
    place: Place,
    /// 서버가 기록 파일을 두는 폴더
    #[arg(long, env = "SCRAPPER_LOGS_DIR", hide_env_values = true, global = true)]
    pub(crate) logs_folder: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
enum Command {
    /// 서버와 DB가 살아 있는지
    Health,
    /// 지금 수집 중인 일, 기다리는 일, 오늘 결과, 문제
    Status(watch::Watch),
    /// 한눈에 보는 수와 최근 작업
    Overview,
    /// 프로필
    #[command(subcommand)]
    Profiles(Profiles),
    /// 수집 작업
    #[command(subcommand)]
    Jobs(jobs::Jobs),
    /// 수집 기준 문서
    #[command(subcommand)]
    Config(setup::Config),
    /// 연결된 컴퓨터
    #[command(subcommand)]
    Computers(setup::Computers),
    /// 사진 저장소
    #[command(subcommand)]
    Storage(setup::Storage),
    /// 데이터베이스 연결
    #[command(subcommand)]
    Database(database::Database),
    /// 저장된 사진 목록, 새것부터
    Photos {
        /// 이 번호보다 앞의 것
        #[arg(long)]
        before: Option<u64>,
        /// 몇 쪽
        #[arg(long, default_value_t = 1)]
        pages: u32,
    },
    /// 누가 무엇을 바꾸었는지
    Audit,
    /// 서버의 새 버전
    #[command(subcommand)]
    Update(setup::Update),
    /// 서버의 기록. 서버 컨테이너 안에서 실행합니다
    Logs(Logs),
}

#[derive(clap::Subcommand)]
enum Profiles {
    #[command(flatten)]
    Common(ProfileCommand),
    /// 순서, 가중치, 따로 정한 기준까지 모두 보기
    Records { names: Vec<String> },
    /// 순서, 가중치, 따로 정한 기준 바꾸기
    Settings(profiles::Settings),
    /// 등록 지우기. 사진과 기록은 남습니다
    Delete {
        names: Vec<String>,
        #[arg(long)]
        yes: bool,
    },
}

pub async fn run(arguments: ServerArguments, out: &Out) -> Done {
    let mut server = Server::new(arguments.place)?;
    match arguments.command {
        // These need no session.
        Command::Logs(logs) => {
            let folder = arguments.logs_folder.ok_or_else(|| {
                Failure::usage("서버 컨테이너 안에서 실행하거나 --logs-folder를 붙이세요.")
            })?;
            return logs::run(logs, &folder, out, |_| false).await;
        }
        Command::Health => return health(&server, out).await,
        // It works without a database, where nobody can sign in.
        Command::Database(command) => return database::run(&server, command, out).await,
        _ => server.sign_in().await?,
    }
    let done = signed_in(&server, arguments.command, out).await;
    server.sign_out().await;
    done
}

async fn signed_in(server: &Server, command: Command, out: &Out) -> Done {
    match command {
        Command::Status(watch) => watch::run(server, watch, out).await,
        Command::Overview => {
            let facts = server.to(routes::OVERVIEW).done().await?;
            out.tell(&facts["stats"], || show::facts(&facts["stats"]));
            Ok(())
        }
        Command::Profiles(Profiles::Common(command)) => {
            crate::profiles::run(server, command, out).await
        }
        Command::Profiles(Profiles::Records { names }) => {
            profiles::records(server, &names, out).await
        }
        Command::Profiles(Profiles::Settings(settings)) => {
            profiles::settings(server, settings, out).await
        }
        Command::Profiles(Profiles::Delete { names, yes }) => {
            profiles::delete(server, &names, yes, out).await
        }
        Command::Jobs(command) => jobs::run(server, command, out).await,
        Command::Config(command) => setup::config(server, command, out).await,
        Command::Computers(command) => setup::computers(server, command, out).await,
        Command::Storage(command) => setup::storage(server, command, out).await,
        Command::Update(command) => setup::update(server, command, out).await,
        Command::Photos { before, pages } => setup::photos(server, before, pages, out).await,
        Command::Audit => setup::audit(server, out).await,
        Command::Logs(_) | Command::Health | Command::Database(_) => Ok(()),
    }
}

async fn health(server: &Server, out: &Out) -> Done {
    let alive = server.to(routes::HEALTH).done().await?;
    server.to(routes::READY).done().await?;
    // An older server does not tell its build and commit.
    let facts = serde_json::json!({
        "version": alive["version"],
        "build": alive["build"],
        "commit": alive["commit"],
        "ready": true,
    });
    out.tell(&facts, || {
        let mut told = format!("정상입니다. 버전 {}", show::text(&facts["version"]));
        for (name, key) in [("빌드", "build"), ("커밋", "commit")] {
            if !facts[key].is_null() {
                told += &format!(", {name} {}", show::text(&facts[key]));
            }
        }
        told
    });
    Ok(())
}
