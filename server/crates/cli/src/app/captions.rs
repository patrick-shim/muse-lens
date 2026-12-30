//! `app captions`: the computers that write captions, and what they could not write.
use super::App;
use crate::{
    outcome::{Done, Exit, Failure},
    shared::show::{self, text},
};
use muselens_core::base::situations::Situation;
use muselens_language::say;
use serde_json::{Value, json};

#[derive(clap::Subcommand)]
pub(super) enum Captions {
    /// The computers and how they are
    Show,
    /// Begin on this computer: find Ollama, install the caption program and turn it on
    Setup {
        /// Model to use. When left out, the one that fits this computer best
        #[arg(long)]
        model: Option<String>,
    },
    /// Add a computer
    Save {
        /// Place 0, 1 or 2
        #[arg(value_parser = clap::value_parser!(u8).range(0..=2))]
        slot: u8,
        /// http://name:port
        #[arg(long)]
        address: String,
        /// Model to use
        #[arg(long)]
        model: String,
    },
    /// Remove a computer
    Remove {
        /// Place 0, 1 or 2
        #[arg(value_parser = clap::value_parser!(u8).range(0..=2))]
        slot: u8,
    },
    /// Use a computer that is in the settings of the server but not in use yet, and send
    /// photos to it
    Accept {
        /// Address as show tells it
        address: String,
    },
    /// Do not use that computer, and take it out of the settings
    Decline {
        /// Address as show tells it
        address: String,
    },
    /// Use another computer when one photo takes longer than this, in seconds
    Limit {
        /// Seconds
        #[arg(value_parser = clap::value_parser!(u16).range(1..=300), required_unless_present = "none")]
        seconds: Option<u16>,
        /// No limit
        #[arg(long, conflicts_with = "seconds")]
        none: bool,
    },
    /// Who writes: auto lets the app choose, own is only this computer, chosen is only the
    /// given places in their order
    Choice {
        /// Who writes
        #[arg(value_parser = ["auto", "own", "chosen"])]
        mode: String,
        /// Places to use with chosen, for example 1,0
        #[arg(long, value_delimiter = ',', value_parser = clap::value_parser!(u8).range(0..=3),
            required_if_eq("mode", "chosen"))]
        order: Vec<u8>,
    },
    /// Give a computer a name. Without a name, the one that it has is removed
    Name {
        /// Place, from show
        slot: u8,
        /// Name to give
        name: Option<String>,
    },
    /// Measure a computer again now
    Check,
    /// Read the state again
    Refresh,
    /// Try the photos that got no caption again. Without numbers, all of them
    Retry {
        /// Number under "Photo" in show
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        photos: Vec<i64>,
    },
}

impl App<'_> {
    pub(super) async fn captions(&self, command: Captions) -> Done {
        match command {
            Captions::Show => {}
            Captions::Setup { model } => {
                let mut command = json!({"type": "caption-setup"});
                if let Some(model) = model {
                    command["model"] = json!(model);
                }
                self.command(command).await?;
            }
            Captions::Save {
                slot,
                address,
                model,
            } => {
                self.command(
                    json!({"type": "caption-save", "slot": slot, "address": address,
                    "model": model}),
                )
                .await?;
            }
            Captions::Remove { slot } => {
                self.command(json!({"type": "caption-remove", "slot": slot}))
                    .await?;
            }
            Captions::Accept { address } => {
                let view = self.view().await?;
                // With the model that `show` tells, as another one may come any time.
                let model = view["engine"]["captionOffers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|offer| offer["address"] == address.as_str())
                    .map(|offer| &offer["model"])
                    .ok_or_else(|| {
                        let why =
                            say!("There is no computer with that address. Look at captions show.");
                        Failure::new(Exit::Refused, "not_found", why)
                    })?;
                self.command(json!({"type": "caption-accept", "address": address, "model": model}))
                    .await?;
            }
            Captions::Decline { address } => {
                self.command(json!({"type": "caption-decline", "address": address}))
                    .await?;
            }
            Captions::Limit { seconds, .. } => {
                self.command(json!({"type": "caption-limit", "seconds": seconds}))
                    .await?;
            }
            Captions::Choice { mode, order } => {
                self.command(json!({"type": "caption-choice", "mode": mode, "order": order}))
                    .await?;
            }
            Captions::Name { slot, name } => {
                let view = self.view().await?;
                let computers = view["engine"]["captions"]["computers"].as_array();
                let address = computers
                    .into_iter()
                    .flatten()
                    .find(|computer| computer["slot"] == slot && computer["address"] != "")
                    .map(|computer| &computer["address"])
                    .ok_or_else(|| {
                        Failure::new(
                            Exit::Refused,
                            "not_found",
                            say!("There is no computer at that place."),
                        )
                    })?;
                let name = name.unwrap_or_default();
                self.command(json!({"type": "caption-name", "address": address, "name": name}))
                    .await?;
            }
            Captions::Check => self.command(json!({"type": "caption-check"})).await?,
            Captions::Refresh => self.command(json!({"type": "caption-refresh"})).await?,
            Captions::Retry { photos } => {
                let photos = (!photos.is_empty()).then_some(photos);
                self.command(json!({"type": "caption-retry", "photos": photos}))
                    .await?;
            }
        }
        let mut view = self.view().await?;
        let known = |view: &Value| {
            ["captions", "captionSetup"]
                .iter()
                .any(|part| view["engine"][part].is_object())
        };
        // Before the first setup the app looks for what is here only when it is asked, which the
        // screen does by itself.
        if !known(&view) {
            self.command(json!({"type": "caption-refresh"})).await?;
            view = self.view().await?;
        }
        let captions = &view["engine"]["captions"];
        let setup = &view["engine"]["captionSetup"];
        let offers = &view["engine"]["captionOffers"];
        let told = |mut facts: Value| {
            if offers.is_array() {
                facts["offers"] = offers.clone();
            }
            facts
        };
        if captions.is_null() && setup.is_object() {
            let facts = told(json!({"setup": setup}));
            self.out.tell(&facts, || first(setup) + &offered(offers));
            return Ok(());
        }
        if captions.is_null() {
            return Err(Failure::new(
                Exit::Refused,
                "not_known",
                say!(
                    "The app does not know the caption computers yet. Try again once it is connected to the server."
                ),
            ));
        }
        self.out.tell(&told(captions.clone()), || {
            let rows = captions["computers"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            show::table(
                &[
                    (say!("Place"), &|row| text(&row["slot"])),
                    (say!("Name"), &|row| text(&row["name"])),
                    (say!("Address"), &|row| text(&row["address"])),
                    (say!("Model"), &|row| text(&row["model"])),
                    (say!("State"), &|row| text(&row["status"])),
                    (say!("Turn"), &|row| text(&row["place"])),
                ],
                &rows,
            ) + &using(captions)
                + &say!("Who writes: {mode}\nLimit in seconds: {limit}\nPhotos waiting: {waiting}\nPhotos without a caption: {failed}\n", mode = text(&captions["mode"]), limit = text(&captions["limit"]), waiting = text(&captions["waiting"]), failed = text(&captions["given_up_total"]))
                + &given_up(captions)
                + &no_server(captions)
                + &offered(offers)
        });
        Ok(())
    }
}

/// The computer that writes now, or is next, with its model.
fn using(captions: &Value) -> String {
    super::watch::caption_use(captions)
        .map(|words| say!("Now: {words}\n", words))
        .unwrap_or_default()
}

/// The computers of the setting that this app does not use yet.
fn offered(offers: &Value) -> String {
    let Some(offers) = offers.as_array().filter(|offers| !offers.is_empty()) else {
        return String::new();
    };
    let lines: String = offers
        .iter()
        .map(|offer| {
            let [name, address, model] = ["name", "address", "model"].map(|key| text(&offer[key]));
            say!(
                "  {address} (name {name}, model {model})\n",
                address,
                name,
                model
            )
        })
        .collect();
    say!(
        "Computers or models in the settings of the server that are not in use yet:\n{lines}To use one: `muselens app captions accept ADDRESS`, not to use it: `decline ADDRESS`\n",
        lines
    )
}

/// What the first setup found, and how to begin.
fn first(setup: &Value) -> String {
    if let Some(missing) = setup["state"].as_str().and_then(Situation::named) {
        let words = missing.words();
        return format!("{}. {}\n", words.title, words.here().unwrap_or_default());
    }
    let models: Vec<_> = setup["models"].as_array().into_iter().flatten().collect();
    say!(
        "It has not begun yet. Begin with `muselens app captions setup`.\nModels to use: {models}\n",
        models = models.into_iter().map(text).collect::<Vec<_>>().join(", ")
    )
}

/// The program that writes captions cannot reach the server.
fn no_server(captions: &Value) -> String {
    if captions["no_server"] != true {
        return String::new();
    }
    let words = Situation::CaptionsNoServer.words();
    let you_can = words.here().unwrap_or_default();
    format!("{}. {} {you_can}\n", words.title, words.doing)
}

/// The photos that no computer could write a caption for, each with its reason.
fn given_up(captions: &Value) -> String {
    let rows = captions["given_up"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        return String::new();
    }
    show::table(
        &[
            (say!("Photo"), &|row| text(&row["id"])),
            (say!("Reason"), &|row| text(&row["reason"])),
            (say!("Last text"), &|row| text(&row["text"])),
        ],
        &rows,
    )
}
