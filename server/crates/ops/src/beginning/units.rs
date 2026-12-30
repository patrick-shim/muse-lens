//! What systemd has to know so that updates and backups go by themselves. Only `root` can tell
//! it, so this writes the commands, for a person to run or for `sudo`.
use crate::{readiness::probes, update::settings_of};
use muselens_core::{Error, Result, services::control::Configurations};
use muselens_postgres::{
    base::connection::DatabaseRole, profiles::configurations::ConfigurationRepository,
};
use std::{fmt::Write, fs, path::Path, process::Stdio};
use tokio::{io::AsyncWriteExt, process::Command};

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

/// The units of the installed release, filled in for this computer.
pub struct Units(Vec<(&'static str, String)>);

pub async fn of(home: &Path) -> Result<Units> {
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
    Units::filled(&templates, &open)
}
fn not_installed() -> Error {
    Error::unavailable("No server is installed in this folder.")
}

fn started() -> impl Iterator<Item = &'static str> {
    UNITS.iter().filter(|unit| unit.1).map(|unit| unit.0)
}

impl Units {
    pub(super) fn filled(templates: &Path, open: &Open<'_>) -> Result<Self> {
        let fill = |name| {
            let text = fs::read_to_string(templates.join(name)).map_err(|_| not_installed())?;
            let text = text
                .replace("@HOME@", open.home)
                .replace("@OPERATOR@", &open.operator)
                .replace("@ZONE@", open.zone)
                .replace("@TIME@", open.time);
            Ok((name, text))
        };
        UNITS
            .iter()
            .map(|unit| fill(unit.0))
            .collect::<Result<_>>()
            .map(Self)
    }

    /// The commands that put them into place and start them.
    pub fn script(&self) -> String {
        let mut script = String::from("set -eu\n");
        for (name, text) in &self.0 {
            let _ = write!(script, "cat > {PLACE}/{name} <<'{END}'\n{text}{END}\n");
        }
        let started: Vec<_> = started().collect();
        let _ = write!(
            script,
            "systemctl daemon-reload\nsystemctl enable --now {}\n",
            started.join(" ")
        );
        script
    }

    /// Whether systemd has these very units and starts them by itself.
    pub async fn are_known(&self) -> bool {
        let same = |(name, text): &(&str, String)| {
            fs::read_to_string(Path::new(PLACE).join(name)).is_ok_and(|there| there == *text)
        };
        self.0.iter().all(same)
            && Command::new("systemctl")
                .args(["is-active", "--quiet"])
                .args(started())
                .status()
                .await
                .is_ok_and(|ended| ended.success())
    }

    /// Runs the commands as `root`. `sudo` asks for the password at the terminal, if there is a
    /// person. False when it cannot be done here.
    pub async fn register(&self, person: bool) -> bool {
        if !Path::new("/run/systemd/system").is_dir() {
            return false;
        }
        let mut command = if rustix::process::geteuid().is_root() {
            Command::new("sh")
        } else {
            let mut command = Command::new("sudo");
            command.args(if person {
                None
            } else {
                Some("--non-interactive")
            });
            command.arg("sh");
            command
        };
        let run = async {
            let mut child = command
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()?;
            if let Some(mut stdin) = child.stdin.take() {
                stdin.write_all(self.script().as_bytes()).await?;
            }
            child.wait().await
        };
        run.await.is_ok_and(|ended| ended.success())
    }
}
