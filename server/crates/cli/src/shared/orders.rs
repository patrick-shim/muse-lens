//! What another computer is asked to do, and what became of it.
use super::show::text;
use crate::outcome::{Done, Exit, Failure, Out};
use muselens_language::say;
use serde_json::{Value, json};
use std::time::Duration;

/// A computer looks three times a minute, and the server gives an order up after a minute and a half.
const LOOKS: u32 = 60;
const EVERY: Duration = Duration::from_secs(2);

#[derive(clap::Subcommand)]
pub(crate) enum Order {
    /// Pause collecting on that computer, as its own app would
    Pause {
        /// Name or number. Its app has to be running
        computer: String,
    },
    /// Let a paused computer continue. The collecting hours and the daily limit still hold
    Resume {
        /// Name or number. Its app has to be running
        computer: String,
    },
    /// Let the app of that computer change to the new version that it has. It stops its work
    /// and continues with it afterwards
    Update {
        /// Name or number. Its app has to be running
        computer: String,
    },
}
impl Order {
    /// The computer, and the order as the contract names it.
    pub(crate) fn parts(self) -> (String, &'static str) {
        match self {
            Self::Pause { computer } => (computer, "pause"),
            Self::Resume { computer } => (computer, "resume"),
            Self::Update { computer } => (computer, "update"),
        }
    }
}

/// Waits until the computer answered. `look` gives its row as it is now.
pub(crate) async fn answered(
    order: &str,
    out: &Out,
    look: impl AsyncFn() -> Result<Value, Failure>,
) -> Done {
    let mut row = look().await?;
    for _ in 0..LOOKS {
        if row["ordered"]["state"] != "waiting" {
            break;
        }
        tokio::time::sleep(EVERY).await;
        row = look().await?;
    }
    let (name, ordered) = (text(&row["name"]), &row["ordered"]);
    match ordered["state"].as_str() {
        Some("done") => {
            out.tell(
                &json!({"computer": row["id"], "ordered": ordered}),
                || match order {
                    "pause" => say!("{name} paused collecting.", name),
                    "resume" => say!("{name} continues.", name),
                    _ => say!("{name} began to change to the new version.", name),
                },
            );
            Ok(())
        }
        Some("refused") => Err(Failure::new(
            Exit::Refused,
            "order_refused",
            match ordered["words"].as_str() {
                Some(_) => say!(
                    "{name} could not do it. {why}",
                    why = text(&ordered["words"]),
                    name
                ),
                None => say!("{name} could not do it.", name),
            },
        )),
        _ => Err(Failure::new(
            Exit::Late,
            "order_unheard",
            say!(
                "{name} did not answer in time, so the request was dropped. Check that its app is running and try again.",
                name
            ),
        )),
    }
}
