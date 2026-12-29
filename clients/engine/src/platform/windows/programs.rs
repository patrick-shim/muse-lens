//! The programs that Windows itself brings.
use std::{
    env, io,
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Stdio},
};

const NO_WINDOW: u32 = 0x0800_0000;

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
