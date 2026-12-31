//! `app`: the running app on this computer, by the same requests that its screens make.
mod arguments;
mod captions;
mod channel;
mod door;
mod launch;
mod log_sending;
mod pace;
pub(crate) mod photos;
mod report;
mod schedule;
pub(crate) mod watch;
mod window;

use crate::{
    outcome::{Done, Failure, Out, agreed},
    shared::{
        logs::{self, Logs},
        orders::{self, Order},
        profiles::{Ask, Door, ProfileCommand, Step},
        show::{self, text},
    },
};
use captions::Captions;
use muselens_core::{base::situations, computers::app_folder};
use muselens_language::say;
use muselens_terminal::{Consent, Wait};
use serde_json::{Value, json};
use std::{io::Read, path::Path, path::PathBuf};

pub use arguments::*;
use door::*;
use log_sending::log_sending;
use pace::*;
use photos::*;
use schedule::ScheduleChange;

/// Where the installed app keeps its data.
pub(crate) fn usual() -> Option<PathBuf> {
    app_folder::installed()
}

/// Also while the app is closed.
fn folder_of(data: &Path, out: &Out) {
    let facts = json!({"folder": data, "used": data.is_dir()});
    out.tell(&facts, || data.display().to_string());
}

/// How long the owner has to accept a computer, and a little for the way.
const ACCEPTED: u64 = 11 * 60;

impl App<'_> {
    async fn command(&self, command: Value) -> Done {
        channel::ask(self.folder, json!({"ask": "command", "command": command})).await?;
        Ok(())
    }
    /// Turns a setting on or off, or tells how it is. `name` is that of the view.
    async fn switch(&self, what: &str, name: &str, state: Option<Switch>) -> Done {
        match state {
            Some(state) => {
                self.once(json!({"type": what, "on": state == Switch::On}))
                    .await
            }
            None => self.setting(name, "on").await,
        }
    }
    /// Chooses one of a few words, or tells which one it is.
    async fn choice(&self, what: &str, word: Option<String>) -> Done {
        match word {
            Some(word) => self.once(json!({"type": what, what: word})).await,
            None => self.setting(what, what).await,
        }
    }
    /// One setting as it is now, for a program under the name `key`.
    async fn setting(&self, name: &str, key: &str) -> Done {
        let value = self.view().await?["settings"][name].take();
        self.out.tell(&json!({key: value}), || match &value {
            Value::Bool(true) => say!("It is on.").into(),
            Value::Bool(false) => say!("It is off.").into(),
            Value::Number(minutes) if minutes.as_u64() == Some(0) => {
                say!("off: it never minimizes by itself.").into()
            }
            Value::Number(minutes) => {
                say!("It minimizes after {minutes} minutes without use.", minutes)
            }
            Value::String(theme) => match theme.as_str() {
                "en" => say!("en: English.").into(),
                "ko" => say!("ko: Korean.").into(),
                "system" => say!("system: like the settings of the computer.").into(),
                "light" => say!("light: bright colors.").into(),
                "dark" => say!("dark: dark colors.").into(),
                _ => text(&value),
            },
            _ => {
                say!("The app did not tell. Check that the app and muselens have the same version.")
                    .into()
            }
        });
        Ok(())
    }
    /// Asks for something that is over with the answer.
    async fn once(&self, command: Value) -> Done {
        self.command(command).await?;
        self.said().await
    }
    async fn disconnect(&self, yes: Consent) -> Done {
        agreed(
            yes,
            say!(
                "This takes the computer off the server. To use it again, it has to be accepted on the server again."
            ),
            Value::Null,
        )?;
        self.once(json!({"type": "disconnect"})).await
    }
    /// Asks another computer for something, and tells what became of it.
    async fn order(&self, wish: Order) -> Done {
        let (computer, order) = wish.parts();
        let all = async || {
            let mut answer = channel::ask(self.folder, json!({"ask": "computers"})).await?;
            Ok::<_, Failure>(answer["computers"].take())
        };
        let id = watch::other_computer(&all().await?, &computer)?;
        self.command(json!({"type": "order-computer", "computer": id, "order": order}))
            .await?;
        orders::answered(order, self.out, async || {
            Ok(watch::computer(&all().await?, &id)
                .cloned()
                .unwrap_or_default())
        })
        .await
    }
    async fn computer_name(&self, name: Option<String>) -> Done {
        if let Some(name) = name {
            return self
                .once(json!({"type": "computer-name", "name": name}))
                .await;
        }
        let mut answer = channel::ask(self.folder, json!({"ask": "computers"})).await?;
        let name = watch::own_name(&answer["computers"].take());
        self.out.tell(&json!({"name": name}), || match &name {
            Some(name) => show::clean(name),
            None => say!("The server did not name this computer.").into(),
        });
        Ok(())
    }
    async fn switch_account(&self, yes: Consent) -> Done {
        agreed(
            yes,
            say!(
                "This signs you out of Instagram. To sign in again, you have to do it yourself in the window of the app."
            ),
            Value::Null,
        )?;
        let request = json!({"ask": "command", "command": {"type": "switch-account"},
            "confirmed": true});
        channel::ask(self.folder, request).await?;
        self.said().await
    }
    /// A request was taken: tells it, with what the app says about it.
    async fn said(&self) -> Done {
        let view = self.view().await?;
        self.out.tell(
            &json!({"done": true, "said": view["said"], "run": view["run"]}),
            || match &view["said"] {
                Value::Null => say!("Done.").into(),
                said => text(said),
            },
        );
        Ok(())
    }
    async fn view(&self) -> Result<Value, Failure> {
        let mut answer = channel::ask(self.folder, json!({"ask": "view"})).await?;
        Ok(answer["view"].take())
    }
    async fn choose(&self, profile: Option<String>) -> Done {
        self.command(match profile {
            Some(name) => {
                json!({"type": "select-profile", "name": name})
            }
            None => json!({"type": "all-profiles"}),
        })
        .await
    }
    /// Asks for work, and waits for its end when that is wanted.
    async fn work(&self, command: Value, wait: Wait) -> Done {
        self.command(command).await?;
        if wait.wait {
            watch::wait(self.folder, wait.timeout, true, self.out).await
        } else {
            self.said().await
        }
    }
    /// Ends work safely, which finishes the photos at hand first.
    async fn halt(&self, kind: &str) -> Done {
        self.command(json!({"type": kind})).await?;
        let still = |view: &Value| (view["run"]["state"] != "working").then_some(Ok(()));
        watch::until(self.folder, 120, still).await?;
        self.said().await
    }
    /// What was judged to draw the line by. Whoever waited for a trial that ended early by
    /// itself hears of a failure, with what was judged until then.
    async fn trial(&self, from: Option<f64>, waited: bool) -> Done {
        let mut request = json!({"ask": "trial"});
        if let Some(from) = from {
            request["from"] = json!(from);
        }
        let mut found = channel::ask(self.folder, request).await?;
        if let Some(fields) = found.as_object_mut() {
            fields.remove("ok");
        }
        let trial = &found["trial"];
        let why = trial["why"].as_str();
        let said = || {
            if trial.is_null() {
                return say!("Nothing was checked yet. Begin with muselens app photo-trial start.")
                    .into();
            }
            let counts = &found["counts"];
            let mut words = why.map_or_else(String::new, |why| {
                let words = situations::Trial::named(why)
                    .unwrap_or(situations::Trial::Failed)
                    .words();
                let next = words.here().unwrap_or_default();
                format!("{}. {} {next}\n", words.title, words.doing)
            });
            if counts.is_null() {
                return words
                    + say!(
                        "The current score of the server is not known yet, so they could not be compared."
                    );
            }
            let state = match (
                trial["state"] == "looking",
                trial["stopped"] == true || why.is_some(),
            ) {
                (true, _) => say!("Checking."),
                (_, true) => say!("It stopped before the end."),
                _ => say!("All were seen."),
            };
            words += &say!(
                "{state} Photos checked: {judged} (not opened: {skipped}). With those seen while collecting lately: {all}.\nWith the current score (from {from}) it saves {now}",
                state,
                judged = trial["judged"],
                skipped = trial["skipped"],
                all = counts["all"],
                from = found["line"]["now"],
                now = counts["now"]
            );
            if let Some(from) = from {
                words += &say!(
                    ", {count} from {from} on\nTo change it: muselens app photo-choice any_trace --from {from}",
                    count = counts["next"],
                    from
                );
            }
            words
        };
        match why {
            Some(why) if waited => Err(Failure::refused(why, said()).with(json!({"trial": found}))),
            _ => {
                self.out.tell(&found, said);
                Ok(())
            }
        }
    }
    /// The connection to the server once it is known. The number to compare is told meanwhile.
    /// `asked`: a new connection was asked for, and an old one that still stands is no answer.
    async fn connected(&self, seconds: u64, asked: bool) -> Done {
        let told = std::cell::Cell::new(false);
        let settled = |view: &Value| {
            let engine = &view["engine"];
            let joining = &engine["joining"];
            if let Some(digits) = joining["digits"].as_str().filter(|_| !told.replace(true)) {
                self.out.tell(&json!({"digits": digits}), || {
                    say!("The digits are {digits}. Accept the same digits under 'Computers' on the screens of the server to connect.\nWith the command line: muselens server computers accept {digits}", digits)
                });
            }
            match engine["connection"].as_str() {
                Some("checking") => None,
                _ if joining["busy"] == true => None,
                Some("connected") | None if !asked || !joining["problem"].is_string() => {
                    Some(Ok(()))
                }
                _ => {
                    let why = joining["problem"]
                        .as_str()
                        .map(str::to_owned)
                        .or_else(|| show::situation(&engine["trouble"]))
                        .unwrap_or_else(|| say!("It is not connected to a server.").into());
                    Some(Err(Failure::refused("not_connected", why)))
                }
            }
        };
        let view = watch::until(self.folder, seconds, settled).await?;
        let engine = &view["engine"];
        let address = &engine["joining"]["server"];
        let moved = asked && engine["joining"]["moved"] == true;
        let facts = json!({"connection": engine["connection"], "address": address,
            "moved": moved, "server": view["serverVersion"]});
        self.out.tell(&facts, || match address.as_str() {
            Some(address) if moved => say!("It uses the new address of the server now ({address}). It is the server that it was connected to, so it does not have to be accepted again.", address),
            Some(address) if !address.is_empty() => say!("It is connected to the server ({address}).", address),
            _ => say!("It is connected to the server.").into(),
        });
        Ok(())
    }
}

pub async fn run(arguments: AppArguments, out: &Out) -> Done {
    let folder = arguments
        .folder()
        .ok_or_else(|| Failure::usage(say!("Write the data folder of the app with --data.")))?;
    let folder = folder.as_path();
    let app = App { folder, out };
    match arguments.command {
        Command::Start(options) => {
            let now = || arguments.data.clone().or_else(usual);
            launch::start(folder, now, options, out).await
        }
        Command::Quit => launch::quit(folder, out).await,
        Command::Open { screen } => {
            let mut request = json!({"ask": "open"});
            if let Some(screen) = screen {
                request["screen"] = json!(screen);
            }
            channel::ask(folder, request).await?;
            out.tell(&json!({"done": true}), || {
                say!("The window was opened.").into()
            });
            Ok(())
        }
        Command::Window { what: Window::Show } => app.window().await,
        Command::Window { what } => app.move_window(what).await,
        Command::Status { watch } => watch::status(folder, watch, out).await,
        Command::Wait { timeout } => watch::wait(folder, timeout, false, out).await,
        Command::Choose(choice) => {
            app.choose(choice.profile).await?;
            app.said().await
        }
        Command::Collect {
            mut profiles,
            all,
            switch,
            rest,
            wait,
        } => {
            let mut seen = std::collections::BTreeSet::new();
            profiles.retain(|name| seen.insert(name.clone()));
            if rest {
                let was = app.view().await?["engine"]["chosen"]["left"].take();
                let was = if was.is_array() { was } else { json!([]) };
                let command = json!({"type": "change-chosen", "names": profiles, "was": was});
                return app.work(command, wait).await;
            }
            if profiles.len() > 1 {
                let mut command = json!({"type": "collect-chosen", "names": profiles});
                if switch {
                    command["switch"] = json!(true);
                }
                return app.work(command, wait).await;
            }
            let profile = profiles.pop();
            if switch {
                return app
                    .work(json!({"type": "switch-profile", "name": profile}), wait)
                    .await;
            }
            if profile.is_some() || all {
                app.choose(profile).await?;
            }
            app.work(json!({"type": "collect"}), wait).await
        }
        Command::Pause => app.halt("pause").await,
        Command::Stop => app.halt("stop").await,
        Command::Resume { wait } => app.work(json!({"type": "resume"}), wait).await,
        Command::Retry { wait } => app.work(json!({"type": "retry"}), wait).await,
        Command::CancelWait => app.once(json!({"type": "cancel-wait"})).await,
        Command::Instagram { done } => {
            let kind = if done {
                "close-instagram"
            } else {
                "open-instagram"
            };
            app.once(json!({"type": kind})).await
        }
        Command::Connect { stop: true, .. } => app.once(json!({"type": "enroll-stop"})).await,
        Command::Connect {
            address,
            code_file,
            name,
            ..
        } => {
            let code = match (address, code_file) {
                (_, Some(file)) => code(&file)?,
                (address, None) => address.unwrap_or_default().trim().to_owned(),
            };
            let name = match name {
                Some(name) => json!(name),
                None => app.view().await?["engine"]["joining"]["computer"].take(),
            };
            app.command(json!({"type": "enroll", "code": code, "computer": name}))
                .await?;
            app.connected(ACCEPTED, true).await
        }
        Command::Check => {
            app.command(json!({"type": "check-connection"})).await?;
            app.connected(60, false).await
        }
        Command::Disconnect { yes } => app.disconnect(yes).await,
        Command::ComputerName { name } => app.computer_name(name).await,
        Command::SwitchAccount { yes } => app.switch_account(yes).await,
        Command::Profiles(command) => crate::shared::profiles::run(&app, command, out).await,
        Command::Captions(command) => app.captions(command).await,
        Command::PhotoChoice { choice: None, .. } => app.photo_choice().await,
        Command::PhotoChoice { choice, from } => app.choose_photos(choice, from).await,
        Command::Speed(change) => app.speed(change).await,
        Command::Hours(change) => app.hours(change).await,
        Command::Schedule(change) => app.schedule(change).await,
        Command::PhotoTrial(trial) => photo_trial(&app, trial).await,
        Command::Dropped { profile } => dropped_photos(folder, profile, out).await,
        Command::AutoResume { state } => app.switch("auto-resume", "autoResume", state).await,
        Command::Notify { state } => app.switch("notify", "notify", state).await,
        Command::StartMinimized { state } => {
            app.switch("start-minimized", "startMinimized", state).await
        }
        Command::AutoMinimize { minutes: None } => app.setting("autoMinimize", "minutes").await,
        Command::AutoMinimize {
            minutes: Some(minutes),
        } => {
            let minutes: u8 = minutes.parse().unwrap_or(0);
            app.once(json!({"type": "auto-minimize", "minutes": minutes}))
                .await
        }
        Command::DetailedTracing { state } => {
            app.switch("detailed-tracing", "detailedTracing", state)
                .await
        }
        Command::LogSending {
            state,
            level,
            keep_mb,
        } => log_sending(&app, state, level, keep_mb).await,
        Command::Ticker { state } => app.switch("ticker", "ticker", state).await,
        Command::Machine => now(folder, "machine", "reading", watch::machine, out).await,
        Command::Computers { order: None } => {
            now(folder, "computers", "computers", watch::computers, out).await
        }
        Command::Computers { order: Some(wish) } => app.order(wish).await,
        Command::Faces => faces(folder, out).await,
        Command::Health => {
            let view = app.view().await?;
            out.tell(&view["health"], || watch::health(&view["health"]));
            Ok(())
        }
        Command::Report { show: true } => app.once(json!({"type": "report"})).await,
        Command::Report { show: false } => report::run(folder, out).await,
        Command::Update(Update::Show) => {
            let view = app.view().await?;
            let facts: Value = [
                "version",
                "build",
                "made",
                "notes",
                "serverVersion",
                "serverBuild",
                "serverMade",
                "databaseVersion",
                "update",
                "updates",
            ]
            .into_iter()
            .map(|name| (name.to_owned(), view[name].clone()))
            .collect::<serde_json::Map<_, _>>()
            .into();
            out.tell(&facts, || watch::version(&facts));
            Ok(())
        }
        Command::Update(Update::Look) => app.once(json!({"type": "update-look"})).await,
        Command::Update(Update::Install) => app.once(json!({"type": "update-now"})).await,
        Command::Language { language } => app.choice("language", language).await,
        Command::Theme { theme } => app.choice("theme", theme).await,
        Command::Gallery => {
            app.once(json!({"type": "server-screen", "screen": "gallery"}))
                .await
        }
        Command::ServerScreen { screen } => {
            app.once(json!({"type": "server-screen", "screen": screen}))
                .await
        }
        Command::FilesSeen => app.once(json!({"type": "files-seen"})).await,
        Command::Dismiss => app.once(json!({"type": "dismiss"})).await,
        Command::Folder => {
            folder_of(folder, out);
            Ok(())
        }
        Command::Logs(logs) => {
            let ended = |entry: &muselens_logs::Entry| entry.fields["code"] == "app_ended";
            logs::run(
                logs,
                &muselens_core::computers::app_folder::logs(folder),
                out,
                ended,
            )
            .await
        }
    }
}

/// What the app finds out at once when it is asked, and is not part of what it shows.
async fn now(
    folder: &Path,
    ask: &str,
    answer: &str,
    words: fn(&Value) -> String,
    out: &Out,
) -> Done {
    let found = channel::ask(folder, json!({"ask": ask})).await?[answer].take();
    out.tell(&json!({answer: found}), || words(&found));
    Ok(())
}

/// Where the pictures of the profiles are from.
async fn faces(folder: &Path, out: &Out) -> Done {
    let mut found = channel::ask(folder, json!({"ask": "faces"})).await?;
    let (told, faces) = (found["told"].take(), found["faces"].take());
    out.tell(&json!({"told": told, "faces": faces}), || {
        watch::faces(&told, &faces)
    });
    Ok(())
}

async fn dropped_photos(folder: &Path, profile: Option<String>, out: &Out) -> Done {
    let mut found = channel::ask(folder, json!({"ask": "dropped"})).await?;
    let mut photos = found["photos"].take();
    if let (Some(name), Some(photos)) = (&profile, photos.as_array_mut()) {
        photos.retain(|photo| photo["profile"] == **name);
    }
    out.tell(&json!({"photos": photos}), || dropped(&photos));
    Ok(())
}
async fn photo_trial(app: &App<'_>, trial: Trial) -> Done {
    match trial {
        Trial::Start { count, wait } => {
            app.command(json!({"type": "photo-trial", "count": count}))
                .await?;
            if !wait.wait {
                return app.said().await;
            }
            let ended = |view: &Value| (view["trial"]["state"] == "ended").then_some(Ok(()));
            watch::until(app.folder, wait.timeout, ended).await?;
            app.trial(None, true).await
        }
        Trial::Show { from } => app.trial(from, false).await,
        Trial::Stop => app.once(json!({"type": "photo-trial-stop"})).await,
    }
}
