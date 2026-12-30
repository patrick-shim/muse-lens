//! The phones that are notified. Only a phone itself can allow it, so none is added here.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    shared::show::{self, text},
};
use muselens_language::say;
use muselens_terminal::Consent;
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(clap::Subcommand)]
pub(super) enum Phones {
    /// Devices that get alarms
    List,
    /// Send a test alarm
    Try {
        /// Name or number
        phone: String,
    },
    /// Send no more alarms to this device
    Remove {
        /// Name or number
        phone: String,
        #[command(flatten)]
        yes: Consent,
    },
}

pub(super) async fn run(server: &Server, command: Phones, out: &Out) -> Done {
    let facts = server.to(routes::PHONES).done().await?;
    let phones = facts["phones"].as_array().map_or(&[][..], Vec::as_slice);
    let change = async |route, phone: &Value| {
        server
            .to(route)
            .id(phone["id"].as_str().unwrap_or_default())
            .json(json!({"request_id": Uuid::new_v4()}))
            .done()
            .await
    };
    match command {
        Phones::List => out.tell(&json!({"phones": phones}), || {
            show::table(
                &[
                    (say!("Name"), &|row| text(&row["name"])),
                    (say!("On since"), &|row| text(&row["added_at"])),
                    (say!("Last alarm"), &|row| text(&row["reached_at"])),
                    (say!("State"), &|row| {
                        let failed = row["failed"] == true;
                        if failed {
                            say!("The last alarm did not arrive")
                        } else {
                            say!("OK")
                        }
                        .to_owned()
                    }),
                    (say!("Number"), &|row| text(&row["id"])),
                ],
                phones,
            )
        }),
        Phones::Try { phone } => {
            let phone = known(phones, &phone)?;
            change(routes::PHONE_TRY, phone).await?;
            out.tell(&json!({"tried": phone["id"]}), || {
                say!(
                    "A test alarm was sent to {name}.",
                    name = text(&phone["name"])
                )
            });
        }
        Phones::Remove { phone, yes } => {
            let phone = known(phones, &phone)?;
            let name = text(&phone["name"]);
            agreed(
                yes,
                say!("{name} gets no more alarms.", name),
                json!({"phone": phone}),
            )?;
            change(routes::PHONE_REMOVE, phone).await?;
            out.tell(&json!({"removed": phone["id"]}), || {
                say!("{name} gets no more alarms.", name)
            });
        }
    }
    Ok(())
}

fn known<'a>(phones: &'a [Value], wanted: &str) -> Result<&'a Value, Failure> {
    let found: Vec<_> = phones
        .iter()
        .filter(|row| row["name"] == wanted || row["id"] == wanted)
        .collect();
    match found[..] {
        [one] => Ok(one),
        _ => Err(Failure::new(
            Exit::Refused,
            "unknown_phone",
            say!(
                "There is no device {wanted}, or more than one. Choose it by its number when there are several.",
                wanted
            ),
        )),
    }
}
