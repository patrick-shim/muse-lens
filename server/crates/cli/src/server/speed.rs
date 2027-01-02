//! What holds for all computers: how fast and at which hours they collect, and which photos
//! they save.
use super::{
    client::Server,
    computers::{known, rows},
    routes,
};
use crate::{
    app::photos,
    outcome::{Done, Failure, Out},
    shared::{
        hours::{self, HoursChange, in_order},
        speed,
    },
};
use muselens_language::say;
use muselens_terminal::Consent;
use serde_json::{Map, Value, json};
use uuid::Uuid;

#[derive(clap::Args)]
pub(super) struct Speed {
    /// Level of the daily limit: slow is careful, normal is medium, fast is aggressive
    #[arg(value_parser = speed::NAMES)]
    speed: Option<String>,
    /// Count the posts and lists of today anew. The limit of an hour, and the waiting and
    /// slowing down after a refusal, stay as they are
    #[arg(long)]
    count_anew: bool,
    /// Keep the daily limit again after it was lifted for a while
    #[arg(long)]
    day_limit: bool,
    /// Take back the lower limits that are left from an earlier refusal. A wait after one stays,
    /// and the next refusal lowers the limits again
    #[arg(long)]
    lift_slowdown: bool,
    #[command(flatten)]
    yes: Consent,
}

pub(super) async fn run(server: &Server, asked: Speed, out: &Out) -> Done {
    let mut facts = server.to(routes::SPEED).done().await?;
    let mut change = Map::new();
    if asked.count_anew {
        speed::agreed_anew(asked.yes, &facts)?;
        change.insert("count".into(), json!("anew"));
    }
    if asked.lift_slowdown {
        speed::agreed_full(asked.yes, &facts)?;
        change.insert("slowdown".into(), json!("lift"));
    }
    if asked.day_limit {
        change.insert("day".into(), json!("end"));
    }
    if let Some(speed) = asked.speed {
        change.insert("speed".into(), json!(speed));
    }
    if !change.is_empty() {
        facts = changed(server, routes::SPEED_CHANGE, json!(change)).await?;
    }
    out.tell(&facts, || speed::told(&facts, true));
    Ok(())
}

#[derive(clap::Args)]
pub(super) struct DevMode {
    /// Turn it on for 2 hours from now, or off
    #[arg(value_parser = ["on", "off"])]
    mode: Option<String>,
    #[command(flatten)]
    yes: Consent,
}

pub(super) async fn dev_mode(server: &Server, asked: DevMode, out: &Out) -> Done {
    let on = asked.mode.as_deref() == Some("on");
    if on {
        speed::agreed_developing(asked.yes)?;
    }
    let facts = match asked.mode {
        None => server.to(routes::SPEED).done().await?,
        Some(_) => {
            let change = json!({"developing": if on { "begin" } else { "end" }});
            changed(server, routes::SPEED_CHANGE, change).await?
        }
    };
    // Null while it is off.
    let answer = json!({"developing": facts["developing"]});
    out.tell(&answer, || {
        speed::developing(&facts).unwrap_or_else(|| say!("Developer mode is off.").into())
    });
    Ok(())
}

async fn changed(server: &Server, to: routes::Route, change: Value) -> Result<Value, Failure> {
    let body = json!({"request_id": Uuid::new_v4(), "change": change});
    server.to(to).json(body).done().await
}

/// Why a computer cannot begin its day at once.
fn no_beginning() -> Failure {
    Failure::refused(
        "not_now",
        say!(
            "It cannot begin now. Nothing is collected from 22 to 8 o'clock or outside of the hours that you chose, and a computer that has begun today already does not need it."
        ),
    )
}

#[derive(clap::Args)]
pub(super) struct HoursOfAll {
    #[command(flatten)]
    change: HoursChange,
    /// Let this computer begin its day now, and not at its own time: today only, and never from
    /// 22 to 8 o'clock. Every limit and rest stays. Name or number of the computer
    #[arg(long, value_name = "computer")]
    begin_now: Option<String>,
}

pub(super) async fn hours(server: &Server, asked: HoursOfAll, out: &Out) -> Done {
    let HoursOfAll { change, begin_now } = asked;
    let HoursChange {
        windows,
        on,
        off,
        free_until,
        once,
        keep,
    } = change;
    let mut change = Map::new();
    if let Some(wanted) = begin_now {
        let facts = server.to(routes::COMPUTERS).done().await?;
        let connected = (rows(&facts["computers"]).iter()).filter(|row| row["connected"] == true);
        let id = known(connected, &wanted)?["id"].clone();
        let hours = server.to(routes::SPEED).done().await?["hours"].take();
        if !rows(&hours["begin_later"])
            .iter()
            .any(|one| one["computer"] == id)
        {
            return Err(no_beginning());
        }
        change.insert("begin_now".into(), json!({"computer": id}));
    }
    if on || off || !windows.is_empty() {
        let mut hours = json!({"on": !off});
        if !windows.is_empty() {
            hours["windows"] = in_order(windows);
        }
        change.insert("hours".into(), hours);
    }
    if let Some(until) = free_until.and_then(chrono::DateTime::from_timestamp_millis) {
        change.insert("free".into(), json!({"until": until.to_rfc3339()}));
    } else if once || keep {
        change.insert("free".into(), json!(if once { "once" } else { "end" }));
    }
    let facts = if change.is_empty() {
        server.to(routes::SPEED).done().await?
    } else {
        changed(server, routes::SPEED_CHANGE, json!(change)).await?
    };
    let hours = &facts["hours"];
    out.tell(hours, || hours::told(hours, &Value::Null));
    Ok(())
}

#[derive(clap::Args)]
pub(super) struct PhotoChoice {
    /// Photos to save
    #[arg(value_parser = ["any_trace", "person"])]
    choice: Option<String>,
    /// With any_trace, save from this score on. From 0.01 to below the score of a clear
    /// person, with up to three decimals
    #[arg(long, requires = "choice")]
    from: Option<f64>,
}

pub(super) async fn photo_choice(server: &Server, asked: PhotoChoice, out: &Out) -> Done {
    let line = photos::line(asked.choice.as_deref(), asked.from)?;
    let facts = match asked.choice {
        None => server.to(routes::PHOTO_CHOICE).done().await?,
        Some(choice) => {
            let mut change = json!({"choice": choice});
            if let Some(from) = line {
                change["any_trace_from"] = json!(from);
            }
            changed(server, routes::PHOTO_CHOICE_CHANGE, change).await?
        }
    };
    out.tell(&facts, || {
        say!("{choice}\nany_trace saves from {trace} on, person from {person} on. It counts from the next collection.", choice = photos::chosen(&facts["choice"]), trace = facts["any_trace_from"], person = facts["person_from"])
    });
    Ok(())
}
