//! Windows: the setup program of the first installation replaces the app, and a copy of the
//! folder is the way back.
use super::{
    install::{Machine, Problem, Step, beside, patiently, rename},
    remove,
};
use std::{
    env, fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::Duration,
};

const PROGRAM: &str = "MuseLens.exe";
const NO_WINDOW: u32 = 0x0800_0000;
const DETACHED: u32 = 0x0000_0008;
/// What the setup program knows about the installed version.
const NOTES: [(&str, &str); 2] = [
    ("build.reg", r"HKCU\Software\MuseLens"),
    (
        "setup.reg",
        r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\{F2EC238A-BD01-4BC8-B108-6F12D5C0A078}_is1",
    ),
];
/// What Windows starts once at the next sign-in.
const ONCE: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\RunOnce";
const NAME: &str = "MuseLensUpdate";
/// The setup program found that a part of the app still runs.
const STILL_RUNNING: i32 = 7;

pub struct Setup {
    app: PathBuf,
    kept: PathBuf,
    work: PathBuf,
}
impl Setup {
    pub fn new(app: &Path, work: &Path) -> Option<Self> {
        (app.is_absolute() && app.join(PROGRAM).is_file()).then(|| Self::broken(app, work))
    }
    /// Of an app that may be in pieces.
    pub fn broken(app: &Path, work: &Path) -> Self {
        Self {
            app: app.to_owned(),
            kept: beside(app, ".before-update"),
            work: work.to_owned(),
        }
    }
}

/// A program of the system. Never one of the same name from another folder.
pub(crate) fn system(name: &str) -> Command {
    let root = env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    let mut command = Command::new(Path::new(&root).join("System32").join(name));
    command
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    command
}
pub(crate) fn done(command: &mut Command) -> io::Result<()> {
    let status = command.status()?;
    status
        .success()
        .then_some(())
        .ok_or_else(|| io::Error::other(format!("A system program failed: {status}")))
}
fn copy(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy(&entry.path(), &target)?;
        } else {
            patiently(|| fs::copy(entry.path(), &target))?;
        }
    }
    Ok(())
}

impl Machine for Setup {
    fn prepare(&self, _package: &Path, _build: i64) -> Step {
        remove(&self.kept)?;
        let partial = beside(&self.kept, ".partial");
        remove(&partial)?;
        if let Err(error) = copy(&self.app, &partial) {
            let _ = remove(&partial);
            return Err(error.into());
        }
        for (file, key) in NOTES {
            let note = self.work.join(file);
            done(system("reg.exe").args(["export", key]).arg(note).arg("/y"))?;
        }
        Ok(rename(&partial, &self.kept)?)
    }
    fn replace(&self, package: &Path, _build: i64) -> Step {
        for _ in 0..12 {
            // A virus scanner looks at a program before it may start.
            let status = patiently(|| {
                Command::new(package)
                    .args(["/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART"])
                    .stdin(Stdio::null())
                    .stdout(Stdio::null())
                    .status()
            })?;
            match status.code() {
                Some(0) => return Ok(()),
                // Its last processes end a little after the app.
                Some(STILL_RUNNING) => sleep(Duration::from_secs(5)),
                other => {
                    eprintln!("The setup program ended with {other:?}");
                    return Err(Problem::NotInstalled);
                }
            }
        }
        Err(Problem::NotInstalled)
    }
    /// The setup program takes the app apart and puts it together again. When the power goes
    /// meanwhile, no app is left that could repair itself.
    fn guard(&self, on: bool) {
        let result = if on {
            env::current_exe().and_then(|helper| {
                let command = format!(
                    r#""{}" update-recover "{}""#,
                    helper.display(),
                    self.app.display()
                );
                done(system("reg.exe").args(["add", ONCE, "/v", NAME, "/d", &command, "/f"]))
            })
        } else {
            done(system("reg.exe").args(["delete", ONCE, "/v", NAME, "/f"]))
        };
        if let Err(error) = result {
            eprintln!("The repair after a power cut could not be changed: {error}");
        }
    }
    fn restore(&self, _build: i64) -> Step {
        if !self.kept.exists() {
            return Ok(());
        }
        let aside = beside(&self.app, ".not-used");
        remove(&aside)?;
        if self.app.exists() {
            rename(&self.app, &aside)?;
        }
        if let Err(error) = rename(&self.kept, &self.app) {
            if aside.exists() {
                rename(&aside, &self.app)?;
            }
            return Err(error.into());
        }
        for (file, _) in NOTES {
            done(system("reg.exe").arg("import").arg(self.work.join(file)))?;
        }
        let _ = remove(&aside);
        Ok(())
    }
    fn forget(&self) -> io::Result<()> {
        for left in [".before-update", ".before-update.partial", ".not-used"] {
            remove(&beside(&self.app, left))?;
        }
        Ok(())
    }
    fn start(&self, arguments: &[&str]) -> io::Result<()> {
        Command::new(self.app.join(PROGRAM))
            .args(arguments)
            .creation_flags(DETACHED)
            .current_dir(&self.app)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map(drop)
    }
    fn alive(&self, process: u32) -> bool {
        let output = system("tasklist.exe")
            .args(["/NH", "/FO", "CSV", "/FI", &format!("PID eq {process}")])
            .stdout(Stdio::piped())
            .output();
        output.is_ok_and(|output| {
            String::from_utf8_lossy(&output.stdout).contains(&format!("\"{process}\""))
        })
    }
    fn stop(&self, process: u32) {
        // Not with all its children: after a power cut this program is one of them. The others
        // end when the app is gone.
        let _ = done(system("taskkill.exe").args(["/PID", &process.to_string(), "/F"]));
        for _ in 0..60 {
            if !self.alive(process) {
                return;
            }
            sleep(Duration::from_millis(500));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs::OpenOptions, os::windows::fs::OpenOptionsExt, thread, time::Instant};

    const HELD: Duration = Duration::from_secs(1);

    /// Another program has the file open for a second and shares it with nobody.
    fn hold(file: &Path) -> thread::JoinHandle<()> {
        let held = OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(file)
            .unwrap();
        thread::spawn(move || {
            sleep(HELD);
            drop(held);
        })
    }

    #[test]
    fn a_setup_that_is_still_looked_at_is_waited_for() {
        let folder = tempfile::tempdir().unwrap();
        // It ends well at once without anything to read.
        let package = folder.path().join("setup.exe");
        let root = env::var_os("SystemRoot").unwrap();
        fs::copy(Path::new(&root).join("System32").join("cmd.exe"), &package).unwrap();
        let begun = Instant::now();
        let scanner = hold(&package);
        let refused = Command::new(&package).status().unwrap_err();
        assert_eq!(refused.raw_os_error(), Some(32));
        let setup = Setup::broken(&folder.path().join("app"), folder.path());
        assert!(setup.replace(&package, 1).is_ok());
        assert!(begun.elapsed() >= HELD);
        scanner.join().unwrap();
    }

    #[test]
    fn names_and_files_that_are_held_are_waited_for() {
        let folder = tempfile::tempdir().unwrap();
        let [from, to] = ["package.partial", "package"].map(|name| folder.path().join(name));
        fs::write(&from, "the new app").unwrap();
        let scanner = hold(&from);
        assert!(fs::rename(&from, &to).is_err());
        rename(&from, &to).unwrap();
        scanner.join().unwrap();

        let scanner = hold(&to);
        assert!(fs::remove_file(&to).is_err());
        remove(&to).unwrap();
        assert!(!to.exists());
        scanner.join().unwrap();
    }

    #[test]
    fn a_folder_with_an_open_file_is_waited_for() {
        let folder = tempfile::tempdir().unwrap();
        let [from, to] = ["app.partial", "app"].map(|name| folder.path().join(name));
        fs::create_dir(&from).unwrap();
        fs::write(from.join("part"), "a part").unwrap();
        let scanner = hold(&from.join("part"));
        rename(&from, &to).unwrap();
        assert!(to.join("part").exists());
        scanner.join().unwrap();
    }
}
