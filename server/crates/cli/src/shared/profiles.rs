//! Finding and changing profiles. The server's administration and the app offer the same
//! requests through different doors, so there is one set of commands.
use crate::{
    outcome::{Done, Exit, Failure, Out},
    shared::show::{self, text},
};
use muselens_core::{
    base::situations::{next_try, skip},
    contracts::web::NextTry,
    names::profiles::written_username,
};
use muselens_language::say;
use serde_json::{Value, json};
use uuid::Uuid;

pub(crate) enum Ask {
    /// The query, which is empty or begins with `?`.
    Find(String),
    Add,
    Edit(i64),
    Step(i64, Step),
    /// The skipped posts of a profile, with a query like that of `Find`.
    Skipped(i64, String),
    Retry(i64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Step {
    Pause,
    Resume,
    Archive,
    Restore,
    Priority,
}

/// A profile as the owner writes it, also as the address of its page.
pub(crate) fn account(written: &str) -> Result<String, &'static str> {
    written_username(written).map_err(|_| {
        say!("it is not the name or address of a profile. A name has up to 30 letters, digits, dots and underscores, and the address of a post does not tell whose it is")
    })
}

/// How the request reaches the profiles of the server.
pub(crate) trait Door {
    async fn ask(&self, ask: Ask, body: Option<Value>) -> Result<Value, Failure>;
}

#[derive(clap::Subcommand)]
pub(crate) enum ProfileCommand {
    /// Find profiles. Archived ones with --state archived
    List {
        /// Text in the name or the folder
        #[arg(long, default_value = "")]
        search: String,
        /// Only those in this state
        #[arg(long, value_parser = ["on", "paused", "archived"])]
        state: Option<String>,
    },
    /// Add a profile
    Add {
        /// Name of the profile
        #[arg(value_parser = account)]
        name: String,
        /// Folder for the photos. When left out, the same as the name
        #[arg(long)]
        folder: Option<String>,
    },
    /// Change the name or the folder
    Edit {
        /// Name of the profile
        #[arg(value_parser = account)]
        name: String,
        /// New name
        #[arg(long, value_parser = account)]
        rename: Option<String>,
        /// New folder
        #[arg(long)]
        folder: Option<String>,
    },
    /// Leave out of collecting for a while
    Pause {
        /// Names of profiles, also several
        #[arg(value_parser = account)]
        names: Vec<String>,
    },
    /// Collect again
    Resume {
        /// Names of profiles, also several
        #[arg(value_parser = account)]
        names: Vec<String>,
    },
    /// Take off the list. Photos and records stay, and restore brings it back
    Archive {
        /// Names of profiles, also several
        #[arg(value_parser = account)]
        names: Vec<String>,
    },
    /// Bring back a profile that was taken off
    Restore {
        /// Names of profiles, also several
        #[arg(value_parser = account)]
        names: Vec<String>,
    },
    /// Priority when all are collected
    Priority {
        /// Name of the profile
        #[arg(value_parser = account)]
        name: String,
        /// Normal, high or highest
        #[arg(value_parser = ["normal", "high", "highest"])]
        priority: String,
    },
    /// Skipped posts and posts with photos missing on the NAS, and when they are tried again
    Skipped {
        /// Name of the profile
        #[arg(value_parser = account)]
        name: String,
    },
    /// Try the posts again in the next collection, however often they were tried before
    Retry {
        /// Name of the profile
        #[arg(value_parser = account)]
        name: String,
        /// The code in the address of the post. When left out, all that can be tried
        /// again
        #[arg(long = "post")]
        posts: Vec<String>,
        /// Which photo of the post. A photo that was left out because it shows nobody is
        /// saved whatever the check says
        #[arg(long, requires = "posts")]
        slide: Option<u32>,
        /// Of the photos that the app saved, get those narrower than this again when
        /// Instagram has a larger one. The present files stay, and photos that you added
        /// or edited are not touched
        #[arg(
            long,
            value_name = "PIXELS",
            requires = "since",
            conflicts_with = "slide"
        )]
        smaller_than: Option<u32>,
        /// Only photos saved since 0:00 of that day, in the time of this computer
        #[arg(long, value_name = "YYYY-MM-DD", requires = "smaller_than")]
        since: Option<chrono::NaiveDate>,
    },
}

fn table(profiles: &[Value]) -> String {
    let work = |row: &Value| match &row["work"] {
        Value::Null => "-".to_owned(),
        work if work["waiting"].is_null() => {
            let far = match (work["post"].as_u64(), work["posts"].as_u64()) {
                (Some(done), Some(all)) => say!(", post {done} of {all}", done, all),
                _ => String::new(),
            };
            say!(
                "Collecting ({computer}{far})",
                computer = text(&work["computer"]),
                far
            )
        }
        work => show::waits(&work["waiting"]),
    };
    show::table(
        &[
            (say!("Profile"), &|row| text(&row["username"])),
            (say!("Folder"), &|row| text(&row["folder"])),
            (say!("State"), &|row| text(&row["state"])),
            (say!("Priority"), &|row| text(&row["priority"])),
            (say!("Photos"), &|row| text(&row["photos"])),
            (say!("Last check"), &|row| text(&row["last_check"])),
            (say!("Now"), &work),
        ],
        profiles,
    )
}

fn skipped_table(posts: &[Value]) -> String {
    let reason = |row: &Value| match row["reason"].as_str() {
        Some(reason) => skip(reason).to_owned(),
        None => text(&row["reason"]),
    };
    let next = |row: &Value| match serde_json::from_value(row["next"].clone()) {
        Ok(NextTry::OnRequest) => say!("Only when asked with retry").to_owned(),
        Ok(next) => next_try(next).to_owned(),
        Err(_) => text(&row["next"]),
    };
    show::table(
        &[
            (say!("Post"), &|row| text(&row["post"])),
            (say!("Published"), &|row| text(&row["published_at"])),
            (say!("Not on the NAS"), &|row| text(&row["missing_photos"])),
            (say!("Last reason"), &reason),
            (say!("Tries"), &|row| text(&row["tries"])),
            (say!("Last try"), &|row| text(&row["last_try"])),
            (say!("Next try"), &next),
        ],
        posts,
    )
}

/// Every page of the skipped posts of a profile.
async fn skipped(door: &impl Door, id: i64) -> Result<Vec<Value>, Failure> {
    let mut found = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let query = cursor
            .as_ref()
            .map_or(String::new(), |cursor| format!("?cursor={cursor}"));
        let mut page = door.ask(Ask::Skipped(id, query), None).await?;
        let Value::Array(posts) = page["posts"].take() else {
            return Err(Failure::unexpected(say!(
                "The skipped posts could not be read."
            )));
        };
        found.extend(posts);
        let next = page["next_cursor"].as_str().map(str::to_owned);
        if next.is_none() || next == cursor {
            return Ok(found);
        }
        cursor = next;
    }
}

async fn find(door: &impl Door, search: &str, state: Option<&str>) -> Result<Vec<Value>, Failure> {
    let mut found = Vec::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut query = url::form_urlencoded::Serializer::new(String::from("?"));
        query.append_pair("q", search);
        if let Some(state) = state {
            query.append_pair("state", state);
        }
        if let Some(cursor) = &cursor {
            query.append_pair("cursor", cursor);
        }
        let mut page = door.ask(Ask::Find(query.finish()), None).await?;
        let Value::Array(profiles) = page["profiles"].take() else {
            return Err(Failure::unexpected(say!(
                "The list of profiles could not be read."
            )));
        };
        found.extend(profiles);
        let next = page["next_cursor"].as_str().map(str::to_owned);
        if next.is_none() || next == cursor {
            return Ok(found);
        }
        cursor = next;
    }
}

/// The profile of exactly this name.
async fn named(door: &impl Door, name: &str) -> Result<Value, Failure> {
    let name = name.trim_start_matches('@').to_lowercase();
    for state in [None, Some("archived")] {
        if let Some(profile) = find(door, &name, state)
            .await?
            .into_iter()
            .find(|profile| profile["username"].as_str() == Some(&name))
        {
            return Ok(profile);
        }
    }
    Err(Failure::new(
        Exit::Refused,
        "unknown_profile",
        say!("There is no profile @{name}.", name),
    ))
}

fn id(profile: &Value) -> Result<i64, Failure> {
    profile["id"]
        .as_i64()
        .ok_or_else(|| Failure::unexpected(say!("The profile could not be read.")))
}

async fn step(
    door: &impl Door,
    out: &Out,
    names: &[String],
    step: Step,
    more: Option<&str>,
) -> Done {
    if names.is_empty() {
        return Err(Failure::usage(say!("Write the name of a profile.")));
    }
    for name in names {
        let profile = named(door, name).await?;
        let mut body = json!({"request_id": Uuid::new_v4(), "version": profile["version"]});
        if let Some(priority) = more {
            body["priority"] = json!(priority);
        }
        let changed = door.ask(Ask::Step(id(&profile)?, step), Some(body)).await?;
        out.tell(&changed, || table(std::slice::from_ref(&changed)));
    }
    Ok(())
}

pub(crate) async fn run(door: &impl Door, command: ProfileCommand, out: &Out) -> Done {
    let changed = match command {
        ProfileCommand::List { search, state } => {
            let found = find(door, &search, state.as_deref()).await?;
            out.tell(&json!({"profiles": found}), || table(&found));
            return Ok(());
        }
        ProfileCommand::Add { name, folder } => {
            let folder = folder.as_deref().unwrap_or(&name);
            let body = json!({"request_id": Uuid::new_v4(), "username": name, "folder": folder});
            door.ask(Ask::Add, Some(body)).await?
        }
        ProfileCommand::Edit {
            name,
            rename,
            folder,
        } => {
            if rename.is_none() && folder.is_none() {
                return Err(Failure::usage(say!("Add --rename or --folder.")));
            }
            let profile = named(door, &name).await?;
            let body = json!({
                "request_id": Uuid::new_v4(),
                "version": profile["version"],
                "username": rename.map_or(profile["username"].clone(), Value::from),
                "folder": folder.map_or(profile["folder"].clone(), Value::from),
            });
            door.ask(Ask::Edit(id(&profile)?), Some(body)).await?
        }
        ProfileCommand::Pause { names } => {
            return step(door, out, &names, Step::Pause, None).await;
        }
        ProfileCommand::Resume { names } => {
            return step(door, out, &names, Step::Resume, None).await;
        }
        ProfileCommand::Archive { names } => {
            return step(door, out, &names, Step::Archive, None).await;
        }
        ProfileCommand::Restore { names } => {
            return step(door, out, &names, Step::Restore, None).await;
        }
        ProfileCommand::Skipped { name } => {
            let profile = named(door, &name).await?;
            let posts = skipped(door, id(&profile)?).await?;
            out.tell(
                &json!({"profile": profile["username"], "posts": posts}),
                || skipped_table(&posts),
            );
            return Ok(());
        }
        ProfileCommand::Retry {
            name,
            posts,
            slide,
            smaller_than,
            since,
        } => {
            let profile = named(door, &name).await?;
            let id = id(&profile)?;
            if slide.is_some() && posts.len() != 1 {
                return Err(Failure::usage(say!("Write only one --post with --slide.")));
            }
            let mut body = json!({"request_id": Uuid::new_v4(), "posts": posts});
            if let Some(slide) = slide {
                body["slide"] = json!(slide);
            }
            if let (Some(pixels), Some(day)) = (smaller_than, since) {
                let start = day.and_time(chrono::NaiveTime::MIN);
                let since = start.and_local_timezone(chrono::Local).earliest();
                let since = since.ok_or_else(|| {
                    Failure::usage(say!("The date of --since could not be read."))
                })?;
                body["larger"] = json!({"narrower_than": pixels, "since": since.to_rfc3339()});
            }
            door.ask(Ask::Retry(id), Some(body)).await?;
            let posts = skipped(door, id).await?;
            out.tell(
                &json!({"profile": profile["username"], "posts": posts}),
                || skipped_table(&posts),
            );
            return Ok(());
        }
        ProfileCommand::Priority { name, priority } => {
            return step(door, out, &[name], Step::Priority, Some(&priority)).await;
        }
    };
    out.tell(&changed, || table(std::slice::from_ref(&changed)));
    Ok(())
}
