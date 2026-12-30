//! The password of the administrator while the server runs, and how it changes.
use muselens_core::{
    Error, Result, setup::admin_password, setup::settings::ProfileProcessSettings,
};
use muselens_postgres::base::connection::{keep_protected_text, read_protected_text};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
};

pub struct AdminPassword {
    installed: String,
    /// Where a chosen one is kept. Without it the password cannot be changed here.
    chosen: Option<PathBuf>,
    now: RwLock<Arc<str>>,
}

fn kept(file: &Path) -> Result<Option<String>> {
    match file.symlink_metadata() {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(None),
        // One that cannot be read must not bring back the password before it.
        _ => read_protected_text(file, 2, 16_384).map(Some),
    }
}

impl AdminPassword {
    pub fn read(settings: &ProfileProcessSettings) -> Result<Self> {
        let installed = read_protected_text(&settings.admin_password_file, 12, 4096)?;
        let chosen = settings.admin_password_chosen_file.clone();
        let kept = chosen.as_deref().map(kept).transpose()?.flatten();
        let now = admin_password::holding(&installed, kept.as_deref());
        Ok(Self {
            now: RwLock::new(now.into()),
            installed,
            chosen,
        })
    }
    pub(crate) fn now(&self) -> Result<Arc<str>> {
        let now = self.now.read();
        Ok(Arc::clone(&*now.map_err(|_| {
            Error::internal("The administration password is not readable.")
        })?))
    }
    /// It is on the disk before it holds.
    pub(crate) fn change(&self, password: &str) -> Result<()> {
        let mut now = self
            .now
            .write()
            .map_err(|_| Error::internal("The administration password is not readable."))?;
        let file = self
            .chosen
            .as_deref()
            .ok_or_else(|| Error::unavailable("This server has no place for a new password."))?;
        keep_protected_text(file, &admin_password::chosen(&self.installed, password))?;
        *now = password.into();
        Ok(())
    }
    #[cfg(test)]
    pub(crate) fn fixed(password: &str, chosen: Option<PathBuf>) -> Arc<Self> {
        Arc::new(Self {
            installed: password.into(),
            chosen,
            now: RwLock::new(password.into()),
        })
    }
}
