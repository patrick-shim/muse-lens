//! Configuration, storage, updates and the records of the server.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    shared::show::{self, text},
};
use muselens_language::say;
use muselens_terminal::{Consent, Pages, Wait};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::PathBuf,
    time::{Duration, Instant},
};
use uuid::Uuid;

const NOTHING: [(&str, &str); 0] = [];

fn rows(facts: &mut Value, name: &str) -> Vec<Value> {
    match facts[name].take() {
        Value::Array(rows) => rows,
        _ => Vec::new(),
    }
}

#[derive(clap::Subcommand)]
pub(super) enum Config {
    /// The current rules
    Show {
        /// Another version
        #[arg(long)]
        revision: Option<i64>,
    },
    /// All versions
    List,
    /// Make a new version. Use activate to put it into use
    Create {
        /// JSON document. - for the standard input
        file: PathBuf,
        /// What was changed and why
        #[arg(long, default_value = "")]
        note: String,
    },
    /// Use this version. Collections that have begun stay as they are
    Activate {
        /// Number of the version
        revision: i64,
    },
}

fn revisions_table(revisions: &[Value]) -> String {
    show::table(
        &[
            (say!("Version"), &|row| text(&row["revision_no"])),
            (say!("In use"), &|row| text(&row["active"])),
            (say!("Made at"), &|row| text(&row["created_at"])),
            (say!("Made by"), &|row| text(&row["created_by"])),
            (say!("Note"), &|row| text(&row["note"])),
        ],
        revisions,
    )
}

pub(super) async fn config(server: &Server, command: Config, out: &Out) -> Done {
    let mut facts = server.to(routes::CONFIGURATION).done().await?;
    let revisions = rows(&mut facts, "revisions");
    let numbered = |number: i64| {
        revisions
            .iter()
            .find(|row| row["revision_no"] == number)
            .ok_or_else(|| {
                Failure::new(
                    Exit::Refused,
                    "unknown_revision",
                    say!("There is no version {number}.", number),
                )
            })
    };
    match command {
        Config::Show { revision } => {
            let document = match revision {
                Some(number) => numbered(number)?["document"].clone(),
                // Without a revision in use this is what the server begins with.
                None => facts["document"]
                    .as_str()
                    .and_then(|text| serde_json::from_str(text).ok())
                    .unwrap_or_default(),
            };
            out.tell(&document, || {
                serde_json::to_string_pretty(&document).unwrap_or_default()
            });
        }
        Config::List => out.tell(&json!({"revisions": revisions}), || {
            revisions_table(&revisions)
        }),
        Config::Create { file, note } => {
            let mut document = String::new();
            let read = if file.as_os_str() == "-" {
                std::io::stdin().read_to_string(&mut document).map(drop)
            } else {
                std::fs::read_to_string(&file).map(|text| document = text)
            };
            read.map_err(|error| {
                Failure::usage(say!(
                    "The document could not be read: {why}",
                    why = crate::shared::show::why(&error)
                ))
            })?;
            server
                .to(routes::CONFIGURATION_CREATE)
                .form([("document", document), ("note", note)])
                .done()
                .await?;
            let mut facts = server.to(routes::CONFIGURATION).done().await?;
            let newest = rows(&mut facts, "revisions")
                .into_iter()
                .max_by_key(|row| row["revision_no"].as_i64())
                .unwrap_or_default();
            out.tell(&newest, || revisions_table(std::slice::from_ref(&newest)));
        }
        Config::Activate { revision } => {
            let id = numbered(revision)?["id"].to_string();
            server
                .to(routes::CONFIGURATION_ACTIVATE)
                .id(&id)
                .form(NOTHING)
                .done()
                .await?;
            out.tell(&json!({"active_revision": revision}), || {
                say!("Version {revision} is in use now.", revision)
            });
        }
    }
    Ok(())
}

#[derive(clap::Subcommand)]
pub(super) enum Storage {
    /// Storages and how they were checked
    Show,
    /// Register or change a storage
    Register {
        /// The location_key in the locations of storage show
        #[arg(long)]
        location: String,
        /// Own number of the storage
        #[arg(long)]
        uuid: Uuid,
        /// Only register it and do not use it
        #[arg(long)]
        disabled: bool,
        /// Own number of the scanner that reads this storage
        #[arg(long)]
        scanner_source: Option<Uuid>,
        /// Folder of that scanner where this storage begins
        #[arg(long, default_value = "")]
        scanner_prefix: String,
        /// Remove the link to the scanner
        #[arg(long)]
        clear_scanner: bool,
    },
}

pub(super) async fn storage(server: &Server, command: Storage, out: &Out) -> Done {
    if let Storage::Register {
        location,
        uuid,
        disabled,
        scanner_source,
        scanner_prefix,
        clear_scanner,
    } = command
    {
        server
            .to(routes::STORAGE_REGISTER)
            .form([
                ("location_key", location),
                ("archive_uuid", uuid.to_string()),
                ("enabled", (!disabled).to_string()),
                (
                    "scanner_source_id",
                    scanner_source.map_or_else(String::new, |id| id.to_string()),
                ),
                ("scanner_relative_prefix", scanner_prefix),
                ("clear_scanner_binding", clear_scanner.to_string()),
            ])
            .done()
            .await?;
    }
    let facts = server.to(routes::STORAGE).done().await?;
    let facts = json!({"archives": facts["archives"], "locations": facts["locations"],
        "diagnostics": facts["diagnostics"]});
    out.tell(&facts, || show::facts(&facts));
    Ok(())
}

#[derive(clap::Subcommand)]
pub(super) enum Maintenance {
    /// Whether it is stopped now, and what is left to do
    Show,
    /// Begin nothing new and finish saving. Backups and updates wait, too
    Stop(Wait),
    /// Continue with everything once the NAS can be written to
    Start(Wait),
}

pub(super) async fn maintenance(server: &Server, command: Maintenance, out: &Out) -> Done {
    let (wait, stop) = match command {
        Maintenance::Show => {
            let facts = server.to(routes::MAINTENANCE).done().await?;
            out.tell(&facts, || standing(&facts));
            return Ok(());
        }
        Maintenance::Stop(wait) => (wait, true),
        Maintenance::Start(wait) => (wait, false),
    };
    let mut facts = server
        .to(routes::MAINTENANCE_CHANGE)
        .json(json!({"request_id": Uuid::new_v4(), "stop": stop}))
        .done()
        .await?;
    let wanted = if stop { "stopped" } else { "working" };
    let until = Instant::now() + wait.time();
    while facts["state"] != wanted && Instant::now() < until {
        tokio::time::sleep(Duration::from_secs(2)).await;
        facts = server.to(routes::MAINTENANCE).done().await?;
    }
    out.tell(&facts, || standing(&facts));
    if wait.wait && facts["state"] != wanted {
        return Err(Failure::new(
            Exit::Late,
            "not_yet",
            say!("It has not ended yet. It continues by itself."),
        ));
    }
    Ok(())
}

/// Whether the server works or is stopped for some care, in a sentence.
pub(super) fn state(facts: &Value) -> &'static str {
    match facts["state"].as_str() {
        Some("working") => say!("It is working."),
        Some("stopping") => say!("It is stopping and finishes what it saves."),
        Some("stopped") => {
            say!("Everything has stopped. You can turn off the NAS or the computers now.")
        }
        _ => say!("It is starting again and continues once the NAS can be written to."),
    }
}

fn standing(facts: &Value) -> String {
    let left = show::table(
        &[
            (say!("Computers that collect"), &|row| {
                text(&row["computers"])
            }),
            (say!("Photos to save"), &|row| text(&row["photos"])),
            (say!("Captions in work"), &|row| text(&row["captions"])),
        ],
        &[facts["left"].clone()],
    );
    format!("{}\n{left}", state(facts))
}

#[derive(clap::Subcommand)]
pub(super) enum Update {
    /// The current and the next version
    Show,
    /// Agree to change to the next version, or try again what failed
    Agree {
        #[command(flatten)]
        yes: Consent,
    },
}

pub(super) async fn update(server: &Server, command: Update, out: &Out) -> Done {
    let mut facts = server.to(routes::UPDATE).done().await?;
    if let Update::Agree { yes } = command {
        if facts["next"].is_null() {
            return Err(Failure::new(
                Exit::Refused,
                "no_update",
                say!("No new version is waiting."),
            ));
        }
        agreed(
            yes,
            say!(
                "This changes the server to version {version}.",
                version = text(&facts["next"]["version"])
            ),
            facts["next"].clone(),
        )?;
        let build = &facts["next"]["build"];
        facts = server
            .to(routes::UPDATE_AGREE)
            .json(json!({"request_id": Uuid::new_v4(), "build": build}))
            .done()
            .await?;
    }
    out.tell(&facts, || show::facts(&facts));
    Ok(())
}

pub(super) async fn photos(
    server: &Server,
    mut before: Option<u64>,
    pages: Pages,
    out: &Out,
) -> Done {
    for _ in pages.each() {
        let query = before.map(|id| format!("?before={id}")).unwrap_or_default();
        let mut facts = server.to(routes::PHOTOS).query(&query).done().await?;
        let mut page = facts["page"].take();
        out.tell(&page, || {
            show::table(
                &[
                    (say!("Number"), &|row| text(&row["file_id"])),
                    (say!("File"), &|row| text(&row["filename"])),
                    (say!("Size"), &|row| text(&row["byte_size"])),
                    (say!("Profile"), &|row| text(&row["sources"][0]["username"])),
                    (say!("Person"), &|row| text(&row["person_result"])),
                    (say!("Caption"), &|row| {
                        text(&row["caption"]).chars().take(60).collect()
                    }),
                ],
                &rows(&mut page.clone(), "photos"),
            )
        });
        before = page["before"].take().as_u64();
        if before.is_none() {
            break;
        }
    }
    Ok(())
}

pub(super) async fn audit(server: &Server, out: &Out) -> Done {
    let mut facts = server.to(routes::AUDIT).done().await?;
    let events = rows(&mut facts, "events");
    out.tell(&json!({"events": events}), || {
        show::table(
            &[
                (say!("When"), &|row| text(&row["created_at"])),
                (say!("Who"), &|row| text(&row["actor_id"])),
                (say!("Action"), &|row| text(&row["action"])),
                (say!("Target"), &|row| {
                    format!("{} {}", text(&row["target_type"]), text(&row["target_id"]))
                }),
                (say!("Details"), &|row| text(&row["detail"])),
            ],
            &events,
        )
    });
    Ok(())
}
