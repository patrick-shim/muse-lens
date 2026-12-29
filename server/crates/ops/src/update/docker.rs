//! The Docker host. The only place that changes what runs. It belongs to the operator
//! account of the host: the server's own container has no access to Docker at all.
use super::{Host, Installed};
use crate::{
    backup,
    base::{config::DeploymentSettings, process},
    readiness::probes,
};
use async_trait::async_trait;
use muselens_core::{Error, ErrorKind, Result};
use muselens_postgres::base::connection::DatabaseRole;
use serde::Deserialize;
use std::{
    ffi::{OsStr, OsString},
    fs,
    io::Write,
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

const PROJECT: &str = "muselens";
const IMAGE: &str = "muselens-backend";
pub(super) const COMPOSE: &str = "compose.unified.yaml";
/// Settings that stay when the release changes.
pub(super) const SERVER_SETTINGS: &str = "settings/server.env";
/// The settings of the operator's programs. The backup and the caption source read them too.
pub(super) const OPERATOR_SETTINGS: &str = "settings/operator.env";
/// The settings that a release brings.
pub(super) const RELEASE_SETTINGS: &str = "release.env";

pub struct DockerHost<'a> {
    pub home: PathBuf,
    pub settings: &'a DeploymentSettings,
}

#[derive(Deserialize)]
struct Health {
    status: String,
    version: String,
}

/// A value of a settings file for Compose. Those files hold more names than the
/// operator's own settings.
pub(super) fn value<'a>(settings: &'a str, name: &str) -> Option<&'a str> {
    settings
        .lines()
        .find_map(|line| line.strip_prefix(name)?.strip_prefix('='))
}

/// The image that a release runs.
fn image(release: &Path) -> Option<String> {
    let settings = fs::read_to_string(release.join(RELEASE_SETTINGS)).ok()?;
    Some(format!(
        "{IMAGE}:{}",
        value(&settings, "MUSELENS_IMAGE_TAG")?
    ))
}

/// The same value `compose.unified.yaml` reads.
fn tag(build: i64) -> String {
    format!("build-{build}")
}

impl DockerHost<'_> {
    async fn compose(&self, release: &Path, tail: &[&str], limit: Duration) -> Result<Vec<u8>> {
        let mut command = process::arguments(&["compose", "--project-name", PROJECT]);
        let mut option = |name: &str, path: PathBuf| {
            command.extend([OsString::from(name), path.into_os_string()]);
        };
        option("--env-file", self.home.join(SERVER_SETTINGS));
        option("--env-file", release.join(RELEASE_SETTINGS));
        option("--project-directory", release.to_owned());
        option("--file", release.join(COMPOSE));
        command.extend(process::arguments(tail));
        process::docker(&command, limit).await
    }

    /// Run a reviewed script of a release with `psql`.
    async fn run_script(
        &self,
        role: DatabaseRole,
        script: &Path,
        options: &[&str],
        values: &[&str],
    ) -> Result<()> {
        let private =
            crate::base::filesystem::Directory::open(&self.settings.backup_directory, true, false)?;
        let temporary = probes::tempfile_directory(private.path())?;
        let service = temporary.join("change.conf");
        let result = async {
            self.settings
                .database(role)?
                .write_service_file(&service, "muselens_core")?;
            let mut command = probes::postgres_client_arguments(self.settings, &service);
            command.extend(process::arguments(options));
            command.extend(process::arguments(&[
                "--volume",
                &format!("{}:/change.sql:ro", script.display()),
                &self.settings.postgres_client_image,
                "psql",
                "--no-psqlrc",
                "--quiet",
                "--set=ON_ERROR_STOP=1",
            ]));
            command.extend(values.iter().map(|value| format!("--set={value}").into()));
            command.push("--file=/change.sql".into());
            process::docker(&command, Duration::from_secs(1800)).await
        }
        .await;
        let _ = fs::remove_file(service);
        let _ = fs::remove_dir(temporary);
        result.map(drop)
    }

    async fn answer(&self, path: &str) -> Result<Vec<u8>> {
        process::capture(
            OsStr::new("curl"),
            &process::arguments(&[
                "--fail",
                "--silent",
                "--noproxy",
                "*",
                "--connect-timeout",
                "5",
                "--max-time",
                "15",
                &format!("{}{path}", self.settings.base_url),
            ]),
            Duration::from_secs(20),
        )
        .await
    }
}

#[async_trait]
impl Host for DockerHost<'_> {
    async fn load(&self, release: &Path, build: i64) -> Result<()> {
        let image = format!("{IMAGE}:{}", tag(build));
        let inspect = process::arguments(&["image", "inspect", "--format", "{{.Id}}", &image]);
        let archive = release.join("image.tar.gz");
        if process::docker(&inspect, Duration::from_secs(30))
            .await
            .is_err()
        {
            process::docker(
                &[
                    OsString::from("load"),
                    OsString::from("--input"),
                    archive.clone().into_os_string(),
                ],
                Duration::from_secs(900),
            )
            .await?;
            process::docker(&inspect, Duration::from_secs(30))
                .await
                .map_err(|_| Error::conflict("The release does not hold its own image."))?;
        }
        write_new(
            &release.join(RELEASE_SETTINGS),
            &format!("MUSELENS_IMAGE_TAG={}\n", tag(build)),
        )?;
        self.compose(release, &["config", "--quiet"], Duration::from_secs(30))
            .await
            .map_err(|_| Error::conflict("The settings of this server do not fit the release."))?;
        Ok(())
    }

    async fn database(&self) -> Result<String> {
        let pool = probes::pool(self.settings, DatabaseRole::Backup).await?;
        let read = async {
            let mut transaction = pool.begin().await?;
            sqlx::query("SET LOCAL search_path=pg_catalog")
                .execute(&mut *transaction)
                .await?;
            sqlx::query_scalar::<_, String>(include_str!(
                "../../../postgres/sql/compact/identity.sql"
            ))
            .fetch_one(&mut *transaction)
            .await
        }
        .await;
        pool.close().await;
        read.map_err(|_| Error::unavailable("The database schema could not be read."))
    }

    async fn change_database(&self, script: &Path) -> Result<()> {
        // What a script exports stays with the backups.
        let exports = self.settings.backup_directory.join("database-changes");
        crate::base::filesystem::Directory::open(&exports, true, false)?;
        let export = format!("{}.jsonl", chrono::Utc::now().format("%Y%m%dT%H%M%S%3fZ"));
        self.run_script(
            DatabaseRole::Schema,
            script,
            &["--volume", &format!("{}:/export", exports.display())],
            &[&format!("export_file=/export/{export}")],
        )
        .await
    }

    async fn record(&self, release: &Path, installed: &Installed, database: &str) -> Result<()> {
        let pool = probes::pool(self.settings, DatabaseRole::Backup).await?;
        let present = sqlx::query_scalar::<_, serde_json::Value>(
            "SELECT document FROM library.settings WHERE category='deployment' AND name='product' AND active",
        )
        .fetch_optional(&pool)
        .await;
        pool.close().await;
        let present = present
            .map_err(|_| Error::unavailable("The version in the database could not be read."))?
            .unwrap_or_default();
        self.run_script(
            DatabaseRole::Runtime,
            &release.join("database/product-release.sql"),
            &[],
            &[
                &format!("product_version={}", installed.version),
                &format!("product_build={}", installed.build),
                &format!(
                    "previous_version={}",
                    present["version"].as_str().unwrap_or_default()
                ),
                &format!(
                    "previous_build={}",
                    present["build"]
                        .as_i64()
                        .map(|build| build.to_string())
                        .unwrap_or_default()
                ),
                &format!("schema_digest={database}"),
            ],
        )
        .await
    }

    async fn back_up(&self, kept: bool) -> Result<()> {
        let path = if kept {
            backup::create_before_change(self.settings).await?
        } else {
            backup::create_scheduled(self.settings).await?.path
        };
        println!("backup-ok {}", path.display());
        Ok(())
    }

    async fn stands_still(&self) -> Result<bool> {
        probes::stands_still(self.settings).await
    }

    async fn idle(&self) -> Result<bool> {
        let pool = probes::pool(self.settings, DatabaseRole::Runtime).await?;
        let work = probes::active_work_on(&pool).await;
        pool.close().await;
        match work {
            Ok(work) => Ok(work.ensure_idle().is_ok()),
            // An active caption is told this way.
            Err(error) if error.kind == ErrorKind::Conflict => Ok(false),
            Err(error) => Err(error),
        }
    }

    async fn stop(&self, release: &Path) -> Result<()> {
        let limit = Duration::from_secs(self.settings.stop_timeout_seconds);
        self.compose(release, &["stop"], limit).await.map(drop)
    }

    async fn start(&self, release: &Path) -> Result<()> {
        let wait = self.settings.wait_seconds;
        let limit = Duration::from_secs(self.settings.stop_timeout_seconds + wait + 30);
        self.compose(
            release,
            &[
                "up",
                "--detach",
                "--wait",
                "--wait-timeout",
                &wait.to_string(),
                "--no-build",
                "--pull",
                "never",
                "--remove-orphans",
            ],
            limit,
        )
        .await
        .map(drop)
    }

    async fn works(&self, release: &Path, version: &str) -> bool {
        let running = self
            .compose(
                release,
                &["ps", "--format", "{{.Image}} {{.State}} {{.Health}}"],
                Duration::from_secs(30),
            )
            .await
            .ok()
            .and_then(|text| String::from_utf8(text).ok());
        let (Some(expected), Some(running)) = (image(release), running) else {
            return false;
        };
        if running.trim() != format!("{expected} running healthy") {
            return false;
        }
        let healthy = match self.answer("/healthz").await {
            Ok(body) => serde_json::from_slice::<Health>(&body)
                .is_ok_and(|health| health.status == "ok" && health.version == version),
            Err(_) => false,
        };
        healthy && self.answer("/readyz").await.is_ok()
    }

    async fn unload(&self, release: &Path) {
        if let Some(image) = image(release) {
            let _ = process::docker(
                &process::arguments(&["image", "rm", &image]),
                Duration::from_secs(120),
            )
            .await;
        }
    }
}

pub(super) fn write_new(path: &Path, content: &str) -> Result<()> {
    let failed = |_| Error::unavailable("The settings of the release could not be written.");
    let folder = path.parent().unwrap_or(Path::new("."));
    let partial = path.with_extension("partial");
    let _ = fs::remove_file(&partial);
    let mut file = fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&partial)
        .map_err(failed)?;
    file.write_all(content.as_bytes())
        .and_then(|()| file.sync_all())
        .and_then(|()| fs::rename(&partial, path))
        .and_then(|()| fs::File::open(folder)?.sync_all())
        .map_err(failed)
}
