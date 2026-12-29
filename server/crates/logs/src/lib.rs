//! What the programs of the server and the app say: one JSON object per line. It tells what
//! happened and how it ended, never passwords, tokens, cookies, photos, captions or names.
//!
//! `line` makes a line and `fields` says what it may hold, `events` makes them of `tracing`,
//! `apps` makes them of what an app sent, `outlet` writes them without making anybody wait, `kept` says which
//! of them stay here, `files` keeps and `read` finds them.
mod apps;
mod events;
mod fields;
mod files;
mod kept;
mod line;
mod outlet;
mod panics;
mod read;

pub use apps::Sender;
pub use files::{LogFile, append};
pub use line::{Event, LINE_BYTES, Origin};
pub use outlet::Place;
pub use read::{Entry, Follow, Level, Query, read};

use outlet::Outlet;
use serde_json::{Map, json};
use std::{io, path::Path, sync::OnceLock};
use tracing_subscriber::{
    filter::{LevelFilter, Targets},
    layer::SubscriberExt,
    util::SubscriberInitExt,
};

static OUTLET: OnceLock<Outlet> = OnceLock::new();

/// Send the events of `service` to standard output, and to the file `source` of `folder` when that
/// is given. When it is known that they `arrive` in the central log, only warnings, errors and what
/// came just before an error stay in the file. Nothing that goes wrong with that stops the service
/// or makes it wait. A panic becomes an event, too.
pub fn start(
    service: &str,
    source: &str,
    level: &str,
    folder: Option<&Path>,
    arrive: bool,
) -> io::Result<()> {
    let file = folder.map(|folder| Box::new(LogFile::new(folder, source)) as Place);
    start_to(
        Origin::here(service),
        level,
        Box::new(io::stdout()),
        file,
        arrive,
    )?;
    panics::record();
    Ok(())
}
/// The same with places of the caller's own, and with panics as they are: a test wants to say
/// why it failed.
pub fn start_to(
    origin: Origin,
    level: &str,
    to: Place,
    file: Option<Place>,
    arrive: bool,
) -> io::Result<()> {
    let level: LevelFilter = level
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "unknown log level"))?;
    let running = || io::Error::other("logging is already running");
    let teller = origin.clone();
    let outlet = Outlet::open(to, file, arrive, move |lines| {
        teller.line(&Event {
            time: chrono::Utc::now(),
            level: "warn",
            name: "log_lines_lost",
            message: "More was said than could be written",
            fields: &Map::from_iter([("lines".to_owned(), json!(lines))]),
        })
    })?;
    OUTLET.set(outlet).map_err(|_| running())?;
    let outlet = OUTLET.get().ok_or_else(running)?;
    tracing_subscriber::registry()
        .with(
            // What a library tells of its daily work, as every statement of SQL, is no event.
            Targets::new()
                .with_default(level.min(LevelFilter::WARN))
                .with_target(events::OURS, level),
        )
        .with(events::Lines { origin, outlet })
        .try_init()
        .map_err(|_| running())?;
    Ok(())
}

/// Lines of the apps, to standard output alone: the files here keep what this server did. False
/// when so many already wait that the apps should come again later.
pub fn forward(lines: Vec<String>) -> bool {
    OUTLET.get().is_some_and(|outlet| outlet.forward(lines))
}

/// Before the program ends: what was logged last is written.
pub fn finish() {
    if let Some(outlet) = OUTLET.get() {
        outlet.finish();
    }
}
