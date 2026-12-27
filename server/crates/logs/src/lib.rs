//! Log files of the server and the app: one JSON object per line, `{timestamp, level,
//! fields}`, in one file per writer. They hold what happened and how it ended, never
//! passwords, tokens, cookies, photos or captions.
mod files;
mod panics;
mod read;

pub use files::{LogFile, append};
pub use read::{Entry, Follow, Level, Query, read};

use std::{io, path::Path};
use tracing_subscriber::fmt::writer::{BoxMakeWriter, MakeWriterExt};

/// Send the events of this service to standard output and, when `folder` is given, also to
/// its own file there. A log file that cannot be written never stops the service. A panic
/// becomes an event, too.
pub fn start(service: &str, level: &str, folder: Option<&Path>) -> io::Result<()> {
    let level: tracing_subscriber::filter::LevelFilter = level
        .parse()
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "unknown log level"))?;
    let writer = match folder {
        Some(folder) => BoxMakeWriter::new(io::stdout.and(LogFile::new(folder, service))),
        None => BoxMakeWriter::new(io::stdout),
    };
    tracing_subscriber::fmt()
        .json()
        .with_ansi(false)
        .with_max_level(level)
        .with_target(false)
        .with_current_span(false)
        .with_span_list(false)
        .with_writer(writer)
        .try_init()
        .map_err(|_| io::Error::other("logging is already running"))?;
    panics::record();
    Ok(())
}
