//! The two settings files and the secrets they name, all in `settings` in the home of the server.
use super::{Database, Existing, Wishes, certificate, defaults, here, postgres, units, unmade};
use crate::base::{
    config::{DeploymentSettings, NO_PROXY, parse_environment},
    filesystem::Directory,
};
use muselens_core::{
    Error, Result,
    base::zone,
    setup::{admin_password, settings::trusted_certificate},
};
use muselens_language::spoken;
use muselens_postgres::base::connection::DatabaseRole;
use std::{fmt::Write, fs, net::IpAddr, path::Path};
use uuid::Uuid;

const FOLDER: &str = "settings";
/// A name that is never given out.
const NO_OUTSIDE: &str = "outside.invalid";
/// Of a database that is made here.
pub(super) const DATABASE: &str = "muselens";

/// What a server uses at most, as in `compose.unified.yaml`.
const CORES: usize = 6;

/// How the server and the programs beside it reach PostgreSQL.
pub(super) struct Reached {
    pub(super) host: String,
    pub(super) address: IpAddr,
    pub(super) port: u16,
    pub(super) name: String,
}
impl Reached {
    pub(super) fn own(address: IpAddr, port: u16) -> Self {
        Self {
            host: address.to_string(),
            address,
            port,
            name: DATABASE.into(),
        }
    }
}
impl From<&Existing> for Reached {
    fn from(existing: &Existing) -> Self {
        Self {
            host: existing.host.clone(),
            address: existing.address,
            port: existing.port,
            name: existing.name.clone(),
        }
    }
}

/// Both Docker Compose and the programs have to read the same from a line.
fn plain(text: &str) -> bool {
    !text.is_empty()
        && text.trim() == text
        && !text.contains(['$', '`', '"', '\'', '\\', '#', ':'])
        && !text.contains(char::is_control)
}
fn whole(path: &Path) -> bool {
    path.is_absolute() && path.to_str().is_some_and(plain)
}

pub(super) fn fit(wishes: &Wishes) -> Result<()> {
    if rustix::process::geteuid().is_root() {
        return Err(Error::invalid(
            "The server does not run as root. Do this with an account of its own that may use Docker.",
        ));
    }
    if !whole(&wishes.home) || !whole(&wishes.photos) {
        return Err(Error::invalid(
            "The folders need whole paths without quotes, colons and signs such as $ and #.",
        ));
    }
    if !units::fits(&wishes.home) {
        return Err(Error::invalid(
            "The home of the server needs a path of letters, numbers and . _ - + @ only, as systemd reads it too.",
        ));
    }
    if wishes.photos.starts_with(&wishes.home) || wishes.home.starts_with(&wishes.photos) {
        return Err(Error::invalid(
            "The folder of the photos and the home of the server must be apart.",
        ));
    }
    if !wishes.address.is_private() {
        return Err(Error::invalid(
            "The address must be the one of this computer at home, such as 192.168.0.10.",
        ));
    }
    if !plain(&wishes.owner) || wishes.owner.len() > 128 {
        return Err(Error::invalid(
            "The name of the owner has signs that do not fit.",
        ));
    }
    let password = wishes.password.as_deref();
    if password.is_some_and(|password| !admin_password::may_be_new(password)) {
        return Err(Error::invalid(
            "The password needs 14 letters or more and no space at its ends.",
        ));
    }
    if let Database::Existing(existing) = &wishes.database
        && !(plain(&existing.host) && plain(&existing.name))
    {
        return Err(Error::invalid(
            "The host or the name of the database has signs that do not fit.",
        ));
    }
    defaults(&wishes.time_zone).map(drop)
}

pub(super) fn secret() -> String {
    hex::encode(rand::random::<[u8; 32]>())
}
fn file_of(role: DatabaseRole) -> &'static str {
    match role {
        DatabaseRole::Runtime => "postgres_runtime_dsn",
        DatabaseRole::Schema => "postgres_schema_dsn",
        DatabaseRole::Backup => "postgres_backup_dsn",
    }
}
fn credential(reached: &Reached, role: DatabaseRole) -> String {
    format!(
        "host={} port={} dbname={} user={} password={} sslmode=verify-full sslrootcert={}\n",
        reached.host,
        reached.port,
        reached.name,
        role.name(),
        secret(),
        trusted_certificate(&reached.host),
    )
}

type Lines = Vec<(&'static str, String)>;

/// What Docker Compose reads, and what the programs of the operator read.
fn lines(wishes: &Wishes, reached: &Reached, archive: Uuid) -> (Lines, Lines) {
    let folder = |name: &str| wishes.home.join(name).display().to_string();
    let file = |name: &str| folder(&format!("{FOLDER}/{name}"));
    let (outside, proxy) = wishes.outside.as_ref().map_or_else(
        || (NO_OUTSIDE.into(), NO_PROXY.to_string()),
        |outside| (outside.name.clone(), outside.proxy.to_string()),
    );
    let both: Lines = vec![
        ("MUSELENS_BIND_ADDRESS", wishes.address.to_string()),
        ("MUSELENS_HTTP_PORT", wishes.port.to_string()),
        ("MUSELENS_ADMIN_FQDN", outside),
        ("MUSELENS_TRUSTED_EDGE_ADDRESS", proxy),
        ("MUSELENS_ADMIN_USERNAME", wishes.owner.clone()),
        ("MUSELENS_STAGING_HOST_PATH", folder("staging")),
        (
            "MUSELENS_ARCHIVE_HOST_PATH",
            wishes.photos.display().to_string(),
        ),
        ("MUSELENS_ARCHIVE_UUID", archive.to_string()),
        ("MUSELENS_POSTGRES_HOST", reached.host.clone()),
        ("MUSELENS_POSTGRES_ADDRESS", reached.address.to_string()),
        ("MUSELENS_POSTGRES_PORT", reached.port.to_string()),
        ("MUSELENS_POSTGRES_DATABASE", reached.name.clone()),
        ("MUSELENS_POSTGRES_CA_FILE", file("database-ca.crt")),
        ("MUSELENS_ADMIN_PASSWORD_FILE", file("admin_password")),
        ("MUSELENS_SESSION_SECRET_FILE", file("session_secret")),
        (
            "MUSELENS_TOKEN_DERIVATION_SECRET_FILE",
            file("token_derivation_secret"),
        ),
        (
            "MUSELENS_CONTAINER_UID",
            rustix::process::geteuid().as_raw().to_string(),
        ),
        (
            "MUSELENS_CONTAINER_GID",
            rustix::process::getegid().as_raw().to_string(),
        ),
    ];
    let runtime = file(file_of(DatabaseRole::Runtime));
    let mut server = both.clone();
    server.extend([
        ("MUSELENS_UPDATES_DIR", folder("updates")),
        (zone::NAME, wishes.time_zone.clone()),
        ("MUSELENS_DATABASE_SETTINGS_DIR", file("database-settings")),
        ("MUSELENS_STANDALONE_RUNTIME_DSN_FILE", runtime.clone()),
        ("MUSELENS_BACKUP_DIR", folder("backups")),
        ("MUSELENS_IMAGE_EVIDENCE_DIR", folder("evidence")),
    ]);
    // Docker refuses a limit above what the computer has.
    if let Some(cores) = here::cores().filter(|cores| *cores < CORES) {
        server.push(("MUSELENS_CPU_LIMIT", cores.to_string()));
    }
    let mut operator = both;
    operator.extend([
        ("MUSELENS_POSTGRES_RUNTIME_DSN_FILE", runtime),
        (
            "MUSELENS_POSTGRES_SCHEMA_DSN_FILE",
            file(file_of(DatabaseRole::Schema)),
        ),
        (
            "MUSELENS_POSTGRES_BACKUP_DSN_FILE",
            file(file_of(DatabaseRole::Backup)),
        ),
        ("MUSELENS_BACKUP_DIR", folder("backups")),
        ("MUSELENS_IMAGE_EVIDENCE_DIR", folder("evidence")),
        ("MUSELENS_POSTGRES_CLIENT_IMAGE", postgres::IMAGE.into()),
        (muselens_language::VARIABLE, spoken().name().into()),
    ]);
    if matches!(wishes.database, Database::Own { .. }) {
        operator.push(("MUSELENS_POSTGRES_CONTAINER", postgres::NAME.into()));
    }
    (server, operator)
}
fn text(of: &Lines) -> String {
    let mut text = String::new();
    for (key, value) in of {
        let _ = writeln!(text, "{key}={value}");
    }
    text
}

/// Refuses what the programs would refuse, before anything is written.
pub(super) fn check(wishes: &Wishes, reached: &Reached, archive: Uuid) -> Result<()> {
    let (_, operator) = lines(wishes, reached, archive);
    let values = parse_environment(text(&operator).as_bytes())?;
    let file = wishes.home.join(FOLDER).join("operator.env");
    DeploymentSettings::from_values(wishes.home.clone(), file, values).map(drop)
}

/// All of them or none: the folder gets its name when everything is in it.
pub(super) fn write(wishes: &Wishes, reached: &Reached, archive: Uuid) -> Result<()> {
    let failed = unmade("The settings could not be written.");
    let place = wishes.home.join(FOLDER);
    if place.exists() {
        return Err(Error::conflict(
            "There is a settings folder without operator.env. Look at it, and move it away.",
        ));
    }
    let partial = wishes.home.join(".settings.partial");
    if partial.exists() {
        fs::remove_dir_all(&partial).map_err(&failed)?;
    }
    let folder = Directory::open(&partial, true, true)?;
    let put = |name: &str, text: &str| folder.publish(name, text.as_bytes()).map(drop);
    for role in DatabaseRole::ALL {
        put(file_of(role), &credential(reached, role))?;
    }
    let random = || hex::encode(rand::random::<[u8; 12]>());
    // With an end of its line: people read it with `cat`, and the prompt would stick to it.
    let password = wishes.password.clone().unwrap_or_else(random);
    put("admin_password", &format!("{password}\n"))?;
    put("session_secret", &secret())?;
    put("token_derivation_secret", &secret())?;
    match &wishes.database {
        Database::Own { .. } => {
            let made = certificate::of(reached.address)?;
            put("database-ca.crt", &made.authority)?;
            let first = Directory::open(&partial.join(postgres::FOR_IT), true, true)?;
            for (name, text) in [("server.crt", made.certificate), ("server.key", made.key)] {
                first.publish(name, text.as_bytes())?;
            }
        }
        Database::Existing(existing) => {
            let authority = fs::read_to_string(&existing.authority)
                .ok()
                .filter(|text| text.contains("-----BEGIN CERTIFICATE-----"))
                .ok_or_else(|| {
                    Error::invalid("The certificate authority of the database could not be read.")
                })?;
            put("database-ca.crt", &authority)?;
        }
    }
    let (server, operator) = lines(wishes, reached, archive);
    put("server.env", &text(&server))?;
    put("operator.env", &text(&operator))?;
    fs::rename(&partial, &place)
        .and_then(|()| fs::File::open(&wishes.home)?.sync_all())
        .map_err(failed)
}
