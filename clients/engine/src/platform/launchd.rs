//! launchd, the part of macOS that starts programs by itself. It compiles on Linux, too, for the
//! tests.
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::Duration,
};

pub struct Launchd {
    /// `~/Library`
    library: PathBuf,
    launchctl: PathBuf,
}

/// A path as it stands in a description for launchd.
fn text(path: &Path) -> String {
    path.to_string_lossy()
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

impl Launchd {
    pub fn this() -> Option<Self> {
        Some(Self {
            library: PathBuf::from(std::env::var_os("HOME")?).join("Library"),
            launchctl: PathBuf::from("/bin/launchctl"),
        })
    }
    /// What it says when it succeeds.
    fn ask(&self, words: &[&str], file: Option<&Path>) -> Option<String> {
        let mut command = Command::new(&self.launchctl);
        command.stdin(Stdio::null()).stderr(Stdio::null());
        let output = command.args(words).args(file).output().ok()?;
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
        let said = self.ask(&["print", &Self::job(label)], None);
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
            self.ask(&words, Some(&self.agent(label)));
            if self.loaded(label) {
                return Ok(());
            }
            sleep(Duration::from_secs(1));
        }
        Err(io::Error::other("launchd did not take the caption program"))
    }
    /// The owner turned it off for good.
    fn turned_off(&self, label: &str) -> bool {
        let said = self.ask(&["print-disabled", &Self::domain()], None);
        said.is_some_and(|said| {
            said.lines().any(|line| {
                line.split_once("=>").is_some_and(|(name, state)| {
                    name.trim() == format!("\"{label}\"")
                        && matches!(state.trim().trim_end_matches(','), "disabled" | "true")
                })
            })
        })
    }
    /// Writes in one step what launchd reads about a program.
    fn describe(&self, label: &str, description: &str) -> io::Result<()> {
        let now = self.agent(label);
        let partial = now.with_extension("partial");
        let _ = fs::remove_file(&partial);
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&partial)?
            .write_all(description.as_bytes())?;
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
            self.describe(label, &description)?;
        }
        if self.turned_off(label) {
            return Ok(());
        }
        self.load(label)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A `launchctl` that keeps what it loaded in files, and what it was asked in one more.
    fn launchd(home: &Path) -> Launchd {
        let launchctl = home.join("launchctl");
        let script = format!(
            r#"#!/bin/sh
cd '{}'
echo "$1" >> asked
case $1 in
  print) [ -f loaded ] && echo "path = $(cat loaded)" ;;
  print-disabled) cat disabled 2>/dev/null || true ;;
  bootstrap) printf %s "$3" > loaded ;;
esac
"#,
            home.display()
        );
        fs::write(&launchctl, script).unwrap();
        fs::set_permissions(&launchctl, fs::Permissions::from_mode(0o700)).unwrap();
        let library = home.join("Library");
        Launchd { library, launchctl }
    }
    fn begun(home: &Path) -> bool {
        let asked = fs::read_to_string(home.join("asked")).unwrap();
        fs::remove_file(home.join("asked")).unwrap();
        asked.contains("bootstrap")
    }

    #[test]
    fn a_program_is_set_up_once_and_stays_off_when_the_owner_wants_it() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let launchd = launchd(home);
        let program = home.join("Tom & Jerry").join("captions");
        let set_up = || {
            launchd
                .set_up("sample", &program, &["--follow"], Duration::from_secs(300))
                .unwrap();
            begun(home)
        };
        assert!(set_up());
        let agent = launchd.agent("sample");
        let description = fs::read_to_string(&agent).unwrap();
        assert!(description.contains("Tom &amp; Jerry/captions</string>"));
        assert!(description.contains("<string>--follow</string>"));
        assert!(description.contains("<integer>300</integer>"));
        let mode = fs::metadata(&agent).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);

        // launchd knows it already, and a description that the owner changed stays.
        fs::write(&agent, "changed").unwrap();
        assert!(!set_up());
        assert_eq!(fs::read_to_string(&agent).unwrap(), "changed");

        fs::remove_file(home.join("loaded")).unwrap();
        fs::write(home.join("disabled"), "\t\"sample\" => disabled").unwrap();
        assert!(!set_up());
        assert!(!home.join("loaded").exists());
    }
}
