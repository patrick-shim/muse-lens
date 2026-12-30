//! `server`: the administration of the server.
mod app_settings;
mod archive;
mod cleanup;
mod client;
mod computers;
mod database;
mod files;
mod gallery;
mod jobs;
mod password;
mod phones;
mod profiles;
mod report;
pub mod routes;
mod setup;
mod speed;
mod watch;

use crate::{
    outcome::{Done, Failure, Out},
    shared::{
        hours::HoursChange,
        logs::{self, Logs},
        profiles::ProfileCommand,
        show,
    },
};
use client::{Place, Server};
use muselens_terminal::{Consent, Pages};
use std::path::PathBuf;

#[derive(clap::Args)]
pub struct ServerArguments {
    #[command(flatten)]
    place: Place,
    /// 서버가 기록 파일을 두는 폴더
    #[arg(long, env = "MUSELENS_LOGS_DIR", hide_env_values = true, global = true)]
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
    /// 서버, DB, NAS, 백업, 컴퓨터, 기다리는 까닭, 버전, 최근 오류를 한 번에 점검하기. 서버가 답하지 않아도 기록에서 까닭을 찾습니다
    Report,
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
    Computers(computers::Computers),
    /// 앱들의 설정. 서버가 지키고, 앱이 받아 씁니다
    #[command(subcommand)]
    AppSettings(app_settings::AppSettings),
    /// 하루 한도의 단계(보수, 중간, 공격적)와 오늘 센 수. 모든 컴퓨터에 함께 적용됩니다
    Speed(speed::Speed),
    /// 하루 중 받는 시간(서버의 시간대). 모든 컴퓨터에 적용됩니다
    Hours(HoursChange),
    /// 저장할 사진: any_trace는 사람이 조금이라도 보이면, person은 사람이 분명할 때만
    PhotoChoice(speed::PhotoChoice),
    /// 사진 저장소
    #[command(subcommand)]
    Storage(setup::Storage),
    /// 데이터베이스 연결
    #[command(subcommand)]
    Database(database::Database),
    /// 갤러리: 사진 찾아보기, 저장하기, 캡션 고치기
    #[command(subcommand)]
    Gallery(gallery::Gallery),
    /// 중복 정리: 똑같은 사진과 비슷한 사진
    #[command(subcommand)]
    Duplicates(cleanup::Duplicates),
    /// 휴지통: 옮긴 사진 보기와 되돌리기
    #[command(subcommand)]
    Trash(cleanup::Trash),
    /// NAS 확인: NAS에서 더하거나 지우거나 이름을 바꾼 사진에 DB를 맞추기
    #[command(subcommand)]
    Archive(archive::Archive),
    /// 저장된 사진 목록, 새것부터
    Photos {
        /// 이 번호보다 앞의 것
        #[arg(long)]
        before: Option<u64>,
        #[command(flatten)]
        pages: Pages,
    },
    /// 누가 무엇을 바꾸었는지
    Audit,
    /// 점검하려고 모든 일을 멈추거나 다시 시작
    #[command(subcommand)]
    Maintenance(setup::Maintenance),
    /// 알림을 받는 휴대폰. 켜기는 그 휴대폰에서 진행 화면으로 합니다
    #[command(subcommand)]
    Phones(phones::Phones),
    /// 관리자 비밀번호
    #[command(subcommand)]
    Password(password::Password),
    /// 서버의 새 버전
    #[command(subcommand)]
    Update(setup::Update),
    /// 서버의 경고와 오류, 오류 직전의 기록. 서버 컨테이너 안에서 실행합니다. 나머지는 컨테이너의 출력에 있습니다
    Logs(Logs),
}

#[derive(clap::Subcommand)]
enum Profiles {
    #[command(flatten)]
    Common(ProfileCommand),
    /// 순서, 가중치, 따로 정한 기준까지 모두 보기
    Records {
        /// 프로필 이름, 여럿도 됩니다. 적지 않으면 모두
        names: Vec<String>,
    },
    /// 순서, 가중치, 따로 정한 기준 바꾸기
    Settings(profiles::Settings),
    /// 등록 지우기. 사진과 기록은 남습니다
    Delete {
        /// 프로필 이름, 여럿도 됩니다
        names: Vec<String>,
        #[command(flatten)]
        yes: Consent,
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
        // It also tells of a server where nobody can sign in.
        Command::Report => {
            return report::run(&mut server, arguments.logs_folder.as_deref(), out).await;
        }
        Command::Health => return health(&server, out).await,
        // It works without a database, where nobody can sign in.
        Command::Database(command) if !command.is_about_records() => {
            return database::run(&server, command, out).await;
        }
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
            out.tell(&facts["stats"], || overview(&facts["stats"]));
            Ok(())
        }
        Command::Profiles(Profiles::Common(command)) => {
            crate::shared::profiles::run(server, command, out).await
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
        Command::Computers(command) => computers::run(server, command, out).await,
        Command::AppSettings(command) => app_settings::run(server, command, out).await,
        Command::Speed(command) => speed::run(server, command, out).await,
        Command::Hours(command) => speed::hours(server, command, out).await,
        Command::PhotoChoice(command) => speed::photo_choice(server, command, out).await,
        Command::Storage(command) => setup::storage(server, command, out).await,
        Command::Maintenance(command) => setup::maintenance(server, command, out).await,
        Command::Phones(command) => phones::run(server, command, out).await,
        Command::Password(command) => password::run(server, command, out).await,
        Command::Update(command) => setup::update(server, command, out).await,
        Command::Gallery(command) => gallery::run(server, command, out).await,
        Command::Duplicates(command) => cleanup::duplicates(server, command, out).await,
        Command::Trash(command) => cleanup::trash(server, command, out).await,
        Command::Archive(command) => archive::run(server, command, out).await,
        Command::Photos { before, pages } => setup::photos(server, before, pages, out).await,
        Command::Audit => setup::audit(server, out).await,
        Command::Database(_) => database::verify(server, out).await,
        Command::Logs(_) | Command::Health | Command::Report => Ok(()),
    }
}

fn overview(stats: &serde_json::Value) -> String {
    let jobs = stats["recent_jobs"].as_array().cloned().unwrap_or_default();
    let table = show::table(
        &[
            ("작업", &|row| show::text(&row["id"])),
            ("프로필", &|row| show::text(&row["username"])),
            ("상태", &jobs::state),
            ("만든 때", &|row| show::text(&row["created_at"])),
        ],
        &jobs,
    );
    let counts = show::named(
        stats,
        &[
            ("켜 둔 프로필", "enabled_profiles"),
            ("등록된 컴퓨터", "enabled_agents"),
            ("연결된 컴퓨터", "online_agents"),
            ("끝나지 않은 작업", "active_jobs"),
            ("컴퓨터가 답하지 않는 작업", "expired_leases"),
        ],
    );
    format!("{counts}\n[최근 작업]\n{table}")
}

async fn health(server: &Server, out: &Out) -> Done {
    let alive = server.to(routes::HEALTH).done().await?;
    server.to(routes::READY).done().await?;
    // An older server does not tell its build and commit.
    let facts = serde_json::json!({
        "version": alive["version"],
        "build": alive["build"],
        "commit": alive["commit"],
        "made": alive["made"],
        "database": alive["database"],
        "can": alive["can"],
        "ready": true,
    });
    out.tell(&facts, || {
        let mut told = format!("정상입니다. 버전 {}", show::text(&facts["version"]));
        for (name, key) in [
            ("빌드", "build"),
            ("커밋", "commit"),
            ("DB", "database"),
            ("만든 때", "made"),
        ] {
            if !facts[key].is_null() {
                told += &format!(", {name} {}", show::text(&facts[key]));
            }
        }
        told
    });
    Ok(())
}
