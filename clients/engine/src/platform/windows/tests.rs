#[test]
fn a_share_of_another_computer_is_never_opened() {
    for share in [
        r"\\host\share",
        r"\\host\사진\日本",
        r"\\?\UNC\host\share",
        r"\\.\pipe",
    ] {
        let share = std::path::Path::new(share);
        assert!(super::absolute(share).is_err());
        assert!(super::Directory::open(share, false).is_err());
    }
}
#[test]
fn a_path_reads_the_same_with_either_separator() {
    let read = |path: &str| drive_path(Path::new(path)).map(|(_, names)| names.join("|"));
    for path in [r"C:\a\b.toml", r"C:\a/b.toml", r"\\?\C:\a\b.toml"] {
        assert_eq!(read(path).unwrap(), "a|b.toml", "{path}");
    }
    for path in [r"\\?\C:\a/b.toml", r"C:\a//b", r"C:\a/../b", r"C:\a/CON"] {
        assert!(read(path).is_err(), "{path}");
    }
}
use super::*;
use crate::{
    app::bootstrap::{atomic_private, private_directory, read_regular},
    records::journal::StateLock,
};

#[test]
fn windows_storage_reopens_and_refuses_foreign_file_identities() {
    let root = tempfile::tempdir().unwrap();
    let root_path = root.path().canonicalize().unwrap();
    let state = root_path.join("State");
    private_directory(&state, true).unwrap();
    let current = state.join("current.json");
    atomic_private(&current, b"first", false).unwrap();
    assert!(atomic_private(&current, b"collision", false).is_err());
    assert_eq!(read_regular(&current, 64, true).unwrap(), b"first");
    atomic_private(&current, b"replacement", true).unwrap();
    assert_eq!(read_regular(&current, 64, true).unwrap(), b"replacement");
    let hard_link = state.join("other.json");
    std::fs::hard_link(&current, &hard_link).unwrap();
    assert!(read_regular(&current, 64, true).is_err());
    std::fs::remove_file(&hard_link).unwrap();
    let directory = Directory::open(&state, false).unwrap();
    let held = directory
        .open_file(OsStr::new("current.json"), false, true)
        .unwrap();
    std::fs::rename(&current, state.join("displaced.json")).unwrap();
    atomic_private(&current, b"new identity", false).unwrap();
    assert!(
        directory
            .verify_file(OsStr::new("current.json"), &held, true)
            .is_err()
    );
    assert!(
        directory
            .remove_file(OsStr::new("current.json"), &held)
            .is_err()
    );
    assert_eq!(read_regular(&current, 64, true).unwrap(), b"new identity");
    assert_eq!(directory.entries(2).unwrap().len(), 2);
    assert!(directory.entries(1).is_err());
}

#[test]
fn windows_a_file_that_somebody_reads_is_replaced() {
    use std::io::Read;
    let temporary = tempfile::tempdir().unwrap();
    let folder = std::fs::canonicalize(temporary.path())
        .unwrap()
        .join("State");
    private_directory(&folder, true).unwrap();
    let path = folder.join("recent.json");
    atomic_private(&path, b"before", true).unwrap();
    let mut reader = File::open(&path).unwrap();
    atomic_private(&path, b"after", true).unwrap();
    let mut seen = String::new();
    reader.read_to_string(&mut seen).unwrap();
    assert_eq!(seen, "before");
    assert_eq!(std::fs::read(&path).unwrap(), b"after");
    assert!(atomic_private(&path, b"never", false).is_err());
}
#[test]
fn windows_private_locks_dpapi_and_export_keep_exclusive_ownership() {
    let root = tempfile::tempdir().unwrap();
    let root_path = root.path().canonicalize().unwrap();
    let state = root_path.join("State");
    private_directory(&state, true).unwrap();
    let lock_path = state.join("campaign-run.lock");
    let owner = StateLock::acquire(&lock_path, true, Duration::ZERO).unwrap();
    assert!(StateLock::acquire(&lock_path, false, Duration::ZERO).is_err());
    drop(owner);
    StateLock::acquire(&lock_path, false, Duration::ZERO).unwrap();
    let credential = b"isolated fixture";
    let bytes = DataProtection::protect(credential).unwrap();
    assert!(
        !bytes
            .windows(credential.len())
            .any(|window| window == credential)
    );
    assert_eq!(DataProtection::reveal(bytes).unwrap(), credential);
    assert!(DataProtection::reveal(credential.to_vec()).is_err());

    // A connection from before 0.00.14 goes on, and is protected in the new way from then on.
    let former = FORMER_TOKEN_CONTEXT;
    let bytes = crypt(credential, former, true).unwrap();
    assert_eq!(DataProtection::reveal(bytes.clone()).unwrap(), credential);
    let key = state.join("agent.token");
    atomic_private(&key, &bytes, false).unwrap();
    crate::upkeep::former::protect_anew(&key);
    let anew = std::fs::read(&key).unwrap();
    assert!(crypt(&anew, former, false).is_err());
    assert_eq!(DataProtection::reveal(anew).unwrap(), credential);
}
#[test]
fn the_number_of_the_board_is_found_behind_other_tables() {
    let mut tables = vec![0, 4, 0, 0, b'x', 0, b'y', 0, 0, 1, 24, 1, 0, 1, 2, 3, 4];
    tables.extend((0..16).collect::<Vec<u8>>());
    tables.extend([0, 0]);
    let number = machine::find(&tables).unwrap();
    assert_eq!(number, "03020100-0504-0706-0809-0a0b0c0d0e0f");
    assert_eq!(machine::find(&tables[..20]), None);
    assert_eq!(machine::find(&[]), None);
    // This computer has one, and always the same.
    let own = Windows::machine();
    assert!(own.is_some());
    assert_eq!(own, Windows::machine());
}
