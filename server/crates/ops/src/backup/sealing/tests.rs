use super::*;
use std::process::Command;

struct Place {
    _temporary: tempfile::TempDir,
    folder: PathBuf,
}
fn place() -> Place {
    let temporary = tempfile::tempdir().unwrap();
    let folder = temporary.path().canonicalize().unwrap().join("settings");
    Directory::open(&folder, true, true).unwrap();
    Place {
        _temporary: temporary,
        folder,
    }
}
impl Place {
    fn keys(&self) -> Keys {
        Keys::in_folder(&self.folder).unwrap()
    }
    /// Keys with one that locks.
    fn locking(&self) -> Keys {
        let mut keys = self.keys();
        keys.make().unwrap();
        let end = end(&keys);
        keys.saved(&end).unwrap();
        keys
    }
    fn write(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.folder.join(name);
        std::fs::write(&path, bytes).unwrap();
        path
    }
}
fn end(keys: &Keys) -> String {
    let key = keys.shown().unwrap();
    key[key.len() - LAST..].to_owned()
}
fn sealed(keys: &Keys, bytes: &[u8]) -> Vec<u8> {
    let mut out = keys.seal(Vec::new()).unwrap();
    out.write_all(bytes).unwrap();
    out.finish().unwrap()
}
fn opened(keys: &Keys, path: &Path) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    keys.open(File::open(path).unwrap())?
        .read_to_end(&mut bytes)
        .map_err(|_| Error::conflict("cut"))?;
    Ok(bytes)
}
/// More than one part of the format, and not a whole number of them.
fn content() -> Vec<u8> {
    (0..200_001_u32).map(|n| (n % 251) as u8).collect()
}

#[test]
fn nothing_is_locked_before_the_key_is_kept_elsewhere() {
    let place = place();
    let mut keys = place.keys();
    assert_eq!(sealed(&keys, b"dump"), b"dump");
    keys.make().unwrap();
    assert_eq!(sealed(&keys, b"dump"), b"dump");
    assert_eq!(
        keys.state(),
        KeysState {
            locks: false,
            locked_to: None,
            waits: true,
            keys: 1
        }
    );
    // Asked for again it is the same one.
    let shown = keys.shown().unwrap().to_owned();
    keys.make().unwrap();
    assert_eq!(keys.shown(), Some(shown.as_str()));
    assert!(keys.saved("ZZZZZZ").is_err());
    assert!(!place.keys().state().locks);
    keys.saved(&end(&keys).to_lowercase()).unwrap();
    assert!(place.keys().state().locks);
    assert_ne!(sealed(&keys, b"dump"), b"dump");
    assert!(keys.saved("ZZZZZZ").is_err());
    let mode = std::fs::metadata(place.folder.join(FILE)).unwrap();
    assert_eq!(std::os::unix::fs::MetadataExt::mode(&mode) & 0o777, 0o600);
}
#[test]
fn what_was_locked_opens_and_what_was_not_is_read_as_it_is() {
    let place = place();
    let keys = place.locking();
    for bytes in [content(), Vec::new(), b"x".to_vec()] {
        let locked = place.write("locked", &sealed(&keys, &bytes));
        assert_eq!(opened(&keys, &locked).unwrap(), bytes);
    }
    let plain = place.write("plain", b"PGDMP content");
    assert_eq!(opened(&keys, &plain).unwrap(), b"PGDMP content");
}
#[test]
fn a_cut_or_changed_backup_does_not_open_to_its_end() {
    let place = place();
    let keys = place.locking();
    let good = sealed(&keys, &content());
    let part = 65_536 + 16;
    for length in [good.len() - 1, good.len() - part, good.len() / 2, 100, 25] {
        let cut = place.write("cut", &good[..length]);
        assert!(opened(&keys, &cut).is_err(), "{length}");
    }
    for at in [60, good.len() / 2, good.len() - 1] {
        let mut changed = good.clone();
        changed[at] ^= 1;
        let changed = place.write("changed", &changed);
        assert!(opened(&keys, &changed).is_err(), "{at}");
    }
}
#[test]
fn a_new_key_leaves_the_backups_of_the_old_one_readable() {
    let place = place();
    let mut keys = place.locking();
    let before = place.write("before", &sealed(&keys, b"before"));
    let first = keys.locked_to();
    keys.make().unwrap();
    assert_eq!(keys.locked_to(), first, "not before it is kept elsewhere");
    keys.saved(&end(&keys)).unwrap();
    assert_ne!(keys.locked_to(), first);
    let after = place.write("after", &sealed(&keys, b"after"));
    let keys = place.keys();
    assert_eq!(opened(&keys, &before).unwrap(), b"before");
    assert_eq!(opened(&keys, &after).unwrap(), b"after");
}
#[test]
fn an_old_key_that_is_entered_only_opens() {
    let (old, place) = (place(), place());
    let theirs = old.locking();
    let before = old.write("before", &sealed(&theirs, b"before"));
    let mut keys = place.locking();
    let current = keys.locked_to();
    keys.make().unwrap();
    let waiting = keys.shown().unwrap().to_owned();
    keys.enter(theirs.shown().unwrap()).unwrap();
    let mut keys = place.keys();
    assert_eq!(keys.locked_to(), current);
    assert_eq!(keys.shown(), Some(waiting.as_str()));
    assert_eq!(opened(&keys, &before).unwrap(), b"before");
    keys.saved(&end(&keys)).unwrap();
    assert_eq!(keys.shown(), Some(waiting.as_str()));
    assert_ne!(keys.locked_to(), current);
}
#[test]
fn another_computer_opens_it_with_the_key_that_was_kept() {
    let (old, new) = (place(), place());
    let keys = old.locking();
    let locked = old.write("locked", &sealed(&keys, b"dump"));
    let mut there = new.keys();
    let refused = opened(&there, &locked).unwrap_err();
    assert!(refused.message.contains("recovery-key"), "{refused}");
    let key = keys.shown().unwrap();
    for wrong in ["", "AGE-SECRET-KEY-1", &key[..key.len() - 1]] {
        assert!(there.enter(wrong).is_err());
    }
    there.enter(&format!(" {}\n", key.to_lowercase())).unwrap();
    there.enter(key).unwrap();
    assert_eq!(there.state().keys, 1);
    assert_eq!(opened(&new.keys(), &locked).unwrap(), b"dump");
    assert_eq!(there.locked_to(), keys.locked_to());
}
#[test]
fn a_damaged_file_of_keys_is_told_and_never_replaced() {
    let place = place();
    place.locking();
    let path = place.folder.join(FILE);
    let good = std::fs::read(&path).unwrap();
    for bad in [&good[..good.len() / 2], b"{\"version\":1,\"keys\":[]}"] {
        std::fs::write(&path, bad).unwrap();
        assert!(Keys::in_folder(&place.folder).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), bad);
    }
}
/// The day nothing of this server is left. Skipped where the program is not installed.
#[test]
fn the_program_age_opens_it_too() {
    if Command::new("age").arg("--version").output().is_err() {
        eprintln!("age is not installed here");
        return;
    }
    let place = place();
    let keys = place.locking();
    let locked = place.write("locked", &sealed(&keys, &content()));
    let key = place.write("key", keys.shown().unwrap().as_bytes());
    let run =
        |arguments: &[&std::ffi::OsStr]| Command::new("age").args(arguments).output().unwrap();
    let out = run(&["-d".as_ref(), "-i".as_ref(), key.as_ref(), locked.as_ref()]);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(out.stdout, content());
    let plain = place.write("plain", &content());
    let to = keys.locked_to().unwrap();
    let out = run(&["-r".as_ref(), to.as_ref(), plain.as_ref()]);
    let theirs = place.write("theirs", &out.stdout);
    assert_eq!(opened(&keys, &theirs).unwrap(), content());
}
