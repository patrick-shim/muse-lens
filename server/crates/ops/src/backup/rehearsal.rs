//! Proves that a set becomes a database again, before the day on which it has to. It is restored
//! by the same code as a lost database, into a PostgreSQL of its own that no network reaches and
//! that is gone afterwards. The database in use is never touched, nor is any set.
use super::{names::Kind, restoring, *};
use muselens_postgres::base::provisioning::{self, Administrator};
use muselens_release::shelf::Rehearsal;
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};

/// Held in the folder of the backups by the one that rehearses.
const REHEARSING: &str = ".muselens-rehearsing";
/// Names the folder of the backups, so that the next run finds what a killed one left.
const LABEL: &str = "muselens.rehearsal";
/// Together with the backup and its copy this stays below the two hours that its unit gets.
const LIMIT: Duration = Duration::from_secs(45 * 60);
const SHORT: Duration = Duration::from_secs(60);
/// A dump is compressed and has no indexes. The restored one needs several times its room, and the
/// log of PostgreSQL some more.
const TIMES: u64 = 12;
const BESIDES: u64 = 2 * 1024 * 1024 * 1024;
/// Every month, and each night until it works.
const EVERY_DAYS: i64 = 30;
/// Where the image has the socket for its own programs, and where it is for this one.
const INSIDE: &str = "/var/run/postgresql";

#[derive(Debug, Serialize)]
pub struct Rehearsed {
    pub backup: String,
    pub made_at: DateTime<Utc>,
    pub seconds: u64,
    pub profiles: i64,
    pub posts: i64,
    pub photos: i64,
}

/// Whether the next daily backup has to be rehearsed.
pub fn is_due(settings: &DeploymentSettings) -> bool {
    let known = settings.updates().map(|shelf| shelf.rehearsed());
    // Without a place for the answer it would come every night.
    known.is_some_and(|known| due(known.as_ref(), Utc::now()))
}
fn due(known: Option<&Rehearsal>, now: DateTime<Utc>) -> bool {
    let proven = known.and_then(|known| known.proven.as_ref());
    proven.is_none_or(|at| (now - at.utc()).num_days().abs() >= EVERY_DAYS)
}

/// This set, or the newest daily one, whose result the server is told.
pub async fn rehearse(settings: &DeploymentSettings, path: Option<&Path>) -> Result<Rehearsed> {
    let directory = Directory::open(&settings.backup_directory, false, true)?;
    // Beside a backup and a copy, but nothing is removed meanwhile.
    directory.lock_shared()?;
    let _only_one = directory.only_one(REHEARSING)?;
    if let Some(path) = path {
        return bounded(settings, path).await;
    }
    let result = match newest(&directory, &settings.postgres_policy.database) {
        Ok(path) => bounded(settings, &path).await,
        Err(error) => Err(error),
    };
    if let Some(shelf) = settings.updates() {
        // Whatever kept it from being tried says nothing about the backup.
        let failed = matches!(&result, Err(error) if error.kind != ErrorKind::Unavailable);
        let now = Utc::now().into();
        if let Err(error) = shelf.note_rehearsal(&now, result.is_ok(), failed) {
            tracing::warn!(event="rehearsal_not_noted",stage="backup",detail=%error,"The server does not know whether the backup could be restored");
        }
    }
    result
}

fn newest(directory: &Directory, database: &str) -> Result<PathBuf> {
    let there = bound::names(directory)?;
    there
        .iter()
        .filter(|name| Kind::of(name, database) == Some(Kind::Scheduled))
        .filter(|name| there.contains(&format!("{name}.manifest.json")))
        // The time is the first part in which their names differ.
        .max()
        .map(|name| directory.path().join(name))
        .ok_or_else(|| Error::unavailable("There is no daily backup yet."))
}

async fn bounded(settings: &DeploymentSettings, path: &Path) -> Result<Rehearsed> {
    let began = std::time::Instant::now();
    let set = whole_set(settings, path).await?;
    let place = Place::new(settings)?;
    place.clear().await?;
    place.has_room(path).await?;
    let done = tokio::time::timeout(LIMIT, place.restore(settings, &set)).await;
    // Whatever happened, also when it is still at work.
    let cleared = place.clear().await;
    let (profiles, posts, photos) =
        done.map_err(|_| Error::unavailable("Restoring the backup for a trial took too long."))??;
    cleared?;
    Ok(Rehearsed {
        backup: set.manifest.backup_file,
        made_at: set.manifest.created_at,
        seconds: began.elapsed().as_secs(),
        profiles,
        posts,
        photos,
    })
}

/// The container and the folder of its socket, which is all that leads to it.
struct Place {
    name: String,
    label: String,
    folder: PathBuf,
}
impl Place {
    fn new(settings: &DeploymentSettings) -> Result<Self> {
        let backups = settings.backup_directory.to_string_lossy().into_owned();
        let mark = hex::encode(&Sha256::digest(backups.as_bytes())[..6]);
        let name = format!("muselens-rehearsal-{mark}");
        // The path of a socket has room for a hundred letters, fewer than some folders need.
        let folder = std::env::temp_dir()
            .canonicalize()
            .map_err(|_| Error::unavailable("The folder for temporary files is not there."))?
            .join(&name);
        Ok(Self {
            name,
            label: format!("{LABEL}={backups}"),
            folder,
        })
    }

    /// Takes away what this run or one that was killed made, and nothing else.
    async fn clear(&self) -> Result<()> {
        let filter = format!("label={}", self.label);
        let found = said(&["ps", "--all", "--quiet", "--filter", &filter]).await?;
        for container in found.split_whitespace() {
            said(&["rm", "--force", "--volumes", container]).await?;
        }
        let stuck = || Error::unavailable("What an earlier trial left could not be removed.");
        match std::fs::symlink_metadata(&self.folder) {
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Ok(found) if found.is_dir() && found.uid() == rustix::process::geteuid().as_raw() => {
                std::fs::remove_dir_all(&self.folder).map_err(|_| stuck())
            }
            _ => Err(stuck()),
        }
    }

    async fn has_room(&self, dump: &Path) -> Result<()> {
        let size = std::fs::metadata(dump).map_or(0, |file| file.len());
        let root = said(&["info", "--format", "{{.DockerRootDir}}"]).await?;
        // A Docker elsewhere keeps its files where this program cannot look.
        let Ok(disk) = rustix::fs::statvfs(Path::new(&root)) else {
            return Ok(());
        };
        if enough(disk.f_bavail * disk.f_frsize, size) {
            return Ok(());
        }
        Err(Error::unavailable(
            "The disk of Docker has too little room to restore the backup for a trial.",
        ))
    }

    async fn start(&self, settings: &DeploymentSettings) -> Result<()> {
        let unmade = |_| Error::unavailable("The folder for the trial could not be made.");
        let socket = self.folder.join("socket");
        let mut private = std::fs::DirBuilder::new();
        private.mode(0o700).create(&self.folder).map_err(unmade)?;
        std::fs::create_dir(&socket).map_err(unmade)?;
        // The account of PostgreSQL makes the socket. Nobody else gets through the folder above.
        std::fs::set_permissions(&socket, std::fs::Permissions::from_mode(0o777))
            .map_err(unmade)?;
        said(&[
            "run",
            "--detach",
            "--name",
            &self.name,
            "--label",
            &self.label,
            "--network",
            "none",
            "--memory",
            "2g",
            "--cpus",
            "2",
            "--shm-size",
            "256m",
            "--pids-limit",
            "256",
            "--security-opt",
            "no-new-privileges",
            "--log-driver",
            "none",
            "--env",
            "POSTGRES_HOST_AUTH_METHOD=trust",
            "--volume",
            &format!("{}:/socket", socket.display()),
            &settings.postgres_client_image,
            "postgres",
            "-c",
            "listen_addresses=",
            "-c",
            &format!("unix_socket_directories={INSIDE},/socket"),
            // It is thrown away, so nothing has to survive a power cut.
            "-c",
            "fsync=off",
            "-c",
            "full_page_writes=off",
            "-c",
            "autovacuum=off",
        ])
        .await
        .map(drop)
    }

    async fn restore(
        &self,
        settings: &DeploymentSettings,
        set: &VerifiedBackup,
    ) -> Result<(i64, i64, i64)> {
        self.start(settings).await?;
        let socket = self.folder.join("socket");
        let database = &settings.postgres_policy.database;
        let administrator = Administrator::beside(&socket, database);
        for attempt in 0.. {
            // The image first starts another one, only to make the files.
            let begun = said(&["exec", &self.name, "cat", "/proc/1/comm"]).await;
            if begun.is_ok_and(|one| one == "postgres") && administrator.answers().await {
                break;
            }
            if attempt == 120 {
                return Err(Error::unavailable(
                    "PostgreSQL did not start for the trial.",
                ));
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
        administrator.prepare_trial().await?;
        let result = self.bring(settings, &administrator, set).await;
        // A PostgreSQL that went away says nothing about the backup.
        if result.is_err() && !administrator.answers().await {
            return Err(Error::unavailable("PostgreSQL stopped during the trial."));
        }
        result.map_err(|error| match error.kind {
            ErrorKind::Unavailable => Error::conflict("The backup could not be restored."),
            _ => error,
        })
    }

    async fn bring(
        &self,
        settings: &DeploymentSettings,
        administrator: &Administrator,
        set: &VerifiedBackup,
    ) -> Result<(i64, i64, i64)> {
        let connection = format!(
            "host={INSIDE} user={} dbname={}",
            DatabaseRole::Schema.name(),
            administrator.database()
        );
        let inside = process::arguments(&["exec", "--interactive", &self.name]);
        restoring::pg_restore(settings, inside, &connection, set, LIMIT).await?;
        let owner = administrator.as_account(DatabaseRole::Schema).await?;
        provisioning::open(&owner).await?;
        owner.close().await;
        for role in DatabaseRole::ALL {
            let pool = administrator.as_account(role).await?;
            probes::verify_compact_role_on(&pool, role).await?;
            pool.close().await;
        }
        let pool = administrator.as_account(DatabaseRole::Runtime).await?;
        let counts = restoring::counts(&pool).await;
        pool.close().await;
        counts
    }
}

fn enough(free: u64, dump: u64) -> bool {
    free >= dump.saturating_mul(TIMES).saturating_add(BESIDES)
}

async fn said(arguments: &[&str]) -> Result<String> {
    let said = process::docker(&process::arguments(arguments), SHORT).await?;
    Ok(String::from_utf8_lossy(&said).trim().to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backup_is_tried_each_month_and_each_night_until_it_worked() {
        let now = Utc::now();
        let ago = |days| Some((now - chrono::Duration::days(days)).into());
        let known = |proven, failed| Rehearsal {
            since: (now - chrono::Duration::days(90)).into(),
            proven,
            failed,
        };
        assert!(due(None, now) && due(Some(&known(None, ago(1))), now));
        assert!(!due(Some(&known(ago(29), None)), now));
        assert!(due(Some(&known(ago(30), None)), now));
        // The clock was wrong when it was noted.
        assert!(due(Some(&known(ago(-400), None)), now));
    }

    #[test]
    fn a_small_disk_is_left_alone() {
        assert!(enough(BESIDES + 12_000, 1_000) && !enough(BESIDES + 11_999, 1_000));
        assert!(!enough(u64::MAX - 1, u64::MAX));
    }
}
