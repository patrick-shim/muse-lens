//! Fixed, local Electron storage operations; no browser or server authority.
use muselens_client_engine::{
    bootstrap,
    platform::{self, Directory, PrivateDirectory},
};
use muselens_core::app_folder::AppFolder;
use std::{
    env,
    ffi::{OsStr, OsString},
    io::{self, Read, Write},
    path::{Component, Path},
};

const MAXIMUM: usize = 50 * 1024 * 1024;

fn within_host_root(path: &Path) -> bool {
    if env::var_os("LOCALAPPDATA").is_some_and(|base| {
        let AppFolder { own, former } = AppFolder::on_windows(Path::new(&base));
        path.starts_with(own) || path.starts_with(former)
    }) {
        return true;
    }
    let temp = env::temp_dir();
    let Some(Component::Normal(root)) = path
        .strip_prefix(&temp)
        .ok()
        .and_then(|p| p.components().next())
    else {
        return false;
    };
    root.to_str()
        .and_then(|name| name.strip_prefix("muselens-windows-qualification-"))
        .is_some_and(|id| uuid::Uuid::parse_str(id).is_ok_and(|value| value.to_string() == id))
}

fn allowed_file(name: &OsStr, op: &str) -> bool {
    match name.to_str() {
        Some(
            "preferences.json"
            | "desktop-state.json"
            | "caption-destinations.json"
            | "last-browser-failure.json",
        ) => matches!(op, "read" | "write"),
        Some(
            "events-0.ndjson" | "events-1.ndjson" | "events-2.ndjson" | "events-3.ndjson"
            | "failures-0.ndjson" | "failures-1.ndjson" | "context-0.ndjson" | "context-1.ndjson",
        ) => op == "check-file",
        _ => false,
    }
}

pub fn run(mut args: impl Iterator<Item = OsString>) -> i32 {
    let (Some(op), Some(raw)) = (args.next(), args.next()) else {
        return 1;
    };
    let Some(op) = op.to_str() else {
        return 1;
    };
    let path = Path::new(&raw);
    if platform::absolute(path).is_err() {
        return 1;
    }
    if !within_host_root(path) {
        return 1;
    }
    if matches!(op, "check-dir" | "create-dir") && args.next().is_none() {
        return i32::from(bootstrap::private_directory(path, op == "create-dir").is_err());
    }
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return 1;
    };
    if !allowed_file(name, op) {
        return 1;
    }
    let Ok(directory) = Directory::open(parent, false) else {
        return 1;
    };
    if directory.private().is_err() {
        return 1;
    }
    if op == "check-file" {
        return i32::from(args.next().is_some() || directory.open_file(name, false, true).is_err());
    }
    let Some(limit) = limit(&mut args) else {
        return 1;
    };
    if args.next().is_some() {
        return 1;
    }
    if op == "read" {
        match directory.exists(name) {
            Ok(false) => return 2,
            Ok(true) => {}
            Err(_) => return 1,
        }
        let Ok(bytes) = bootstrap::read_regular(path, limit, true) else {
            return 1;
        };
        return i32::from(io::stdout().lock().write_all(&bytes).is_err());
    }
    let Some(bytes) = input(limit) else {
        return 1;
    };
    i32::from(bootstrap::atomic_private(path, &bytes, true).is_err())
}

fn limit(args: &mut impl Iterator<Item = OsString>) -> Option<usize> {
    args.next()
        .and_then(|raw| raw.to_str()?.parse::<usize>().ok())
        .filter(|size| (1..=MAXIMUM).contains(size))
}

fn input(limit: usize) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    io::stdin()
        .lock()
        .take(limit as u64 + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (!bytes.is_empty() && bytes.len() <= limit).then_some(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn app_settings_are_read_and_written_and_unlisted_files_are_refused() {
        for name in [
            "preferences.json",
            "desktop-state.json",
            "caption-destinations.json",
            "last-browser-failure.json",
        ] {
            assert!(allowed_file(OsStr::new(name), "read"), "{name}");
            assert!(allowed_file(OsStr::new(name), "write"), "{name}");
            assert!(!allowed_file(OsStr::new(name), "check-file"), "{name}");
        }
        assert!(!allowed_file(OsStr::new("bootstrap.toml"), "read"));
        assert!(!allowed_file(OsStr::new("unlisted-state.json"), "write"));
    }
}
