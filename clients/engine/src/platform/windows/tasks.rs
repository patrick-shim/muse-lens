//! The Task Scheduler, the part of Windows that starts programs by itself. An ordinary user may
//! use it, and finds the task there by its name, also to turn it off.
use super::{
    Identity,
    programs::{done, system},
};
use crate::platform::Beside;
use std::{fs, io, path::Path, thread::sleep, time::Duration};

pub struct TaskScheduler;

/// All users of a computer share the names, so each has one of its own.
fn own(name: &str) -> io::Result<String> {
    Ok(format!("{name}.{}", user()?))
}
fn user() -> io::Result<String> {
    let user = Identity::current().and_then(|user| user.name());
    user.map_err(io::Error::other)
}
fn ask(words: &[&str]) -> io::Result<()> {
    done(system("schtasks.exe").args(words))
}
fn text(raw: &str) -> String {
    raw.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}
/// It begins again so often, only while this user is signed in. A task at sign-in would need an
/// administrator. Without these settings Windows would end it after three days and on battery.
fn describe(user: &str, program: &str, words: &[&str], every: Duration) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <Triggers>
    <TimeTrigger>
      <Repetition><Interval>PT{seconds}S</Interval></Repetition>
      <StartBoundary>2020-01-01T00:00:00</StartBoundary>
    </TimeTrigger>
  </Triggers>
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
  </Settings>
  <Actions Context="Author">
    <Exec><Command>{program}</Command><Arguments>{words}</Arguments></Exec>
  </Actions>
</Task>
"#,
        seconds = every.as_secs(),
        program = text(program),
        words = text(&words.join(" ")),
    )
}

impl Beside for TaskScheduler {
    fn keep(name: &str, program: &Path, words: &[&str], every: Duration) -> io::Result<bool> {
        let task = own(name)?;
        // It answers with success also when the task runs already.
        if ask(&["/Run", "/TN", &task]).is_ok() {
            return Ok(true);
        }
        // The owner turned it off.
        if ask(&["/Query", "/TN", &task]).is_ok() {
            return Ok(false);
        }
        let command = program.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        let file = program.with_extension("task.xml");
        let description: Vec<u8> = format!("\u{feff}{}", describe(&user()?, command, words, every))
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect();
        fs::write(&file, description)?;
        let xml = file.to_str().ok_or(io::ErrorKind::InvalidInput)?;
        let made = ask(&["/Create", "/TN", &task, "/XML", xml]);
        let _ = fs::remove_file(&file);
        made?;
        ask(&["/Run", "/TN", &task]).map(|()| true)
    }
    fn forget(name: &str) -> io::Result<()> {
        let task = own(name)?;
        if ask(&["/Query", "/TN", &task]).is_err() {
            return Ok(());
        }
        if ask(&["/End", "/TN", &task]).is_ok() {
            // The person check that it may have started ends a moment later.
            sleep(Duration::from_secs(2));
        }
        ask(&["/Delete", "/F", "/TN", &task])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whatever becomes of the test, the task goes.
    struct Trace(String);
    impl Drop for Trace {
        fn drop(&mut self) {
            let _ = TaskScheduler::forget(&self.0);
        }
    }

    /// The real one, with a name of its own and a program that does nothing.
    #[test]
    fn a_task_is_kept_once_stays_off_and_is_forgotten() {
        let trace = Trace(format!("MuseLens test {}", uuid::Uuid::new_v4()));
        let name = trace.0.as_str();
        let folder = tempfile::tempdir().unwrap();
        // The path has what has a meaning in the description, too.
        let program = folder.path().join("a & b.exe");
        let root = std::env::var_os("SystemRoot").unwrap();
        fs::copy(Path::new(&root).join(r"System32\rundll32.exe"), &program).unwrap();
        let keep = || TaskScheduler::keep(name, &program, &["--follow"], Duration::from_secs(300));
        let task = own(name).unwrap();
        assert!(keep().unwrap());
        assert!(keep().unwrap());
        assert!(!program.with_extension("task.xml").exists());
        ask(&["/Change", "/TN", &task, "/DISABLE"]).unwrap();
        assert!(!keep().unwrap());
        let said = system("schtasks.exe")
            .stdout(std::process::Stdio::piped())
            .args(["/Query", "/XML", "/TN", &task])
            .output()
            .unwrap()
            .stdout;
        let said: String = said
            .into_iter()
            .filter(|b| *b != 0)
            .map(char::from)
            .collect();
        assert!(said.contains("<Enabled>false</Enabled>"), "{said}");
        assert!(said.contains("a &amp; b.exe"), "{said}");
        TaskScheduler::forget(name).unwrap();
        assert!(ask(&["/Query", "/TN", &task]).is_err());
        TaskScheduler::forget(name).unwrap();
    }
}
