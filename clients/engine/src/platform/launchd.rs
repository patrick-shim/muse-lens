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
    /// After so long launchd knows whether a program started, and is done with one that ended.
    moment: Duration,
}

/// What launchd says about a program that it took from our file.
#[derive(Clone, Copy, PartialEq)]
enum Stands {
    Well,
    /// It does not start it. It keeps what it knew of the file it began with, and refuses
    /// another one in its place, as after an update, until it is told of the program anew.
    Refused,
}
impl Stands {
    /// `print` names the way the last start ended, 78 when launchd could not start it at all.
    fn read(said: &str) -> Self {
        let has = |wanted: &str| said.lines().any(|line| line.trim() == wanted);
        let ended = |line: &str| line.trim().starts_with("last exit code = 78");
        if !has("state = running") && said.lines().any(ended) {
            Self::Refused
        } else {
            Self::Well
        }
    }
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
            moment: Duration::from_secs(1),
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
    /// Nothing unless launchd runs this program from our file. A test in another home folder
    /// must not touch the program of the owner.
    fn stands(&self, label: &str) -> Option<Stands> {
        let said = self.ask(&["print", &Self::job(label)], None)?;
        let ours = format!("path = {}", self.agent(label).display());
        let known = said.lines().any(|line| line.trim() == ours);
        known.then(|| Stands::read(&said))
    }
    /// Starts it, unless it runs already, and tells how it stands then.
    fn start(&self, label: &str) -> Option<Stands> {
        self.ask(&["kickstart", &Self::job(label)], None);
        sleep(self.moment);
        self.stands(label)
    }
    fn load(&self, label: &str) -> io::Result<()> {
        // launchd may still be busy with the end of the one before.
        for _ in 0..5 {
            let words = ["bootstrap", &Self::domain()];
            self.ask(&words, Some(&self.agent(label)));
            if self.stands(label).is_some() {
                return Ok(());
            }
            sleep(self.moment);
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
    /// that runs already stays as it is, and one that the owner turned off stays off. False
    /// when it does not start.
    pub fn set_up(
        &self,
        label: &str,
        program: &Path,
        words: &[&str],
        every: Duration,
    ) -> io::Result<bool> {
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
            return Ok(false);
        }
        if self.stands(label).is_some() {
            match self.start(label) {
                Some(Stands::Well) => return Ok(true),
                Some(Stands::Refused) => {
                    self.ask(&["bootout", &Self::job(label)], None);
                }
                // Without an answer it may well run, so nothing ends it.
                None => {}
            }
        }
        self.load(label)?;
        Ok(self.start(label) == Some(Stands::Well))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    /// A `launchctl` that keeps what it loaded in files, and what it was asked in one more.
    /// Like the one of macOS it starts nothing in the place of the file that it began with.
    fn launchd(home: &Path) -> Launchd {
        let launchctl = home.join("launchctl");
        let script = format!(
            r#"#!/bin/sh
cd '{}'
echo "$1" >> asked
case $1 in
  print) [ -f loaded ] && echo "	path = $(cat loaded)" && cat "$([ -f refuses ] && echo refuses || echo well)" ;;
  bootout) rm -f loaded; [ -f forever ] || rm -f refuses ;;
  print-disabled) cat disabled 2>/dev/null || true ;;
  bootstrap) printf %s "$3" > loaded ;;
esac
"#,
            home.display()
        );
        fs::write(&launchctl, script).unwrap();
        fs::set_permissions(&launchctl, fs::Permissions::from_mode(0o700)).unwrap();
        fs::write(home.join("well"), WELL).unwrap();
        Launchd {
            library: home.join("Library"),
            launchctl,
            moment: Duration::ZERO,
        }
    }
    const WELL: &str = "\tstate = not running\n\tlast exit code = 0\n";
    const REFUSES: &str = "\tstate = not running\n\tlast exit code = 78: EX_CONFIG\n\tproperties = runatload | needs LWCR update\n";
    fn asked(home: &Path) -> String {
        let asked = fs::read_to_string(home.join("asked")).unwrap();
        fs::remove_file(home.join("asked")).unwrap();
        asked
    }
    fn begun(home: &Path) -> bool {
        asked(home).contains("bootstrap")
    }

    #[test]
    fn a_program_that_launchd_refuses_after_an_update_is_told_to_it_anew() {
        let home = tempfile::tempdir().unwrap();
        let home = home.path();
        let launchd = launchd(home);
        let set_up = || {
            launchd
                .set_up(
                    "sample",
                    &home.join("captions"),
                    &[],
                    Duration::from_secs(300),
                )
                .unwrap()
        };
        assert!(set_up());
        asked(home);
        // One that is well is only started.
        assert!(set_up());
        assert!(!asked(home).contains("boot"));

        fs::write(home.join("refuses"), REFUSES).unwrap();
        assert!(set_up());
        assert!(asked(home).contains("bootout\nbootstrap"));
        assert!(!home.join("refuses").exists());

        // It is told when that does not help either.
        fs::write(home.join("refuses"), REFUSES).unwrap();
        fs::write(home.join("forever"), "").unwrap();
        assert!(!set_up());
    }

    #[test]
    fn a_program_that_runs_is_not_ended_for_what_came_before() {
        let running = REFUSES.replace("not running", "running");
        assert!(Stands::read(&running) == Stands::Well);
        assert!(Stands::read(REFUSES) == Stands::Refused);
        // As macOS says it while it waits to try once more.
        let waits = REFUSES.replace("not running", "spawn scheduled");
        assert!(Stands::read(&waits) == Stands::Refused);
        assert!(Stands::read(WELL) == Stands::Well);
        assert!(Stands::read("\tlast exit code = (never exited)\n") == Stands::Well);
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
