//! What systemd has to know so that updates and backups go by themselves. Only `root` can tell
//! it, so this writes the commands for a person to run, and does nothing itself.
use crate::{readiness::probes, update::settings_of};
use muselens_core::{Error, Result, services::control::Configurations};
use muselens_postgres::{
    base::connection::DatabaseRole, profiles::configurations::ConfigurationRepository,
};
use std::{fmt::Write, fs, path::Path};

/// The name of each unit, and whether systemd starts it by itself.
const UNITS: [(&str, bool); 5] = [
    ("muselens-update.service", false),
    ("muselens-update.timer", true),
    ("muselens-update.path", true),
    ("muselens-backup.service", false),
    ("muselens-backup.timer", true),
];
const PLACE: &str = "/etc/systemd/system";
const BACKUP_TIME: &str = "03:20";
const END: &str = "END_OF_UNIT";

/// What the templates of a release leave open.
pub(super) struct Open<'a> {
    pub(super) home: &'a str,
    pub(super) operator: String,
    pub(super) zone: &'a str,
    pub(super) time: &'a str,
}

/// systemd reads a space, a quote and a percent sign in a path in its own way.
pub(super) fn fits(home: &Path) -> bool {
    let plain = |sign: char| sign.is_alphanumeric() || "/._-+@".contains(sign);
    home.to_str().is_some_and(|home| home.chars().all(plain))
}

/// The commands that put the units of the installed release into place and start them.
pub async fn commands(home: &Path) -> Result<String> {
    let home = home.canonicalize().map_err(|_| not_installed())?;
    let templates = home.join("current/systemd");
    let settings = settings_of(&home)?;
    let pool = probes::pool(&settings, DatabaseRole::Runtime).await?;
    let known = ConfigurationRepository::new(pool.clone())
        .list_config_revisions()
        .await;
    pool.close().await;
    let active = known?.into_iter().find(|one| one.active);
    let zone = active
        .as_ref()
        .and_then(|one| one.document["publication"]["calendar_timezone"].as_str())
        .ok_or_else(|| Error::conflict("The server has no settings yet."))?;
    let time = settings.values.get("MUSELENS_BACKUP_TIME");
    let open = Open {
        home: home
            .to_str()
            .filter(|_| fits(&home))
            .ok_or_else(|| Error::invalid("systemd cannot use the path of this folder."))?,
        operator: rustix::process::geteuid().as_raw().to_string(),
        zone,
        time: time.map_or(BACKUP_TIME, |time| match time.trim() {
            "" => BACKUP_TIME,
            time => time,
        }),
    };
    script(&templates, &open)
}
fn not_installed() -> Error {
    Error::unavailable("No server is installed in this folder.")
}

pub(super) fn script(templates: &Path, open: &Open<'_>) -> Result<String> {
    let mut script = String::from("set -eu\n");
    for (name, _) in UNITS {
        let text = fs::read_to_string(templates.join(name)).map_err(|_| not_installed())?;
        let text = text
            .replace("@HOME@", open.home)
            .replace("@OPERATOR@", &open.operator)
            .replace("@ZONE@", open.zone)
            .replace("@TIME@", open.time);
        let _ = write!(script, "cat > {PLACE}/{name} <<'{END}'\n{text}{END}\n");
    }
    let started: Vec<_> = UNITS
        .iter()
        .filter(|unit| unit.1)
        .map(|unit| unit.0)
        .collect();
    let _ = write!(
        script,
        "systemctl daemon-reload\nsystemctl enable --now {}\n",
        started.join(" ")
    );
    Ok(script)
}
