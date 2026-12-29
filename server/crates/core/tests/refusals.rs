//! Nothing refuses an app without a reason of `REFUSALS.md`. The type sees to it that a reason is
//! written down. This sees to it that there is one.
use std::path::{Path, PathBuf};

/// What no app asks for: the pages and commands of the owner, and the work of the server itself.
/// A file that is not here says why with `Error::refused`.
const NOT_FOR_APPS: &[&str] = &[
    "core/src/cleanup.rs",
    "core/src/configuration.rs",
    "core/src/error.rs",
    "core/src/library_check.rs",
    "core/src/photo_catalog.rs",
    "http/src/database_service.rs",
    "http/src/phones.rs",
    "http/src/push.rs",
    "http/src/web/",
    "http/src/web_v1/",
    "media/src/bytes.rs",
    "media/src/decoder.rs",
    "media/src/inventory.rs",
    "media/src/library_",
    "media/src/mover",
    "media/src/picture.rs",
    "media/src/storage.rs",
    "media/src/storage/archive.rs",
    "media/src/storage/descriptors.rs",
    "media/src/storage/probe.rs",
    "media/src/storage/publication.rs",
    "media/src/storage/root.rs",
    "media/src/worker",
    "media/src/workflow.rs",
    "postgres/src/administration.rs",
    "postgres/src/app_settings.rs",
    "postgres/src/archive_checks.rs",
    "postgres/src/archives.rs",
    "postgres/src/certificate.rs",
    "postgres/src/chores.rs",
    "postgres/src/compact_",
    "postgres/src/configurations.rs",
    "postgres/src/connection.rs",
    "postgres/src/jobs/administration.rs",
    "postgres/src/library_checks.rs",
    "postgres/src/maintenance.rs",
    "postgres/src/old_answers.rs",
    "postgres/src/part_facts.rs",
    "postgres/src/phones.rs",
    "postgres/src/photo_catalog.rs",
    "postgres/src/profiles.rs",
    "postgres/src/provisioning.rs",
    "postgres/src/reopened_posts.rs",
    "postgres/src/web_",
    "postgres/src/worker/",
];
/// The few of the owner beside those of the apps.
const FOR_THE_OWNER: &[&str] = &[
    "No updater is running.",
    "Another release is shown now.",
    "Stored client metadata is invalid.",
    "Client does not exist.",
    "The photo or its file changed meanwhile.",
    // Told as an outage of the database.
    "The requested record does not exist.",
];
/// Ways to refuse that say nothing about why.
const SILENT: &[&str] = &[
    "Error::conflict(",
    "Error::not_found(",
    "Error::lease(",
    "ErrorKind::Conflict,",
    "ErrorKind::NotFound,",
];

fn sources(folder: &Path, found: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() && path.file_name().unwrap() != "tests" {
            sources(&path, found);
        } else if path.extension().is_some_and(|end| end == "rs")
            && !path
                .file_name()
                .unwrap()
                .to_string_lossy()
                .contains("tests")
        {
            found.push(path);
        }
    }
}

#[test]
fn a_refusal_that_an_app_can_get_says_why() {
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
    let mut files = Vec::new();
    for part in ["core", "http", "media", "postgres"] {
        sources(&crates.join(part).join("src"), &mut files);
    }
    let mut silent = Vec::new();
    for file in files {
        let name = file
            .strip_prefix(&crates)
            .unwrap()
            .to_string_lossy()
            .replace('\\', "/");
        if NOT_FOR_APPS.iter().any(|other| name.starts_with(other)) {
            continue;
        }
        let text = std::fs::read_to_string(&file).unwrap();
        let text = text.split("#[cfg(test)]\nmod ").next().unwrap();
        for way in SILENT {
            for (at, _) in text.match_indices(way) {
                let after: String = text[at..].chars().take(200).collect();
                if !FOR_THE_OWNER.iter().any(|message| after.contains(message)) {
                    let line = text[..at].lines().count();
                    silent.push(format!("{name}:{line} {way}…)"));
                }
            }
        }
    }
    assert!(
        silent.is_empty(),
        "An app would not know what to do about these. Use Error::refused with a reason of \
         core/src/refusals.rs and REFUSALS.md:\n{}",
        silent.join("\n")
    );
}
