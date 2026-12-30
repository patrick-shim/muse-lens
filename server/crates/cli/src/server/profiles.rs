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
    let profile = &known(server, &names).await?[0];
    let kept = |changed: Option<String>, name: &str| {
        changed.unwrap_or_else(|| match &profile[name] {
            Value::String(text) => text.clone(),
            Value::Null => String::new(),
            value => value.to_string(),
        })
    };
    let overrides = change
        .overrides
        .unwrap_or_else(|| match &profile["overrides"] {
            Value::Null => "{}".into(),
            value => value.to_string(),
        });
    server
        .to(routes::PROFILE_SETTINGS)
        .id(&profile["id"].to_string())
        .form([
            ("username", kept(None, "username")),
            ("folder", kept(None, "folder")),
            ("enabled", kept(None, "enabled")),
            (
                "display_order",
                kept(change.order.map(|n| n.to_string()), "display_order"),
            ),
            (
                "selection_weight",
                kept(change.weight.map(|n| n.to_string()), "selection_weight"),
            ),
            ("row_version", kept(None, "row_version")),
            ("overrides_json", overrides),
        ])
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
    let selection = Value::from(selection).to_string();
    let plan = server
        .to(routes::PROFILE_DELETE_PLAN)
        .form([("selection_json", &selection)])
        .send()
        .await?;
    if plan.status == 409 && plan.facts["can_delete"] == false {
        return Err(Failure::new(
            Exit::Refused,
            "unfinished_jobs",
            say!("A profile with a collection that has not ended cannot be deleted. End it first with jobs cancel."),
        )
        .with(json!({"profiles": plan.facts["profiles"]})));
    }
    let plan = plan.done()?;
    agreed(
        yes,
        say!(
            "This deletes the registration of {count} profile.|This deletes the registration of {count} profiles.",
            count = names.len()
        ),
        json!({"profiles": plan["profiles"]}),
    )?;
    let removed = server
        .to(routes::PROFILE_DELETE)
        .form([
            ("selection_json", selection.as_str()),
            ("confirm", "delete_profiles"),
        ])
        .done()
        .await?;
    out.tell(&json!({"deleted": removed["profiles"]}), || {
        say!("The registration of {count} profile was deleted.|The registration of {count} profiles was deleted.", count = names.len())
    });
    Ok(())
}
