//! PostgreSQL in a container of its own, for a home that has none. It is no part of the release:
//! an update of the server never touches it, and its records are in a volume of Docker.
use super::{settings::Reached, unmade};
use crate::base::{config::DeploymentSettings, process};
use muselens_core::{Error, Result};
use muselens_postgres::base::{connection::read_protected_text, provisioning::Administrator};
use std::{fs, net::IpAddr, path::Path, time::Duration};

/// The container and its volume.
pub(super) const NAME: &str = "muselens-database";
pub(super) const IMAGE: &str =
    "postgres:18.7-alpine@sha256:8b91ad9fee480dd9c050dd82285299bd6922db2a7cf19afb00fdb936ec561ce5";
/// What the container gets once, in the folder of the settings.
pub(super) const FIRST: &str = "database-first";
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

pub(super) async fn start(home: &Path, settings: &DeploymentSettings) -> Result<()> {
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
    let first = home.join("settings").join(FIRST);
    let give = format!(
        "install -d -o postgres -g postgres -m 700 {INSIDE} && install -o postgres -g postgres -m 600 /first/* {INSIDE}/"
    );
    docker(&[
        "run",
        "--rm",
        "--network",
        "none",
        "--volume",
        &volume,
        "--volume",
        &format!("{}:/first:ro", first.display()),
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
        // It was made and did not start. Nothing is in it yet, and the volume stays.
        let _ = docker(&["rm", "--force", NAME]).await;
        return Err(Error::unavailable(&format!(
            "PostgreSQL could not be started at {}:{}. Another program may use that port: name another with --database-port in an empty home.",
            settings.postgres_address, policy.port
        )));
    }
    Ok(())
}

/// Its superuser, once it takes connections. The first start makes the files and takes a while.
pub(super) async fn administrator(
    home: &Path,
    settings: &DeploymentSettings,
) -> Result<Administrator> {
    let file = home.join("settings").join(FIRST).join("password");
    let password = read_protected_text(&file, 32, 128)?;
    let administrator = Administrator::new(&settings.postgres_policy, "postgres", password.trim());
    for _ in 0..60 {
        if administrator.answers().await {
            return Ok(administrator);
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
    Err(Error::unavailable(
        "PostgreSQL started and does not answer. See: docker logs muselens-database",
    ))
}

/// From now on its superuser comes only through Docker, and no file has a password for it.
pub(super) async fn seal(home: &Path) -> Result<()> {
    // Only the first start reads the file, but it has to be there every time.
    let forget = format!(
        "psql --no-psqlrc --quiet --command 'ALTER ROLE postgres PASSWORD NULL' && : > {INSIDE}/password"
    );
    docker(&["exec", "--user", "postgres", NAME, "sh", "-c", &forget]).await?;
    let first = home.join("settings").join(FIRST);
    if first.exists() {
        fs::remove_dir_all(first).map_err(unmade(
            "The first password of PostgreSQL could not be removed from the settings.",
        ))?;
    }
    Ok(())
}
