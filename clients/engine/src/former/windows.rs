//! Windows: there was no caption program. The folder of the earlier installation, its notes in
//! the registry and an empty folder are left.
use super::System;
use crate::{
    bootstrap,
    platform::{KeyStore, Keys},
};
use muselens_core::app_folder::AppFolder;
use std::{
    env, fs, io,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

const NO_WINDOW: u32 = 0x0800_0000;
const NOTES: &str = "InstagramScrapper";
const AT_SIGN_IN: &str = r"Microsoft\Windows\CurrentVersion\Run";
/// `desktop/tests/moving-windows.mjs` names a place of its own below `HKCU\Software` here, so
/// that it never touches the entries of an installed app.
const TRIES: &str = "MUSELENS_TRIES_REGISTRY";
/// Electron names the entry after the ID of the app.
const FORMER_ID: &str = "kr.co.neostation.InstagramScrapper.Chromium.Windows";

/// Windows gives the key of the connection back only with the words that it was kept with.
pub const FORMER_TOKEN_CONTEXT: &[u8] = b"Scrapper.Windows.Chromium.enrollment.v1";
/// Keep a key from before 0.00.14 with the present words. Any other stays as it is.
pub fn protect_anew(key: &Path) {
    let secret = bootstrap::read_regular(key, Keys::MAXIMUM, true)
        .and_then(|protected| Keys::reveal_former(&protected));
    let Ok(secret) = secret else { return };
    let kept =
        Keys::protect(&secret).and_then(|bytes| bootstrap::atomic_private(key, &bytes, true));
    if let Err(error) = kept {
        eprintln!("The key of the connection stays as it was kept: {error}");
    }
}

pub struct Pc {
    local: PathBuf,
    /// The place in the registry that holds what programs note for this user.
    software: String,
}
impl Pc {
    pub fn this() -> Option<Self> {
        let local = PathBuf::from(env::var_os("LOCALAPPDATA")?);
        let mut software = r"HKCU\Software".to_owned();
        if let Some(place) = env::var_os(TRIES) {
            software = format!(r"{software}\{}", place.to_str()?);
        }
        Some(Self { local, software })
    }
}
fn registry(words: &[&str]) -> bool {
    let root = env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into());
    Command::new(Path::new(&root).join(r"System32\reg.exe"))
        .args(words)
        .creation_flags(NO_WINDOW)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

impl System for Pc {
    fn stop_captions(&self) -> io::Result<()> {
        Ok(())
    }
    fn captions_again(&self) -> io::Result<()> {
        Ok(())
    }
    fn name_captions(&self, _: &AppFolder) -> io::Result<bool> {
        Ok(false)
    }
    fn captions_left(&self) -> bool {
        false
    }
    fn settings(&self, _: &AppFolder) -> io::Result<()> {
        Ok(())
    }
    fn forget(&self, folder: &AppFolder, _keys: bool) -> Vec<String> {
        let mut gone = Vec::new();
        let key = folder.own.join("data").join("client").join("agent.token");
        if key.exists() {
            protect_anew(&key);
        }
        // The computers for captions that no program ever asked.
        let plan = folder
            .own
            .join("Operations")
            .join("caption-destinations.json");
        if fs::remove_file(&plan).is_ok() {
            gone.push(plan.display().to_string());
        }
        let program = self.local.join("Programs").join("InstagramScrapper");
        // Only what setup put there, and never the folder that this program runs from.
        let ours = program.join("Scrapper.exe").is_file() || program.join("unins000.exe").is_file();
        let here = env::current_exe().is_ok_and(|here| here.starts_with(&program));
        if !here {
            // Windows moves no folder with a file that somebody has open. So all of it goes or
            // nothing, and what a power cut left goes the next time.
            let away = program.with_extension("removed");
            let _ = fs::remove_dir_all(&away);
            if ours && fs::rename(&program, &away).is_ok() {
                gone.push(program.display().to_string());
                let _ = fs::remove_dir_all(&away);
            }
            let notes = format!(r"{}\{NOTES}", self.software);
            if !program.exists() && registry(&["delete", &notes, "/f"]) {
                gone.push(notes);
            }
            let at_sign_in = format!(r"{}\{AT_SIGN_IN}", self.software);
            if registry(&["delete", &at_sign_in, "/v", FORMER_ID, "/f"]) {
                gone.push(format!(r"{at_sign_in}\{FORMER_ID}"));
            }
        }
        // The one around the former data folder, when nothing else is in it.
        if let Some(around) = folder.former.parent()
            && fs::remove_dir(around).is_ok()
        {
            gone.push(around.display().to_string());
        }
        gone
    }
}
