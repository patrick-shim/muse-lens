//! macOS: launchd, the settings of the earliest app and the keychain. It compiles on Linux, too,
//! for the tests.
use super::{CAPTIONS, FORMER_CAPTIONS, PROGRAM, System};
use crate::platform::launchd::{self, Launchd};
use muselens_core::computers::app_folder::AppFolder;
use std::{fs, io, os::unix::fs::MetadataExt, path::Path};

/// The bundle ID of every version before 0.00.14. The updater of 0.00.12 refuses another one.
const FORMER_ID: &str = "kr.co.neostation.InstagramScrapper";
/// Chromium kept the key of the login here. Since 0.00.12 the login needs none.
const FORMER_KEYS: [&str; 3] = [
    "Scrapper Safe Storage",
    "Instagram Scrapper Safe Storage",
    "InstagramScrapper Safe Storage",
];
/// What macOS keeps for an app under its ID, in `~/Library`.
const KEPT_FOR_AN_ID: [&str; 7] = [
    "Caches",
    "HTTPStorages",
    "WebKit",
    "Saved Application State",
    "Preferences",
    "Logs",
    "Cookies",
];

pub struct Mac {
    pub launchd: Launchd,
    /// The bundle ID of the app that this program belongs to.
    pub id: Option<String>,
}

impl Mac {
    pub fn this() -> Option<Self> {
        let mut mac = Self {
            launchd: Launchd::this()?,
            id: None,
        };
        // MuseLens.app/Contents/Helpers/<this program>
        mac.id = std::env::current_exe().ok().and_then(|program| {
            let info = program.parent()?.parent()?.join("Info.plist");
            mac.launchd.ask(
                "plutil",
                &["-extract", "CFBundleIdentifier", "raw", "-o", "-"],
                Some(&info),
            )
        });
        Some(mac)
    }
    /// The description of the program for launchd, with the new names.
    fn description(&self, folder: &AppFolder) -> io::Result<String> {
        let former = self.launchd.agent(FORMER_CAPTIONS);
        let text = match String::from_utf8(fs::read(&former)?) {
            Ok(text) if text.contains("<plist") => text,
            _ => self
                .launchd
                .ask("plutil", &["-convert", "xml1", "-o", "-"], Some(&former))
                .ok_or_else(|| io::Error::other("The launch agent cannot be read"))?,
        };
        Ok(text
            .replace(FORMER_CAPTIONS, CAPTIONS)
            .replace(&launchd::text(&folder.former), &launchd::text(&folder.own))
            .replace(
                &format!("/Captions/{}", PROGRAM[1]),
                &format!("/Captions/{}", PROGRAM[0]),
            ))
    }
}

impl System for Mac {
    fn stop_captions(&self) -> io::Result<()> {
        self.launchd.unload(FORMER_CAPTIONS)
    }
    fn captions_again(&self) -> io::Result<()> {
        if !self.captions_left() || self.launchd.turned_off(FORMER_CAPTIONS) {
            return Ok(());
        }
        self.launchd.load(FORMER_CAPTIONS)
    }
    fn captions_left(&self) -> bool {
        self.launchd.agent(FORMER_CAPTIONS).exists()
    }
    fn name_captions(&self, folder: &AppFolder) -> io::Result<bool> {
        if !self.captions_left() {
            return Ok(false);
        }
        let former = self.launchd.agent(FORMER_CAPTIONS);
        self.launchd.unload(FORMER_CAPTIONS)?;
        let text = self.description(folder)?;
        let mode = fs::metadata(&former)?.mode() & 0o755;
        self.launchd.describe(CAPTIONS, &text, mode)?;
        if self.launchd.turned_off(FORMER_CAPTIONS) {
            self.launchd.turn_off(CAPTIONS);
        } else {
            // The former description goes only when the new one works.
            self.launchd.load(CAPTIONS)?;
        }
        fs::remove_file(former)?;
        Ok(true)
    }
    fn settings(&self, folder: &AppFolder) -> io::Result<()> {
        // The earliest app wrote it, and the app still reads what it finds there.
        let key = "bootstrapPath";
        let named = |mac: &Self| mac.launchd.ask("defaults", &["read", FORMER_ID, key], None);
        let inside = |named: Option<String>| {
            named.is_some_and(|named| Path::new(&named).starts_with(&folder.former))
        };
        if inside(named(self)) {
            // The usual place is known without it.
            self.launchd
                .ask("defaults", &["delete", FORMER_ID, key], None);
            if inside(named(self)) {
                return Err(io::Error::other("An old setting could not be removed"));
            }
        }
        Ok(())
    }
    fn forget(&self, folder: &AppFolder, keys: bool) -> Vec<String> {
        let mut gone = Vec::new();
        let partition = folder
            .own
            .join("Chromium")
            .join("Partitions")
            .join("instagram-proof-v1")
            .join("Cookies.earlier");
        // The caption keys of the earliest screens are locked with the same key.
        let needed =
            fs::read_to_string(folder.own.join("Operations").join("caption-settings.json"))
                .ok()
                .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
                .is_some_and(|value| value["secret"].is_string());
        if keys && !needed {
            for service in FORMER_KEYS {
                let words = ["delete-generic-password", "-s", service];
                if self.launchd.ask("security", &words, None).is_some() {
                    gone.push(service.to_owned());
                }
            }
            // It can no longer be read by anybody.
            if fs::remove_file(&partition).is_ok() {
                gone.push(partition.display().to_string());
            }
        }
        // macOS writes these anew while an app with this ID runs.
        if self.id.as_deref().is_none_or(|id| id == FORMER_ID) {
            return gone;
        }
        for kept in KEPT_FOR_AN_ID {
            let entries = fs::read_dir(self.launchd.library.join(kept));
            for entry in entries.into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let rest = name.strip_prefix(FORMER_ID);
                if !rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.')) {
                    continue;
                }
                if name == format!("{FORMER_ID}.plist") {
                    // Otherwise the system writes it back from its memory.
                    self.launchd.ask("defaults", &["delete", FORMER_ID], None);
                }
                let path = entry.path();
                let removed = if entry.file_type().is_ok_and(|kind| kind.is_dir()) {
                    fs::remove_dir_all(&path)
                } else {
                    fs::remove_file(&path)
                };
                if removed.is_ok() {
                    gone.push(path.display().to_string());
                }
            }
        }
        gone
    }
}
