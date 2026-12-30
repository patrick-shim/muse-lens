//! What the server gives as a file, kept on this computer.
use super::client::Request;
use crate::{outcome::Failure, shared::show};
use muselens_language::say;
use std::{io::Write as _, path::Path};

/// How many bytes were written. No other file is replaced unasked.
pub(super) async fn keep(
    request: Request<'_>,
    file: &Path,
    replace: bool,
) -> Result<usize, Failure> {
    let unwritten = |error: std::io::Error| {
        let exists = error.kind() == std::io::ErrorKind::AlreadyExists;
        Failure::usage(if exists {
            say!("There is a file with this name. Add --replace to replace it.").to_owned()
        } else {
            say!(
                "The file could not be written: {file}: {why}",
                file = file.display(),
                why = show::why(&error)
            )
        })
    };
    // Said before the file is fetched, and once more below for one that came meanwhile.
    if !replace && file.exists() {
        return Err(unwritten(std::io::ErrorKind::AlreadyExists.into()));
    }
    let bytes = request.bytes().await?;
    let mut options = std::fs::OpenOptions::new();
    options.write(true);
    if replace {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    options
        .open(file)
        .and_then(|mut open| open.write_all(&bytes))
        .map_err(unwritten)?;
    Ok(bytes.len())
}
