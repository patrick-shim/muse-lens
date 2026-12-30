//! The clients reach the archive and the database only through the routes of the server.
//! What they are built of holds them to it: of the server they share its contract and nothing
//! that opens a photo of the archive, and nothing in them can speak to a database or a file
//! share. Only their own state lies in SQLite, in the folder of the app.
use serde_json::Value;
use std::{collections::BTreeSet, fs, path::PathBuf};

/// The contract, the language, the form of the records and that of the releases.
const SHARED_WITH_THE_SERVER: [&str; 4] = [
    "muselens-core",
    "muselens-language",
    "muselens-logs",
    "muselens-release",
];

fn clients() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("..")
}

/// The names of everything that a lock file builds in, with whether it is from this repository.
fn crates(folder: &str) -> Vec<(String, bool)> {
    let text = fs::read_to_string(clients().join(folder).join("Cargo.lock")).unwrap();
    let lock: toml::Table = text.parse().unwrap();
    lock["package"]
        .as_array()
        .unwrap()
        .iter()
        .map(|package| {
            let name = package["name"].as_str().unwrap().to_owned();
            (name, package.get("source").is_none())
        })
        .collect()
}

/// Whether a library speaks to a database server or a file share.
fn reaches_past_the_server(name: &str) -> bool {
    let words = [
        "sqlx", "postgres", "pgwire", "diesel", "sea-orm", "odbc", "mysql", "mariadb", "tiberius",
        "mssql", "mongodb", "redis", "knex", "prisma", "typeorm", "smb", "cifs", "samba", "nfs",
        "sftp",
    ];
    matches!(name, "pg" | "pg-native" | "pg-promise")
        || words.iter().any(|word| name.contains(word))
}

#[test]
fn the_engine_and_the_caption_program_share_only_the_contract_of_the_server() {
    for folder in ["engine", "caption-engine"] {
        let own: BTreeSet<_> = crates(folder)
            .into_iter()
            .filter_map(|(name, own)| own.then_some(name))
            .collect();
        let allowed: BTreeSet<_> = SHARED_WITH_THE_SERVER
            .into_iter()
            .chain(["muselens-client-engine", "muselens-caption-engine"])
            .map(str::to_owned)
            .collect();
        assert!(own.is_subset(&allowed), "{folder} builds in {own:?}");
    }
}

#[test]
fn no_client_can_speak_to_the_database_or_a_file_share() {
    for folder in ["engine", "caption-engine"] {
        for (name, _) in crates(folder) {
            assert!(!reaches_past_the_server(&name), "{folder} builds in {name}");
        }
    }
    let text = fs::read(clients().join("desktop/package-lock.json")).unwrap();
    let lock: Value = serde_json::from_slice(&text).unwrap();
    for place in lock["packages"].as_object().unwrap().keys() {
        let name = place.rsplit("node_modules/").next().unwrap();
        assert!(!reaches_past_the_server(name), "The app builds in {name}");
    }
}

#[test]
fn the_libraries_that_the_server_uses_would_be_found() {
    let server = clients().join("../server/Cargo.lock");
    let lock: toml::Table = fs::read_to_string(server).unwrap().parse().unwrap();
    let names = lock["package"].as_array().unwrap();
    assert!(
        names
            .iter()
            .any(|package| reaches_past_the_server(package["name"].as_str().unwrap()))
    );
}
