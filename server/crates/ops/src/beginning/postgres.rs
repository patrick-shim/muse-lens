//! PostgreSQL in a container of its own, for a home that has none. It is no part of the release:
//! an update of the server never touches it, and its records are in a volume of Docker.
use super::{
    settings::{Reached, secret},
    unmade,
};
use crate::base::{config::DeploymentSettings, filesystem::Directory, process};
use muselens_core::{Error, Result};
use muselens_postgres::base::{connection::read_protected_text, provisioning::Administrator};
use std::{fs, net::IpAddr, path::Path, time::Duration};

/// The container and its volume.
pub(super) const NAME: &str = "muselens-database";
pub(super) const IMAGE: &str =
    "postgres:18.7-alpine@sha256:8b91ad9fee480dd9c050dd82285299bd6922db2a7cf19afb00fdb936ec561ce5";
/// What the container needs from the folder of the settings: its certificate and, only while
/// somebody works as its superuser, a password.
pub(super) const FOR_IT: &str = "database";
/// The same in the volume, beside the records.
const INSIDE: &str = "/var/lib/postgresql/muselens";
const SHORT: Duration = Duration::from_secs(60);

async fn docker(arguments: &[&str]) -> Result<String> {
    let said = process::docker(&process::arguments(arguments), SHORT).await?;
    Ok(String::from_utf8_lossy(&said).trim().to_owned())
}
pub(super) async fn docker_answers() -> Result<()> {
    docker(&["compose", "version"])
        .await
        .map_err(|_| Error::unavailable("Docker Compose is missing. Install its plugin first."))?;
    docker(&["version", "--format", "{{.Server.Version}}"])
        .await
        .map(drop)
        .map_err(|_| {
            Error::unavailable("Docker does not answer. Install it, and let this account use it.")
        })
}

/// Containers of every network reach the computer itself there, and nobody outside does.
pub(super) async fn own_address(port: u16) -> Result<Reached> {
    let form = "{{range .IPAM.Config}}{{.Gateway}} {{end}}";
    let said = docker(&["network", "inspect", "bridge", "--format", form]).await?;
    said.split_whitespace()
        .filter_map(|word| word.parse::<IpAddr>().ok())
        .find(IpAddr::is_ipv4)
        .map(|address| Reached::own(address, port))
        .ok_or_else(|| Error::unavailable("Docker has no network of its own on this computer."))
}

pub(super) fn free(reached: &Reached) -> Result<()> {
    std::net::TcpListener::bind((reached.address, reached.port))
        .map(drop)
        .map_err(|_| {
            Error::conflict(&format!(
                "Another program uses port {} of this computer. Name another one for PostgreSQL with --database-port.",
                reached.port
            ))
        })
}

/// The home that a container or volume of this name was made for.
async fn made_for(kind: &str) -> Option<String> {
    let label = match kind {
        "container" => "{{index .Config.Labels \"muselens.home\"}}",
        _ => "{{index .Labels \"muselens.home\"}}",
    };
    docker(&[kind, "inspect", NAME, "--format", label])
        .await
        .ok()
}
/// Records of an earlier server are never taken over in silence.
pub(super) async fn nothing_there(home: &Path) -> Result<()> {
    for kind in ["container", "volume"] {
        if made_for(kind).await.is_some() {
            return Err(Error::conflict(&format!(
                "Docker has a {kind} named {NAME} already, which may hold the records of another server than the one in {}.",
                home.display()
            )));
        }
    }
    Ok(())
}

/// Makes what is missing: also when only the container is gone, or its records with it.
pub async fn start(home: &Path, settings: &DeploymentSettings) -> Result<()> {
    let label = format!("muselens.home={}", home.display());
    let ours = home.display().to_string();
    for kind in ["container", "volume"] {
        if made_for(kind).await.is_some_and(|other| other != ours) {
            return Err(Error::conflict(
                "The database container on this computer belongs to another server.",
            ));
        }
    }
    if made_for("container").await.is_some() {
        return docker(&["start", NAME]).await.map(drop);
    }
    let volume = format!("{NAME}:/var/lib/postgresql");
    // An image that is there stays, so a computer without internet can bring its own.
    if docker(&["image", "inspect", IMAGE]).await.is_err() {
        process::docker(
            &process::arguments(&["pull", "--quiet", IMAGE]),
            Duration::from_secs(1800),
        )
        .await
        .map_err(|_| Error::unavailable("PostgreSQL could not be fetched. Is there internet?"))?;
    }
    docker(&["volume", "create", "--label", &label, NAME]).await?;
    password(home)?;
    let given = home.join("settings").join(FOR_IT);
    let give = format!(
        "install -d -o postgres -g postgres -m 700 {INSIDE} && install -o postgres -g postgres -m 600 /given/* {INSIDE}/"
    );
    docker(&[
        "run",
        "--rm",
        "--network",
        "none",
        "--volume",
        &volume,
        "--volume",
        &format!("{}:/given:ro", given.display()),
        "--entrypoint",
        "sh",
        IMAGE,
        "-c",
        &give,
    ])
    .await?;
    let policy = &settings.postgres_policy;
    let began = docker(&[
        "run",
        "--detach",
        "--name",
        NAME,
        "--label",
        &label,
        "--restart",
        "unless-stopped",
        "--stop-timeout",
        "60",
        "--shm-size",
        "256m",
        "--log-driver",
        "local",
        "--volume",
        &volume,
        "--publish",
        &format!("{}:{}:5432", settings.postgres_address, policy.port),
        "--env",
        &format!("POSTGRES_PASSWORD_FILE={INSIDE}/password"),
        "--env",
        "POSTGRES_INITDB_ARGS=--auth-host=scram-sha-256",
        IMAGE,
        "postgres",
        "-c",
        "ssl=on",
        "-c",
        &format!("ssl_cert_file={INSIDE}/server.crt"),
        "-c",
        &format!("ssl_key_file={INSIDE}/server.key"),
    ])
    .await;
    if began.is_err() {
        // It was made and did not start. The volume stays: it may hold records.
        let _ = docker(&["rm", "--force", NAME]).await;
        return Err(Error::unavailable(&format!(
            "PostgreSQL could not be started at {}:{}. When another program uses that port, stop it and do the same again.",
            settings.postgres_address, policy.port
        )));
    }
    Ok(())
}

fn password_file(home: &Path) -> std::path::PathBuf {
    home.join("settings").join(FOR_IT).join("password")
}
/// The one of the superuser until [`seal`], which a run after a cut finds again.
fn password(home: &Path) -> Result<String> {
    let file = password_file(home);
    if !file.exists() {
        let folder = home.join("settings").join(FOR_IT);
        Directory::open(&folder, false, true)?.publish("password", secret().as_bytes())?;
    }
    Ok(read_protected_text(&file, 32, 128)?.trim().to_owned())
}

/// Its superuser, once it takes connections. The first start makes the files and takes a while.
pub async fn administrator(home: &Path, settings: &DeploymentSettings) -> Result<Administrator> {
    let password = password(home)?;
    let administrator = Administrator::new(&settings.postgres_policy, "postgres", &password);
    for _ in 0..60 {
        if administrator.answers().await {
            return Ok(administrator);
        }
        // Once it was sealed, it needs the new password first. No command line ever holds it.
        let _ = give_password(home).await;
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    Err(Error::unavailable(
        "PostgreSQL started and does not answer. See: docker logs muselens-database",
    ))
}
async fn give_password(home: &Path) -> Result<()> {
    let inside = format!("{INSIDE}/password");
    let file = password_file(home).display().to_string();
    docker(&["cp", "--quiet", &file, &format!("{NAME}:{inside}")]).await?;
    let take = format!(
        "chown postgres:postgres {inside} && printf '%s\\n' '\\set given `cat {inside}`' \"ALTER ROLE postgres PASSWORD :'given';\" | psql --no-psqlrc --quiet --username postgres --set ON_ERROR_STOP=1"
    );
    docker(&["exec", NAME, "sh", "-c", &take]).await.map(drop)
}

/// From now on its superuser comes only through Docker, and no file has a password for it.
pub async fn seal(home: &Path) -> Result<()> {
    // Only the first start reads the file, but it has to be there every time.
    let forget = format!(
        "psql --no-psqlrc --quiet --command 'ALTER ROLE postgres PASSWORD NULL' && : > {INSIDE}/password"
    );
    docker(&["exec", "--user", "postgres", NAME, "sh", "-c", &forget]).await?;
    match fs::remove_file(password_file(home)) {
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => Err(unmade(
            "The first password of PostgreSQL could not be removed from the settings.",
        )(error)),
        _ => Ok(()),
    }
}
