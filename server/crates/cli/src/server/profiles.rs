//! Profiles through the administration, and what only the administration knows of them.
use super::{
    client::Server,
    routes::{self, Route},
};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    shared::{
        profiles::{Ask, Door, Step},
        show::{self, text},
    },
};
use muselens_language::say;
use muselens_terminal::Consent;
use serde_json::{Value, json};
use uuid::Uuid;

impl Door for Server {
    async fn ask(&self, ask: Ask, body: Option<Value>) -> Result<Value, Failure> {
        let step = |step| -> Route {
            match step {
                Step::Pause => routes::PROFILE_PAUSE,
                Step::Resume => routes::PROFILE_RESUME,
                Step::Archive => routes::PROFILE_ARCHIVE,
                Step::Restore => routes::PROFILE_RESTORE,
                Step::Priority => routes::PROFILE_PRIORITY,
            }
        };
        let request = match ask {
            Ask::Find(query) => self.to(routes::PROFILES).query(&query),
            Ask::Add => self.to(routes::PROFILE_ADD),
            Ask::Edit(id) => self.to(routes::PROFILE_EDIT).id(&id.to_string()),
            Ask::Skipped(id, query) => self
                .to(routes::PROFILE_SKIPPED)
                .id(&id.to_string())
                .query(&query),
            Ask::Retry(id) => self.to(routes::PROFILE_RETRY).id(&id.to_string()),
            Ask::Step(id, which) => self.to(step(which)).id(&id.to_string()),
        };
        match body {
            Some(body) => request.json(body).done().await,
            None => request.done().await,
        }
    }
}

#[derive(clap::Args)]
pub struct Settings {
    /// Name of the profile
    name: String,
    /// Order in the list and in collecting
    #[arg(long)]
    order: Option<u32>,
    /// Weight of being chosen
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=1000))]
    weight: Option<u32>,
    /// Rules of this profile alone, as one JSON object
    #[arg(long)]
    overrides: Option<String>,
}

/// The records of these names, or all of them.
async fn known(server: &Server, names: &[String]) -> Result<Vec<Value>, Failure> {
    let mut facts = server.to(routes::PROFILE_RECORDS).done().await?;
    let Value::Array(all) = facts["profiles"].take() else {
        return Err(Failure::unexpected(say!("The profile could not be read.")));
    };
    if names.is_empty() {
        return Ok(all);
    }
    names
        .iter()
        .map(|name| {
            let name = name.trim_start_matches('@').to_lowercase();
            all.iter()
                .find(|profile| profile["username"].as_str() == Some(&name))
                .cloned()
                .ok_or_else(|| {
                    Failure::new(
                        Exit::Refused,
                        "unknown_profile",
                        say!("There is no profile @{name}.", name),
                    )
                })
        })
        .collect()
}

pub(super) async fn records(server: &Server, names: &[String], out: &Out) -> Done {
    let found = known(server, names).await?;
    out.tell(&json!({"profiles": found}), || {
        show::table(
            &[
                (say!("Number"), &|row| text(&row["id"])),
                (say!("Profile"), &|row| text(&row["username"])),
                (say!("Folder"), &|row| text(&row["folder"])),
                (say!("On"), &|row| text(&row["enabled"])),
                (say!("Removed at"), &|row| text(&row["archived_at"])),
                (say!("Order"), &|row| text(&row["display_order"])),
                (say!("Weight"), &|row| text(&row["selection_weight"])),
                (say!("Own rules"), &|row| text(&row["overrides"])),
            ],
            &found,
        )
    });
    Ok(())
}

pub(super) async fn settings(server: &Server, change: Settings, out: &Out) -> Done {
    if change.order.is_none() && change.weight.is_none() && change.overrides.is_none() {
        return Err(Failure::usage(say!(
            "Add one of --order, --weight or --overrides."
        )));
    }
    let names = [change.name];
    let mut profile = known(server, &names).await?.remove(0);
    let overrides = match change.overrides {
        Some(text) => serde_json::from_str(&text)
            .map_err(|_| Failure::usage(say!("Give --overrides one JSON value.")))?,
        None => match profile["overrides"].take() {
            Value::Null => json!({}),
            kept => kept,
        },
    };
    let chosen =
        |change: Option<u32>, name: &str| change.map_or_else(|| profile[name].clone(), Value::from);
    server
        .to(routes::PROFILE_SETTINGS)
        .id(&profile["id"].to_string())
        .json(json!({
            "request_id": Uuid::new_v4(),
            "username": profile["username"],
            "folder": profile["folder"],
            "enabled": profile["enabled"],
            "display_order": chosen(change.order, "display_order"),
            "selection_weight": chosen(change.weight, "selection_weight"),
            "overrides": overrides,
            "row_version": profile["row_version"],
        }))
        .done()
        .await?;
    records(server, &names, out).await
}

pub(super) async fn delete(server: &Server, names: &[String], yes: Consent, out: &Out) -> Done {
    if names.is_empty() {
        return Err(Failure::usage(say!("Write the name of a profile.")));
    }
    let selection: Vec<Value> = known(server, names)
        .await?
        .iter()
        .map(|profile| json!({"id": profile["id"], "row_version": profile["row_version"]}))
        .collect();
    let chosen = || json!({"request_id": Uuid::new_v4(), "profiles": selection});
    let plan = server
        .to(routes::PROFILE_DELETE_PLAN)
        .json(chosen())
        .done()
        .await?;
    if plan["can_delete"] != true {
        return Err(Failure::new(
            Exit::Refused,
            "unfinished_jobs",
            say!("A profile with a collection that has not ended cannot be deleted. End it first with jobs cancel."),
        )
        .with(json!({"profiles": plan["profiles"]})));
    }
    agreed(
        yes,
        say!(
            "This deletes the registration of {count} profile.|This deletes the registration of {count} profiles.",
            count = names.len()
        ),
        json!({"profiles": plan["profiles"]}),
    )?;
    server
        .to(routes::PROFILE_DELETE)
        .json(chosen())
        .done()
        .await?;
    out.tell(&json!({"deleted": plan["profiles"]}), || {
        say!("The registration of {count} profile was deleted.|The registration of {count} profiles was deleted.", count = names.len())
    });
    Ok(())
}
