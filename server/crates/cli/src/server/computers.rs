//! The connected computers, and those that ask to be connected.
use super::{client::Server, files, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    shared::{
        computer_name,
        orders::{self, Order},
        show::{self, text},
    },
};
use muselens_language::say;
use muselens_terminal::Consent;
use serde_json::{Value, json};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(clap::Subcommand)]
pub(super) enum Computers {
    /// Connected computers
    List,
    /// Computers that wait to be connected, with the six digits on their screens
    Waiting,
    /// Connect a waiting computer. First check that its screen shows the same digits
    Accept {
        /// The six digits on the screen of that computer
        digits: String,
        /// It is this computer that was connected before, or takes its place: name or
        /// number. It keeps the set and the settings, and the old computer is no longer
        /// connected
        #[arg(long, value_name = "computer", conflicts_with = "new")]
        same: Option<String>,
        /// Add it as a new computer, even when there is one with the same name
        #[arg(long)]
        new: bool,
    },
    /// Refuse a waiting computer
    Decline {
        /// The six digits
        digits: String,
    },
    /// Save the app for a new computer as a file
    Installer {
        /// For which system
        #[arg(value_parser = ["macos", "windows"])]
        system: String,
        /// File to save to
        file: PathBuf,
        /// Replace a file that is there
        #[arg(long)]
        replace: bool,
    },
    /// Make a connection code for one use instead of the address
    Code {
        /// A note of which computer it is for
        #[arg(long, default_value = "")]
        label: String,
        /// How many minutes it can be used
        #[arg(long, value_name = "minutes", default_value_t = 15, value_parser = clap::value_parser!(u32).range(1..=1440))]
        minutes: u32,
    },
    /// Change its name. The screens of the server and all apps show it by this name
    Edit {
        /// Present name or number
        computer: String,
        /// New name, up to 64 characters. It cannot be the name of another computer
        #[arg(long, value_name = "name", value_parser = computer_name)]
        rename: String,
    },
    #[command(flatten)]
    Order(Order),
    /// Disconnect it. To use it again, connect again from its app
    Revoke {
        /// Name or number
        computer: String,
        /// Give its set to this computer: name or number
        #[arg(long, value_name = "computer", conflicts_with = "sets_end")]
        sets_to: Option<String>,
        /// Drop its set, so that any computer can choose those profiles. Without either,
        /// the set stays, and this command can decide it later
        #[arg(long)]
        sets_end: bool,
        #[command(flatten)]
        yes: Consent,
    },
}

fn rows(facts: &Value) -> &[Value] {
    facts.as_array().map_or(&[], Vec::as_slice)
}
/// The one computer that `wanted` names.
fn known<'a>(
    computers: impl Iterator<Item = &'a Value>,
    wanted: &str,
) -> Result<&'a Value, Failure> {
    let known: Vec<_> = computers
        .filter(|row| row["name"] == wanted || row["id"] == wanted)
        .collect();
    let [known] = known[..] else {
        return Err(Failure::new(
            Exit::Refused,
            "unknown_computer",
            say!("There is no computer {wanted}, or more than one.", wanted),
        ));
    };
    Ok(known)
}
/// The one computer whose screen shows this number.
fn asking<'a>(facts: &'a Value, digits: &str) -> Result<&'a Value, Failure> {
    let digits: String = digits.chars().filter(|c| !c.is_whitespace()).collect();
    let waiting: Vec<_> = rows(&facts["waiting"])
        .iter()
        .filter(|row| row["digits"] == digits.as_str())
        .collect();
    let [waiting] = waiting[..] else {
        return Err(Failure::new(
            Exit::Refused,
            "unknown_request",
            say!("No computer waits with these digits. If the digits differ, do not accept it."),
        ));
    };
    Ok(waiting)
}
fn listed(facts: &Value) -> String {
    show::table(
        &[
            (say!("Name"), &|row| text(&row["name"])),
            (say!("Number"), &|row| text(&row["id"])),
            (say!("System"), &|row| text(&row["os_name"])),
            (say!("App"), &|row| text(&row["app_version"])),
            (say!("Online"), &|row| text(&row["connected"])),
            (say!("At the moment"), &|row| text(&row["said"]["words"])),
            (say!("Set"), &|row| text(&row["sets"])),
            (say!("Last"), &|row| match &row["last_seen"] {
                // It was accepted and never came, as one that gave up while the server was away.
                Value::Null => say!("Has not come yet").into(),
                seen => text(seen),
            }),
        ],
        rows(&facts["computers"]),
    )
}
fn waiting(facts: &Value) -> String {
    let address = say!(
        "Address for the app: {address}",
        address = text(&facts["address"])
    );
    if rows(&facts["waiting"]).is_empty() {
        return say!("{address}\nNo computer is waiting.", address);
    }
    let table = show::table(
        &[
            (say!("Digits"), &|row| text(&row["digits"])),
            (say!("Name"), &|row| text(&row["name"])),
            (say!("System"), &|row| text(&row["os_name"])),
            (say!("Connected before as"), &|row| {
                text(&row["known"]["name"])
            }),
            (say!("Until"), &|row| text(&row["until"])),
        ],
        rows(&facts["waiting"]),
    );
    format!("{address}\n{table}")
}

/// Asks a connected computer for something, and tells what became of it.
async fn order(server: &Server, facts: &Value, wish: Order, out: &Out) -> Done {
    let (computer, order) = wish.parts();
    let connected = rows(&facts["computers"])
        .iter()
        .filter(|row| row["connected"] == true);
    let id = known(connected, &computer)?["id"].clone();
    let body = json!({"request_id": Uuid::new_v4(), "order": order});
    server
        .to(routes::COMPUTER_ORDER)
        .id(id.as_str().unwrap_or_default())
        .json(body)
        .done()
        .await?;
    orders::answered(order, out, async || {
        let facts = server.to(routes::COMPUTERS).done().await?;
        let row = rows(&facts["computers"]).iter().find(|row| row["id"] == id);
        Ok(row.cloned().unwrap_or_default())
    })
    .await
}

pub(super) async fn run(server: &Server, command: Computers, out: &Out) -> Done {
    if let Computers::Code { label, minutes } = command {
        let facts = server
            .to(routes::COMPUTER_CODE)
            .json(
                json!({"request_id": Uuid::new_v4(), "label": label, "lifetime_minutes": minutes}),
            )
            .done()
            .await?;
        out.tell(&json!({"code": facts["code"], "minutes": minutes}), || {
            text(&facts["code"])
        });
        return Ok(());
    }
    let facts = server.to(routes::COMPUTERS).done().await?;
    let once = || json!({"request_id": Uuid::new_v4()});
    let id = |row: &Value, name: &str| row[name].as_str().unwrap_or_default().to_owned();
    match command {
        Computers::List => out.tell(&facts, || listed(&facts)),
        Computers::Waiting => out.tell(&facts, || waiting(&facts)),
        Computers::Installer {
            system,
            file,
            replace,
        } => {
            let offered = rows(&facts["installers"])
                .iter()
                .find(|row| row["os_name"] == system.as_str());
            let Some(offered) = offered else {
                return Err(Failure::new(
                    Exit::Refused,
                    "no_installer",
                    say!(
                        "The server has no installer for this system. It comes once the server has received a published version."
                    ),
                ));
            };
            let asked = server
                .to(routes::COMPUTER_INSTALLER)
                .id(&id(offered, "file"));
            let bytes = files::keep(asked, &file, replace).await?;
            let (shown, version) = (file.display().to_string(), &offered["version"]);
            out.tell(
                &json!({"system": system, "version": version, "file": shown, "bytes": bytes}),
                || {
                    say!(
                        "The app {version} was saved: {shown}",
                        version = text(version),
                        shown
                    )
                },
            );
        }
        Computers::Accept { digits, same, new } => {
            let asked = asking(&facts, &digits)?;
            let mut body = once();
            if let Some(same) = same {
                body["same"] = known(rows(&facts["computers"]).iter(), &same)?["id"].clone();
            } else if !new && !asked["known"].is_null() && asked["known"]["same_machine"] != true {
                let name = text(&asked["known"]["name"]);
                return Err(Failure::new(
                    Exit::Owner,
                    "same_or_new",
                    say!(
                        "A computer was connected before as {name}. If this is the same computer, add --same '{name}'. If it is another one, add --new.",
                        name
                    ),
                ));
            }
            let again = asked["known"]["same_machine"] == true && body["same"].is_null();
            let facts = server
                .to(routes::COMPUTER_ACCEPT)
                .id(&id(asked, "request"))
                .json(body)
                .done()
                .await?;
            out.tell(&facts, || {
                let name = text(&asked["name"]);
                if again {
                    return say!("{name} is the computer that was connected before. It is connected again with its set and settings.", name);
                }
                say!("{name} is connected.", name)
            });
        }
        Computers::Decline { digits } => {
            let asked = asking(&facts, &digits)?;
            let facts = server
                .to(routes::COMPUTER_DECLINE)
                .id(&id(asked, "request"))
                .json(once())
                .done()
                .await?;
            out.tell(&facts, || {
                say!("{name} was refused.", name = text(&asked["name"]))
            });
        }
        Computers::Edit { computer, rename } => {
            let connected = rows(&facts["computers"])
                .iter()
                .filter(|row| row["connected"] == true);
            let known = known(connected, &computer)?;
            let mut body = once();
            body["name"] = json!(rename);
            let facts = server
                .to(routes::COMPUTER_NAME)
                .id(&id(known, "id"))
                .json(body)
                .done()
                .await?;
            out.tell(&facts, || {
                say!(
                    "{name} is called {new} now.",
                    name = text(&known["name"]),
                    new = show::clean(&rename)
                )
            });
        }
        Computers::Order(wish) => order(server, &facts, wish, out).await?,
        Computers::Revoke {
            computer,
            sets_to,
            sets_end,
            yes,
        } => {
            let all = || rows(&facts["computers"]).iter();
            let connected = || all().filter(|row| row["connected"] == true);
            let mut body = once();
            if let Some(to) = &sets_to {
                body["sets_to"] = known(connected(), to)?["id"].clone();
            } else if sets_end {
                body["sets_end"] = json!(true);
            }
            // The sets of one that was disconnected before can still be given away.
            let known = if sets_end || sets_to.is_some() {
                known(all(), &computer)?
            } else {
                known(connected(), &computer)?
            };
            agreed(
                yes,
                say!("This disconnects {name}.", name = text(&known["name"])),
                json!({"computer": known}),
            )?;
            server
                .to(routes::COMPUTER_DISCONNECT)
                .id(&id(known, "id"))
                .json(body)
                .done()
                .await?;
            out.tell(&json!({"revoked": known["id"]}), || {
                say!("{name} is disconnected.", name = text(&known["name"]))
            });
        }
        Computers::Code { .. } => {}
    }
    Ok(())
}
