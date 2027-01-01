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
mod rota;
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
use muselens_language::say;
use muselens_terminal::{Consent, Pages};
use std::path::PathBuf;

#[derive(clap::Args)]
pub struct ServerArguments {
    #[command(flatten)]
    place: Place,
    /// Folder where the server keeps its logs
    #[arg(long, env = "MUSELENS_LOGS_DIR", hide_env_values = true, global = true)]
    pub(crate) logs_folder: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(clap::Subcommand)]
enum Command {
    /// Whether the server and its database are alive
    Health,
    /// What is being collected, what waits, the results of today and problems
    Status(watch::Watch),
    /// Check the server, the database, the NAS, the backup, the computers, what they wait
    /// for, the version and recent errors at once. When the server does not answer, it looks
    /// for the reason in the logs
    Report,
    /// The numbers at a glance and the last collections
    Overview,
    /// Profiles
    #[command(subcommand)]
    Profiles(Profiles),
    /// Collections
    #[command(subcommand)]
    Jobs(jobs::Jobs),
    /// The document of collecting rules
    #[command(subcommand)]
    Config(setup::Config),
    /// Connected computers
    #[command(subcommand)]
    Computers(computers::Computers),
    /// Settings of the apps. The server keeps them and the apps follow
    #[command(subcommand)]
    AppSettings(app_settings::AppSettings),
    /// The level of the daily limit (careful, medium, aggressive) and what was counted today.
    /// It holds for all computers together
    Speed(speed::Speed),
    /// Developer mode: for 2 hours only the limit of an hour and the waiting after a refusal
    /// hold. No chosen hours, no daily limit and no rests, for all computers together. Nothing is
    /// collected from 22 to 9 o'clock. The next refusal ends it
    DevMode(speed::DevMode),
    /// The profiles that the server draws for each computer, five at a time. Off: each app
    /// collects as before
    Rota(rota::Rota),
    /// Collecting hours between 9 and 22 o'clock, in the time zone of the server. They hold for
    /// all computers
    Hours(HoursChange),
    /// Photos to save: any_trace when any trace of a person shows, person only when a person
    /// is clear
    PhotoChoice(speed::PhotoChoice),
    /// Photo storage
    #[command(subcommand)]
    Storage(setup::Storage),
    /// Connection to the database
    #[command(subcommand)]
    Database(database::Database),
    /// Gallery: find photos, save them, edit captions
    #[command(subcommand)]
    Gallery(gallery::Gallery),
    /// Duplicates: photos that are the same or look alike
    #[command(subcommand)]
    Duplicates(cleanup::Duplicates),
    /// Trash: see what was moved there and put it back
    #[command(subcommand)]
    Trash(cleanup::Trash),
    /// Check of the NAS: bring the database in line with photos that were added, deleted or
    /// renamed on the NAS
    #[command(subcommand)]
    Archive(archive::Archive),
    /// Saved photos, newest first
    Photos {
        /// Those before this number
        #[arg(long)]
        before: Option<u64>,
        #[command(flatten)]
        pages: Pages,
    },
    /// Who changed what
    Audit,
    /// Stop all work for maintenance, or start it again
    #[command(subcommand)]
    Maintenance(setup::Maintenance),
    /// Phones that get alarms. To turn them on, use the progress screen on the phone
    #[command(subcommand)]
    Phones(phones::Phones),
    /// Password of the administrator
    #[command(subcommand)]
    Password(password::Password),
    /// New versions of the server
    #[command(subcommand)]
    Update(setup::Update),
    /// Warnings and errors of the server, with the records just before an error. Runs inside
    /// the container of the server. The rest is in the output of the container
    Logs(Logs),
}

#[derive(clap::Subcommand)]
enum Profiles {
    #[command(flatten)]
    Common(ProfileCommand),
    /// Show everything, also the order, the weight and own rules
    Records {
        /// Names of profiles, also several. When left out, all of them
        names: Vec<String>,
    },
    /// Change the order, the weight or own rules
    Settings(profiles::Settings),
    /// Delete the registration. Photos and records stay
    Delete {
        /// Names of profiles, also several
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
                Failure::usage(say!(
                    "Run it inside the container of the server, or add --logs-folder."
                ))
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
            out.tell(&facts, || overview(&facts));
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
        Command::DevMode(command) => speed::dev_mode(server, command, out).await,
        Command::Rota(command) => rota::run(server, command, out).await,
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
            (say!("Collection"), &|row| show::text(&row["id"])),
            (say!("Profile"), &|row| show::text(&row["username"])),
            (say!("State"), &jobs::state),
            (say!("Made at"), &|row| show::text(&row["created_at"])),
        ],
        &jobs,
    );
    let counts = show::named(
        stats,
        &[
            (say!("Profiles that are on"), "enabled_profiles"),
            (say!("Registered computers"), "enabled_agents"),
            (say!("Connected computers"), "online_agents"),
            (say!("Collections that have not ended"), "active_jobs"),
            (
                say!("Collections whose computer does not answer"),
                "expired_leases",
            ),
        ],
    );
    say!("{counts}\n[Last collections]\n{table}", counts, table)
}

async fn health(server: &Server, out: &Out) -> Done {
    let alive = server.to(routes::HEALTH).done().await?;
    server.to(routes::READY).done().await?;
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
        let mut told = say!(
            "It is well. Version {version}",
            version = show::text(&facts["version"])
        );
        for (name, key) in [
            (say!("Build"), "build"),
            (say!("Commit"), "commit"),
            ("DB", "database"),
            (say!("Made at"), "made"),
        ] {
            if !facts[key].is_null() {
                told += &format!(", {name} {}", show::text(&facts[key]));
            }
        }
        told
    });
    Ok(())
}
