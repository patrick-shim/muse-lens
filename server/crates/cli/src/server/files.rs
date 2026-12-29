//! What the server gives as a file, kept on this computer.
use super::client::Request;
use crate::{outcome::Failure, shared::show};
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
            "같은 이름의 파일이 있습니다. 바꾸려면 --replace를 붙이세요.".to_owned()
        } else {
            format!(
                "파일을 쓰지 못했습니다: {}: {}",
                file.display(),
                show::why(&error)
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
