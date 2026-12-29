//! launchd, the part of macOS that starts programs by itself. It compiles on Linux, too, for the
//! tests.
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

pub struct Launchd {
    /// `~/Library`
    pub library: PathBuf,
    /// Where `launchctl`, `defaults`, `plutil` and `security` lie, when not in the system.
    pub tools: Option<PathBuf>,
    /// How long a program may take to end.
    pub patience: Duration,
}

/// A path as it stands in a description for launchd.
pub fn text(path: &Path) -> String {
    path.to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

impl Launchd {
    pub fn this() -> Option<Self> {
        Some(Self {
            library: PathBuf::from(std::env::var_os("HOME")?).join("Library"),
            tools: None,
            // launchd itself waits twenty seconds before it ends a program by force.
            patience: Duration::from_secs(30),
        })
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
    pub fn ask(&self, name: &str, words: &[&str], file: Option<&Path>) -> Option<String> {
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
    pub fn agent(&self, label: &str) -> PathBuf {
        self.library
            .join("LaunchAgents")
            .join(format!("{label}.plist"))
    }
    /// Whether launchd runs this program from our file. A test in another home folder must not
    /// touch the program of the owner.
    pub fn loaded(&self, label: &str) -> bool {
        let said = self.ask("launchctl", &["print", &Self::job(label)], None);
        let ours = format!("path = {}", self.agent(label).display());
        said.is_some_and(|said| said.lines().any(|line| line.trim() == ours))
    }
    pub fn load(&self, label: &str) -> io::Result<()> {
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
    pub fn unload(&self, label: &str) -> io::Result<()> {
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
    pub fn turned_off(&self, label: &str) -> bool {
        let said = self.ask("launchctl", &["print-disabled", &Self::domain()], None);
        said.is_some_and(|said| {
            said.lines().any(|line| {
                line.split_once("=>").is_some_and(|(name, state)| {
                    name.trim() == format!("\"{label}\"")
                        && matches!(state.trim().trim_end_matches(','), "disabled" | "true")
                })
            })
        })
    }
    pub fn turn_off(&self, label: &str) {
        self.ask("launchctl", &["disable", &Self::job(label)], None);
    }
    /// Writes in one step what launchd reads about a program.
    pub fn describe(&self, label: &str, description: &str, mode: u32) -> io::Result<()> {
        let now = self.agent(label);
        let partial = now.with_extension("partial");
        let _ = fs::remove_file(&partial);
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&partial)?
            .write_all(description.as_bytes())?;
        fs::set_permissions(&partial, fs::Permissions::from_mode(mode))?;
        fs::rename(&partial, &now)
    }
    /// Starts the program now, when the owner signs in, and so often after it has ended. One
    /// that launchd knows already stays as it is, and one that the owner turned off stays off.
    pub fn set_up(
        &self,
        label: &str,
        program: &Path,
        words: &[&str],
        every: Duration,
    ) -> io::Result<()> {
        if !self.agent(label).exists() {
            fs::create_dir_all(self.library.join("LaunchAgents"))?;
            let words: String = words
                .iter()
                .map(|word| format!("    <string>{word}</string>\n"))
                .collect();
            let description = format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{label}</string>
  <key>ProgramArguments</key>
  <array>
    <string>{program}</string>
{words}  </array>
  <key>RunAtLoad</key>
  <true/>
  <key>StartInterval</key>
  <integer>{seconds}</integer>
</dict>
</plist>
"#,
                program = text(program),
                seconds = every.as_secs(),
            );
            self.describe(label, &description, 0o600)?;
        }
        if self.turned_off(label) {
            return Ok(());
        }
        self.load(label)
    }
}
