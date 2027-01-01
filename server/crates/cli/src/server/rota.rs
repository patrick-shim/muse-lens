//! The five profiles that the server draws for each computer.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Out},
    shared::{show::text, time::shown},
};
use muselens_language::say;
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(clap::Args)]
pub(super) struct Rota {
    /// Turn the drawing on or off. Without it: which profiles each computer has now
    #[arg(value_parser = ["on", "off"])]
    mode: Option<String>,
}

pub(super) async fn run(server: &Server, asked: Rota, out: &Out) -> Done {
    let facts = match asked.mode.as_deref() {
        None => server.to(routes::ROTA).done().await?,
        Some(mode) => {
            let change = json!({"on": mode == "on"});
            let body = json!({"request_id": Uuid::new_v4(), "change": change});
            server.to(routes::ROTA_CHANGE).json(body).done().await?
        }
    };
    out.tell(&facts, || told(&facts));
    Ok(())
}

fn names(profiles: &Value) -> String {
    let all = profiles.as_array().map(Vec::as_slice).unwrap_or_default();
    let names: Vec<String> = all.iter().map(|one| text(&one["username"])).collect();
    names.join(", ")
}

fn told(facts: &Value) -> String {
    if facts["unreadable"] == true {
        return say!(
            "What the server stored of the drawn profiles cannot be read, so it draws none and each app collects as before. Turning it on or off begins anew: muselens server rota on"
        )
        .into();
    }
    if facts["on"] != true {
        return say!(
            "The server draws no profiles for the computers. Each app collects as before."
        )
        .into();
    }
    let mut lines = vec![say!(
        "The server draws {most} profiles for each computer, from {profiles} that are on. On since {since}.",
        most = facts["most"],
        profiles = facts["profiles"],
        since = shown(&facts["since"]).unwrap_or_default()
    )];
    let computers = facts["computers"].as_array();
    let computers = computers.map(Vec::as_slice).unwrap_or_default();
    if computers.is_empty() {
        lines.push(say!("No computer has asked yet.").into());
    }
    for computer in computers {
        let (name, five) = (text(&computer["name"]), names(&computer["five"]));
        let had = |one: &&Value| one["had"] == true;
        let all = computer["five"].as_array();
        let had = all.map_or(0, |all| all.iter().filter(had).count());
        let turn = &computer["turn"];
        lines.push(if computer["silent"] == true {
            say!(
                "{name}: did not ask for three days, so others may get its profiles: {five}",
                name,
                five
            )
        } else if turn.is_null() {
            say!("{name}: no profile is free for it now.", name)
        } else {
            say!(
                "{name}: collects from {profile} since {since}. Its profiles: {five}. {had} of them are done.",
                name,
                profile = text(&turn["username"]),
                since = shown(&turn["since"]).unwrap_or_default(),
                five,
                had
            )
        });
    }
    lines.join("\n")
}
