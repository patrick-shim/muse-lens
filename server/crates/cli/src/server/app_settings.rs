//! The settings of the apps, for all computers and for one of them.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out},
    shared::show::{self, text},
};
use muselens_core::computers::app_settings::{APP_SETTINGS, AppSetting, Kind};
use muselens_language::say;
use serde_json::{Map, Value, json};
use uuid::Uuid;

/// Leaves a setting to the value for all computers, or to the default.
const DEFAULT: &str = "default";

#[derive(clap::Args)]
pub(super) struct Where {
    /// Only this computer, by name or number. When left out, all computers
    #[arg(long)]
    computer: Option<String>,
}

#[derive(clap::Subcommand)]
pub(super) enum AppSettings {
    /// The current values of each computer, and where they come from
    List,
    /// Change one. The value is on, off, a number or a word. default takes back what was set
    Set {
        /// Name of the setting, from list
        name: String,
        /// New value
        value: String,
        #[command(flatten)]
        place: Where,
    },
    /// Who changed it when to what
    History {
        /// Name of the setting, from list
        name: String,
        #[command(flatten)]
        place: Where,
    },
    /// Go back to the value of a number in history, among the last 100
    Revert {
        /// Name of the setting, from list
        name: String,
        /// A number in history
        number: i64,
        #[command(flatten)]
        place: Where,
    },
    /// Copy the settings of one computer to another
    Copy {
        /// Computer with the settings to copy, by name or number
        from: String,
        /// Computer that gets them, by name or number
        to: String,
    },
}

fn refused(code: &'static str, why: String) -> Failure {
    Failure::new(Exit::Refused, code, why)
}

fn known(name: &str) -> Result<&'static AppSetting, Failure> {
    // As the app's own commands write it.
    AppSetting::named(&name.replace('-', "_")).ok_or_else(|| {
        let names: Vec<_> = APP_SETTINGS.iter().map(|setting| setting.name).collect();
        refused(
            "unknown_setting",
            say!(
                "There is no setting {name}. There are: {names}",
                names = names.join(", "),
                name
            ),
        )
    })
}

fn parsed(setting: &AppSetting, value: &str) -> Result<Value, Failure> {
    let (value, offers) = match setting.kind {
        _ if value == DEFAULT => return Ok(Value::Null),
        Kind::Switch => {
            let on = match value {
                "on" => json!(true),
                "off" => json!(false),
                _ => Value::Null,
            };
            (on, "on, off".to_owned())
        }
        Kind::Words(words) => (json!(value), words.join(", ")),
        Kind::Minutes(numbers) | Kind::Megabytes(numbers) | Kind::Hours(numbers) => {
            let offers: Vec<_> = numbers.iter().map(i64::to_string).collect();
            (json!(value.parse::<i64>().ok()), offers.join(", "))
        }
        Kind::OwnAddress => (
            json!(value),
            say!("the address of that computer itself (127.0.0.1 and a port)").to_owned(),
        ),
        Kind::Model => (json!(value), say!("the name of an Ollama model").to_owned()),
        Kind::CaptionComputers => {
            let value = serde_json::from_str(value).unwrap_or_default();
            let like = say!("JSON (in the form of the value in --json app-settings list)");
            (value, like.to_owned())
        }
    };
    if setting.accepts(&value) {
        return Ok(value);
    }
    Err(refused(
        "unknown_value",
        say!(
            "{name} can be: {offers}, {default}",
            name = setting.name,
            offers,
            default = DEFAULT
        ),
    ))
}

/// The caption computers in one line. `--json` has all of it.
fn computers(list: &Map<String, Value>) -> String {
    let named = |one: &Value| match one["name"].as_str() {
        Some(name) if !name.is_empty() => format!("{name} ({})", text(&one["address"])),
        _ => text(&one["address"]),
    };
    match list.get("computers").and_then(Value::as_array) {
        Some(all) if !all.is_empty() => all.iter().map(named).collect::<Vec<_>>().join(", "),
        _ => say!("None").into(),
    }
}

fn said(value: &Value) -> String {
    match value {
        Value::Null => DEFAULT.into(),
        Value::Bool(true) => "on".into(),
        Value::Bool(false) => "off".into(),
        Value::Object(list) => computers(list),
        other => text(other),
    }
}

/// By its number, or by its name. A computer that was replaced often has the name of the new
/// one, so the connected one comes first.
fn chosen<'a>(facts: &'a Value, computer: &str) -> Result<&'a Value, Failure> {
    let rows = facts["computers"].as_array().map_or(&[][..], Vec::as_slice);
    if let Some(row) = rows.iter().find(|row| row["id"] == computer) {
        return Ok(row);
    }
    let named: Vec<_> = rows.iter().filter(|row| row["name"] == computer).collect();
    let connected: Vec<_> = named
        .iter()
        .copied()
        .filter(|row| row["connected"] == true)
        .collect();
    match (&connected[..], &named[..]) {
        ([one], _) | ([], [one]) => Ok(one),
        _ => Err(refused(
            "unknown_computer",
            say!(
                "There is no computer {computer}, or more than one. Use its number from computers list.",
                computer
            ),
        )),
    }
}

fn table(facts: &Value) -> String {
    let mut rows = Vec::new();
    let mut add = |name: &Value, connected: bool, settings: &Value| {
        for setting in APP_SETTINGS {
            let held = &settings[setting.name];
            let from = match held["from"].as_str() {
                Some("computer") => say!("This computer"),
                Some("all") => say!("All computers"),
                Some("default") => say!("Default"),
                // A server of another version.
                _ => continue,
            };
            let name = text(name)
                + if connected {
                    ""
                } else {
                    say!(" (not connected)")
                };
            rows.push(
                json!({"computer": name, "name": setting.name, "words": setting.words(),
                "value": said(&held["value"]), "from": from}),
            );
        }
    };
    add(&json!(say!("All computers")), true, &facts["all"]);
    for row in facts["computers"].as_array().into_iter().flatten() {
        add(&row["name"], row["connected"] == true, &row["settings"]);
    }
    show::table(
        &[
            (say!("Computer"), &|row| text(&row["computer"])),
            (say!("Setting"), &|row| text(&row["name"])),
            (say!("Value"), &|row| text(&row["value"])),
            (say!("Set for"), &|row| text(&row["from"])),
            (say!("Meaning"), &|row| text(&row["words"])),
        ],
        &rows,
    )
}

async fn change(
    server: &Server,
    computer: Option<&str>,
    settings: Map<String, Value>,
    out: &Out,
) -> Done {
    let mut body = json!({"request_id": Uuid::new_v4(), "settings": settings});
    if let Some(id) = computer {
        body["computer"] = id.into();
    }
    let facts = server
        .to(routes::APP_SETTINGS_CHANGE)
        .json(body)
        .done()
        .await?;
    out.tell(&facts, || table(&facts));
    Ok(())
}

async fn changes(
    server: &Server,
    computer: Option<&str>,
    setting: &AppSetting,
) -> Result<Vec<Value>, Failure> {
    let place = computer
        .map(|id| format!("&computer={id}"))
        .unwrap_or_default();
    let mut facts = server
        .to(routes::APP_SETTINGS_HISTORY)
        .query(&format!("?name={}{place}", setting.name))
        .done()
        .await?;
    match facts["changes"].take() {
        Value::Array(changes) => Ok(changes),
        _ => Ok(Vec::new()),
    }
}

pub(super) async fn run(server: &Server, command: AppSettings, out: &Out) -> Done {
    let facts = server.to(routes::APP_SETTINGS).done().await?;
    let id = |place: &Where| match &place.computer {
        Some(computer) => chosen(&facts, computer).map(|row| row["id"].as_str()),
        None => Ok(None),
    };
    match command {
        AppSettings::List => {
            out.tell(&facts, || table(&facts));
            Ok(())
        }
        AppSettings::Set { name, value, place } => {
            let setting = known(&name)?;
            let value = parsed(setting, &value)?;
            let settings = Map::from_iter([(setting.name.to_owned(), value)]);
            change(server, id(&place)?, settings, out).await
        }
        AppSettings::History { name, place } => {
            let changes = changes(server, id(&place)?, known(&name)?).await?;
            // Computers have names, and the record has their numbers.
            let by = |row: &Value| {
                let by = text(&row["by"]);
                chosen(&facts, &by).map_or(by, |row| text(&row["name"]))
            };
            out.tell(&json!({"changes": changes}), || {
                show::table(
                    &[
                        (say!("Number"), &|row| text(&row["number"])),
                        (say!("Value"), &|row| said(&row["value"])),
                        (say!("At"), &|row| text(&row["at"])),
                        (say!("Changed by"), &by),
                    ],
                    &changes,
                )
            });
            Ok(())
        }
        AppSettings::Revert {
            name,
            number,
            place,
        } => {
            let setting = known(&name)?;
            let id = id(&place)?;
            let changes = changes(server, id, setting).await?;
            let there = changes
                .iter()
                .find(|row| row["number"] == number)
                .ok_or_else(|| {
                    refused(
                        "unknown_change",
                        say!(
                            "Change {number} is not among the last 100. Look at history.",
                            number
                        ),
                    )
                })?;
            let settings = Map::from_iter([(setting.name.to_owned(), there["value"].clone())]);
            change(server, id, settings, out).await
        }
        AppSettings::Copy { from, to } => {
            let (from, to) = (chosen(&facts, &from)?, chosen(&facts, &to)?);
            // What the first one has not of its own, the other one gives up too.
            let settings = APP_SETTINGS
                .iter()
                .map(|setting| {
                    let held = &from["settings"][setting.name];
                    let own = held["from"] == "computer";
                    let value = if own {
                        held["value"].clone()
                    } else {
                        Value::Null
                    };
                    (setting.name.to_owned(), value)
                })
                .collect();
            change(server, to["id"].as_str(), settings, out).await
        }
    }
}
