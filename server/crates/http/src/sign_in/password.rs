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
        let chosen = settings.admin_password_chosen_file.clone();
        Self::of(&settings.admin_password_file, chosen)
    }
    fn of(installed: &Path, chosen: Option<PathBuf>) -> Result<Self> {
        let installed = read_protected_text(installed, 12, 4096)?;
        let kept = chosen.as_deref().map(kept).transpose()?.flatten();
        let now = admin_password::holding(&installed, kept.as_deref());
        // One that gave way does not come back with an older file of the installation.
        if let (Some(file), true) = (&chosen, kept.is_some() && now == installed)
            && std::fs::remove_file(file).is_err()
        {
            tracing::warn!(event = "admin_password_before_stays");
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn a_password_that_gave_way_never_comes_back() {
        let folder = tempfile::tempdir().unwrap();
        let root = folder.path().canonicalize().unwrap();
        std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700)).unwrap();
        let (file, chosen) = (root.join("installed"), root.join("admin_password"));
        let starts_with = |installed: &str| {
            keep_protected_text(&file, installed).unwrap();
            AdminPassword::of(&file, Some(chosen.clone())).unwrap()
        };
        let holds = |password: AdminPassword| password.now().unwrap().to_string();

        let first = starts_with("the first password");
        first.change("one that is chosen").unwrap();
        assert_eq!(
            holds(starts_with("the first password")),
            "one that is chosen"
        );
        assert_eq!(
            holds(starts_with("one after forgetting")),
            "one after forgetting"
        );
        assert_eq!(
            holds(starts_with("the first password")),
            "the first password"
        );
        // One that cannot be read stops the server instead of bringing back another.
        std::fs::create_dir(&chosen).unwrap();
        assert!(AdminPassword::of(&file, Some(chosen.clone())).is_err());
    }
}
