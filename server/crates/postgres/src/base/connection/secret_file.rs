//! The file that a credential of the database is read from: private, bounded, and exactly one of
//! two forms.
use muselens_core::{Error, Result};
use rustix::fs::{Mode, OFlags};
use std::{
    collections::BTreeMap,
    fs::File,
    io::Read,
    os::unix::fs::MetadataExt,
    path::{Component, Path},
};
use url::Url;

pub(super) fn percent_decode(value: &str) -> Result<String> {
    let mut bytes = Vec::with_capacity(value.len());
    let raw = value.as_bytes();
    let mut index = 0;
    while index < raw.len() {
        if raw[index] == b'%' {
            let hex = raw
                .get(index + 1..index + 3)
                .ok_or_else(|| Error::invalid("The database URI is malformed."))?;
            let text = std::str::from_utf8(hex)
                .map_err(|_| Error::invalid("The database URI is malformed."))?;
            bytes.push(
                u8::from_str_radix(text, 16)
                    .map_err(|_| Error::invalid("The database URI is malformed."))?,
            );
            index += 3;
        } else {
            bytes.push(raw[index]);
            index += 1;
        }
    }
    String::from_utf8(bytes).map_err(|_| Error::invalid("The database URI is malformed."))
}

pub(super) fn parse_uri(text: &str) -> Result<BTreeMap<String, String>> {
    let uri = Url::parse(text).map_err(|_| Error::invalid("The database URI is malformed."))?;
    if !["postgres", "postgresql"].contains(&uri.scheme())
        || uri.fragment().is_some()
        || uri.username().is_empty()
        || uri.password().is_none()
    {
        return Err(Error::invalid("The database URI is malformed."));
    }
    let mut fields = BTreeMap::from([
        ("host".into(), uri.host_str().unwrap_or_default().to_owned()),
        ("port".into(), uri.port().unwrap_or(5432).to_string()),
        (
            "dbname".into(),
            percent_decode(uri.path().trim_start_matches('/'))?,
        ),
        ("user".into(), percent_decode(uri.username())?),
        (
            "password".into(),
            percent_decode(uri.password().unwrap_or_default())?,
        ),
    ]);
    if fields["dbname"].contains('/') {
        return Err(Error::invalid("The database URI is malformed."));
    }
    for (key, value) in uri.query_pairs() {
        if fields
            .insert(key.into_owned(), value.into_owned())
            .is_some()
        {
            return Err(Error::invalid("Database URI fields must be unique."));
        }
    }
    Ok(fields)
}

pub(super) fn parse_keywords(text: &str) -> Result<BTreeMap<String, String>> {
    let mut fields = BTreeMap::new();
    let mut chars = text.chars().peekable();
    while chars.peek().is_some() {
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        if chars.peek().is_none() {
            break;
        }
        let mut key = String::new();
        while chars
            .peek()
            .is_some_and(|c| *c != '=' && !c.is_whitespace())
        {
            key.push(chars.next().unwrap_or_default());
        }
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        if key.is_empty() || chars.next() != Some('=') {
            return Err(Error::invalid("The database credential is malformed."));
        }
        while chars.peek().is_some_and(|c| c.is_whitespace()) {
            chars.next();
        }
        let quoted = chars.peek() == Some(&'\'');
        if quoted {
            chars.next();
        }
        let mut value = String::new();
        let mut closed = !quoted;
        while let Some(c) = chars.next() {
            if c == '\\' {
                value.push(
                    chars
                        .next()
                        .ok_or_else(|| Error::invalid("The database credential is malformed."))?,
                );
            } else if quoted && c == '\'' {
                closed = true;
                break;
            } else if !quoted && c.is_whitespace() {
                break;
            } else {
                value.push(c);
            }
        }
        if !closed || fields.insert(key, value).is_some() {
            return Err(Error::invalid(
                "Database credential fields must be valid and unique.",
            ));
        }
    }
    Ok(fields)
}

/// Read one bounded owner-only UTF-8 secret through no-follow directory descriptors.
pub fn read_protected_text(path: &Path, minimum: usize, maximum: usize) -> Result<String> {
    if minimum > maximum || maximum > 1_048_576 {
        return Err(Error::invalid("The protected text bounds are invalid."));
    }
    let (directory, name) = protected_parent(path)?;
    let fd = rustix::fs::openat(
        &directory,
        name,
        OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| Error::invalid("The protected credential could not be opened."))?;
    let file = File::from(fd);
    let metadata = file
        .metadata()
        .map_err(|_| Error::invalid("The protected credential could not be inspected."))?;
    if !metadata.is_file()
        || metadata.mode() & 0o077 != 0
        || metadata.uid() != rustix::process::geteuid().as_raw()
        || metadata.len() > maximum as u64
    {
        return Err(Error::invalid(
            "A credential must be a bounded owner-only regular file.",
        ));
    }
    let mut value = String::new();
    file.take(maximum as u64 + 1)
        .read_to_string(&mut value)
        .map_err(|_| Error::invalid("A credential must contain bounded UTF-8 text."))?;
    let trimmed = value.trim();
    if trimmed.len() < minimum || value.len() > maximum || trimmed.chars().any(char::is_control) {
        return Err(Error::invalid(
            "A credential contains invalid text or exceeds its bounds.",
        ));
    }
    Ok(trimmed.to_owned())
}

pub(super) fn protected_parent(path: &Path) -> Result<(File, &std::ffi::OsStr)> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir | Component::CurDir))
    {
        return Err(Error::invalid(
            "A protected path must be absolute and normalized.",
        ));
    }
    let name = path
        .file_name()
        .ok_or_else(|| Error::invalid("A protected path must name a file."))?;
    let parent = path
        .parent()
        .ok_or_else(|| Error::invalid("A protected file requires a parent directory."))?;
    let fd = rustix::fs::open(
        "/",
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(|_| Error::invalid("The protected path root is unavailable."))?;
    let mut directory = File::from(fd);
    for component in parent.components() {
        match component {
            Component::RootDir => (),
            Component::Normal(name) => {
                let fd = rustix::fs::openat(
                    &directory,
                    name,
                    OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
                    Mode::empty(),
                )
                .map_err(|_| {
                    Error::invalid("A protected path ancestor is not a stable directory.")
                })?;
                directory = File::from(fd);
            }
            _ => return Err(Error::invalid("A protected path ancestor is invalid.")),
        }
    }
    Ok((directory, name))
}
