//! macOS: launchd, the settings of the earliest app and the keychain. It compiles on Linux, too,
//! for the tests.
use super::{CAPTIONS, FORMER_CAPTIONS, PROGRAM, System};
use scrapper_core::app_folder::AppFolder;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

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
    /// `~/Library`
    pub library: PathBuf,
    /// Where `launchctl`, `defaults`, `plutil` and `security` lie, when not in the system.
    pub tools: Option<PathBuf>,
    /// How long the caption program may take to end.
    pub patience: Duration,
    /// The bundle ID of the app that this program belongs to.
    pub id: Option<String>,
}

impl Mac {
    pub fn this() -> Option<Self> {
        let library = PathBuf::from(std::env::var_os("HOME")?).join("Library");
        let mut mac = Self {
            library,
            tools: None,
            // launchd itself waits twenty seconds before it ends a program by force.
            patience: Duration::from_secs(30),
            id: None,
        };
        // MuseLens.app/Contents/Helpers/<this program>
        mac.id = std::env::current_exe().ok().and_then(|program| {
            let info = program.parent()?.parent()?.join("Info.plist");
            mac.ask(
                "plutil",
                &["-extract", "CFBundleIdentifier", "raw", "-o", "-"],
                Some(&info),
            )
        });
        Some(mac)
    }
    fn tool(&self, name: &str) -> Command {
        let folder = match (&self.tools, name) {
            (Some(folder), _) => folder.as_path(),
            (None, "launchctl") => Path::new("/bin"),
            (None, _) => Path::new("/usr/bin"),
        };
        let mut command = Command::new(folder.join(name));
        command.stdin(Stdio::null()).stderr(Stdio::null());
        command
    }
    /// What the tool says when it succeeds.
    fn ask(&self, name: &str, words: &[&str], file: Option<&Path>) -> Option<String> {
        let output = self.tool(name).args(words).args(file).output().ok()?;
        let said = String::from_utf8(output.stdout).ok()?;
        output.status.success().then(|| said.trim().to_owned())
    }
    fn job(label: &str) -> String {
        format!("{}/{label}", Self::domain())
    }
    fn domain() -> String {
        format!("gui/{}", rustix::process::getuid().as_raw())
    }
    fn agent(&self, label: &str) -> PathBuf {
        self.library
            .join("LaunchAgents")
            .join(format!("{label}.plist"))
    }
    /// Whether launchd runs this program from our file. A test in another home folder must not
    /// touch the program of the owner.
    fn loaded(&self, label: &str) -> bool {
        let said = self.ask("launchctl", &["print", &Self::job(label)], None);
        let ours = format!("path = {}", self.agent(label).display());
        said.is_some_and(|said| said.lines().any(|line| line.trim() == ours))
    }
    fn load(&self, label: &str) -> io::Result<()> {
        if self.loaded(label) {
            return Ok(());
        }
        // launchd may still be busy with the end of the one before.
        for _ in 0..5 {
            let words = ["bootstrap", &Self::domain()];
            self.ask("launchctl", &words, Some(&self.agent(label)));
            if self.loaded(label) {
                return Ok(());
            }
            sleep(self.patience / 30);
        }
        Err(io::Error::other("launchd did not take the caption program"))
    }
    fn unload(&self, label: &str) -> io::Result<()> {
        if !self.loaded(label) {
            return Ok(());
        }
        self.ask("launchctl", &["bootout", &Self::job(label)], None);
        let began = Instant::now();
        while self.loaded(label) {
            if began.elapsed() > self.patience {
                return Err(io::Error::other("The caption program did not end"));
            }
            sleep(Duration::from_millis(100));
        }
        Ok(())
    }
    /// The owner turned it off for good.
    fn turned_off(&self) -> bool {
        let said = self.ask("launchctl", &["print-disabled", &Self::domain()], None);
        said.is_some_and(|said| {
            said.lines().any(|line| {
                line.split_once("=>").is_some_and(|(name, state)| {
                    name.trim() == format!("\"{FORMER_CAPTIONS}\"")
                        && matches!(state.trim().trim_end_matches(','), "disabled" | "true")
                })
            })
        })
    }
    /// The description of the program for launchd, with the new names.
    fn description(&self, folder: &AppFolder) -> io::Result<String> {
        let former = self.agent(FORMER_CAPTIONS);
        let text = match String::from_utf8(fs::read(&former)?) {
            Ok(text) if text.contains("<plist") => text,
            _ => self
                .ask("plutil", &["-convert", "xml1", "-o", "-"], Some(&former))
                .ok_or_else(|| io::Error::other("The launch agent cannot be read"))?,
        };
        let path = |path: &Path| {
            path.to_string_lossy()
                .replace('&', "&amp;")
                .replace('<', "&lt;")
                .replace('>', "&gt;")
        };
        Ok(text
            .replace(FORMER_CAPTIONS, CAPTIONS)
            .replace(&path(&folder.former), &path(&folder.own))
            .replace(
                &format!("/Captions/{}", PROGRAM[1]),
                &format!("/Captions/{}", PROGRAM[0]),
            ))
    }
}

impl System for Mac {
    fn stop_captions(&self) -> io::Result<()> {
        self.unload(FORMER_CAPTIONS)
    }
    fn captions_again(&self) -> io::Result<()> {
        if !self.captions_left() || self.turned_off() {
            return Ok(());
        }
        self.load(FORMER_CAPTIONS)
    }
    fn captions_left(&self) -> bool {
        self.agent(FORMER_CAPTIONS).exists()
    }
    fn name_captions(&self, folder: &AppFolder) -> io::Result<bool> {
        if !self.captions_left() {
            return Ok(false);
        }
        let (former, now) = (self.agent(FORMER_CAPTIONS), self.agent(CAPTIONS));
        self.unload(FORMER_CAPTIONS)?;
        let text = self.description(folder)?;
        let partial = now.with_extension("partial");
        let _ = fs::remove_file(&partial);
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&partial)?
            .write_all(text.as_bytes())?;
        fs::set_permissions(
            &partial,
            fs::Permissions::from_mode(fs::metadata(&former)?.mode() & 0o755),
        )?;
        fs::rename(&partial, &now)?;
        if self.turned_off() {
            self.ask("launchctl", &["disable", &Self::job(CAPTIONS)], None);
        } else {
            // The former description goes only when the new one works.
            self.load(CAPTIONS)?;
        }
        fs::remove_file(former)?;
        Ok(true)
    }
    fn settings(&self, folder: &AppFolder) -> io::Result<()> {
        // The earliest app wrote it, and the app still reads what it finds there.
        let key = "bootstrapPath";
        let named = |mac: &Self| mac.ask("defaults", &["read", FORMER_ID, key], None);
        let inside = |named: Option<String>| {
            named.is_some_and(|named| Path::new(&named).starts_with(&folder.former))
        };
        if inside(named(self)) {
            // The usual place is known without it.
            self.ask("defaults", &["delete", FORMER_ID, key], None);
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
            .join("Chromium/Partitions/instagram-proof-v1/Cookies.earlier");
        // The caption keys of the earliest screens are locked with the same key.
        let needed = fs::read_to_string(folder.own.join("Operations/caption-settings.json"))
            .ok()
            .and_then(|text| serde_json::from_str::<serde_json::Value>(&text).ok())
            .is_some_and(|value| value["secret"].is_string());
        if keys && !needed {
            for service in FORMER_KEYS {
                let words = ["delete-generic-password", "-s", service];
                if self.ask("security", &words, None).is_some() {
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
            let entries = fs::read_dir(self.library.join(kept));
            for entry in entries.into_iter().flatten().flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                let rest = name.strip_prefix(FORMER_ID);
                if !rest.is_some_and(|rest| rest.is_empty() || rest.starts_with('.')) {
                    continue;
                }
                if name == format!("{FORMER_ID}.plist") {
                    // Otherwise the system writes it back from its memory.
                    self.ask("defaults", &["delete", FORMER_ID], None);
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
