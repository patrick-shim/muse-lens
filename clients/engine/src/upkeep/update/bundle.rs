//! macOS, and later Linux: the app is one folder that changes places with the new one.
use super::{
    install::{Machine, Problem, Step},
    remove,
};
use rustix::{
    fs::{CWD, RenameFlags, renameat_with},
    process::{Pid, Signal, kill_process, test_kill_process},
};
use std::{
    fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};

pub struct Bundle {
    /// `/Applications/MuseLens.app`
    app: PathBuf,
    /// The other one: first the new version, then the one before. In the same folder, so
    /// changing places is one step and never leaves the place empty.
    other: PathBuf,
    /// Where the disk image is opened.
    disk: PathBuf,
}
impl Bundle {
    pub fn new(app: &Path, work: &Path) -> Option<Self> {
        let name = app.file_name()?.to_str()?;
        // Neither the disk image of the first installation nor the read-only place from
        // which macOS runs an app that was never moved.
        let settled = !app.starts_with("/Volumes")
            && !app
                .components()
                .any(|part| part.as_os_str() == "AppTranslocation");
        (settled && app.is_absolute() && name.ends_with(".app")).then(|| Self {
            app: app.to_owned(),
            other: app.with_file_name(format!(".{name}.update")),
            disk: work.join("disk"),
        })
    }
    fn close_disk(&self) {
        if self.disk.exists() {
            let _ = run("/usr/bin/hdiutil", &["detach", "-force"], &[&self.disk]);
            let _ = fs::remove_dir(&self.disk);
        }
    }
    fn unpack(&self, package: &Path, build: i64) -> Step {
        fs::create_dir_all(&self.disk)?;
        run(
            "/usr/bin/hdiutil",
            &[
                "attach",
                "-readonly",
                "-nobrowse",
                "-noautoopen",
                "-mountpoint",
            ],
            &[&self.disk, package],
        )?;
        run(
            "/usr/bin/ditto",
            &[],
            &[&only_app(&self.disk)?, &self.other],
        )?;
        run(
            "/usr/bin/codesign",
            &["--verify", "--deep", "--strict"],
            &[&self.other],
        )?;
        let known = identity(&self.other, "CFBundleIdentifier")?
            == identity(&self.app, "CFBundleIdentifier")?;
        if !known || identity(&self.other, "CFBundleVersion")? != build.to_string() {
            return Err(Problem::NotGenuine);
        }
        Ok(())
    }
}

/// The app in a disk image. Its file name may be another than the installed one has: the owner
/// can rename an app, and so can a release.
fn only_app(disk: &Path) -> io::Result<PathBuf> {
    let mut apps = Vec::new();
    for entry in fs::read_dir(disk)? {
        let entry = entry?;
        if entry.file_type()?.is_dir() && entry.path().extension().is_some_and(|end| end == "app") {
            apps.push(entry.path());
        }
    }
    match <[PathBuf; 1]>::try_from(apps) {
        Ok([app]) => Ok(app),
        Err(_) => Err(io::Error::other("The disk image does not hold one app.")),
    }
}

/// Longer than a slow disk needs for the whole app. The app is closed meanwhile, so a tool of the
/// system that hangs must not keep it from starting again.
const PATIENCE: Duration = Duration::from_secs(10 * 60);

fn run(program: &str, options: &[&str], paths: &[&Path]) -> io::Result<String> {
    // They say a few lines at most, so nobody has to read before they end.
    let mut child = Command::new(program)
        .args(options)
        .args(paths)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let until = Instant::now() + PATIENCE;
    while child.try_wait()?.is_none() {
        if Instant::now() >= until {
            child.kill()?;
            child.wait()?;
            return Err(io::Error::new(
                io::ErrorKind::TimedOut,
                format!("{program} did not end"),
            ));
        }
        sleep(Duration::from_millis(20));
    }
    let output = child.wait_with_output()?;
    if output.status.success() {
        return Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned());
    }
    let said = String::from_utf8_lossy(&output.stderr).trim().to_owned();
    eprintln!("{program}: {said}");
    Err(if said.contains("No space left") {
        io::ErrorKind::StorageFull.into()
    } else if said.contains("not permitted") || said.contains("Permission denied") {
        io::ErrorKind::PermissionDenied.into()
    } else {
        io::Error::other(said)
    })
}
fn identity(app: &Path, key: &str) -> io::Result<String> {
    run(
        "/usr/bin/plutil",
        &["-extract", key, "raw", "-o", "-"],
        &[&app.join("Contents").join("Info.plist")],
    )
}
fn pid(process: u32) -> Option<Pid> {
    Pid::from_raw(i32::try_from(process).ok()?)
}

impl Machine for Bundle {
    fn prepare(&self, package: &Path, build: i64) -> Step {
        self.close_disk();
        remove(&self.other)?;
        let unpacked = self.unpack(package, build);
        self.close_disk();
        if unpacked.is_err() {
            let _ = remove(&self.other);
        }
        unpacked
    }
    fn replace(&self, _package: &Path, _build: i64) -> Step {
        renameat_with(CWD, &self.app, CWD, &self.other, RenameFlags::EXCHANGE)
            .map_err(|error| io::Error::from(error).into())
    }
    fn restore(&self, build: i64) -> Step {
        if !self.other.exists() || identity(&self.app, "CFBundleVersion")? != build.to_string() {
            return Ok(());
        }
        self.replace(&self.other, build)
    }
    fn forget(&self) -> io::Result<()> {
        self.close_disk();
        remove(&self.other)
    }
    fn start(&self, arguments: &[&str]) -> io::Result<()> {
        // Through the system, so that the app does not count as a part of this program.
        Command::new("/usr/bin/open")
            // Behind the window that the owner may be using.
            .args(["-g", "-n"])
            .arg(&self.app)
            .arg("--args")
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .status()?
            .success()
            .then_some(())
            .ok_or_else(|| io::Error::other("The system did not open the app."))
    }
    fn alive(&self, process: u32) -> bool {
        pid(process).is_some_and(|pid| test_kill_process(pid).is_ok())
    }
    fn stop(&self, process: u32) {
        let Some(pid) = pid(process) else { return };
        for signal in [Signal::TERM, Signal::KILL] {
            if kill_process(pid, signal).is_err() {
                return;
            }
            for _ in 0..60 {
                if !self.alive(process) {
                    return;
                }
                sleep(Duration::from_millis(500));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_app_in_the_image_may_have_another_file_name() {
        let disk = tempfile::tempdir().unwrap();
        assert!(only_app(disk.path()).is_err());
        let app = disk.path().join("NewName.app");
        fs::create_dir(&app).unwrap();
        // The image also holds a link to the folder of the applications.
        std::os::unix::fs::symlink("/", disk.path().join("Applications")).unwrap();
        assert_eq!(only_app(disk.path()).unwrap(), app);
        fs::create_dir(disk.path().join("Second.app")).unwrap();
        assert!(only_app(disk.path()).is_err());
    }
}
