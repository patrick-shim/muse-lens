//! The commands as they are written. What each does is beside it, in `main.rs`.
use super::*;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "muselens-ops",
    version = muselens_core::SERVER_LINE.as_str(),
    about = "The commands of the person who installs a server and looks after it. The rules are in COMMANDS.md"
)]
pub(super) struct Arguments {
    /// Answer with one JSON object per line
    #[arg(long, global = true)]
    pub(super) json: bool,
    #[command(flatten)]
    _speech: Speech,
    /// Folder with the release of the server. When left out, that of the server that this
    /// program was installed with, or the current folder
    #[arg(long, global = true)]
    pub(super) project_root: Option<PathBuf>,
    /// File with the settings of the operator. When left out, that of the server that this
    /// program was installed with, or .env in the folder above
    #[arg(long, global = true)]
    pub(super) environment_file: Option<PathBuf>,
    #[command(subcommand)]
    pub(super) command: Operation,
}

impl Arguments {
    pub(super) fn read(written: &[std::ffi::OsString]) -> std::result::Result<Self, clap::Error> {
        let matches = help::spoken(Self::command()).try_get_matches_from(written)?;
        Self::from_arg_matches(&matches)
    }

    pub(super) fn root(&self) -> PathBuf {
        self.project_root.clone().unwrap_or_else(|| ".".into())
    }
    /// The release and the settings it works with. The program of an installed server knows its
    /// own; whoever names one of the two means another place.
    pub(super) fn place(&self, own_home: Option<PathBuf>) -> (PathBuf, PathBuf) {
        match (&self.project_root, &self.environment_file, own_home) {
            (None, None, Some(home)) => (home.join("current"), home.join("settings/operator.env")),
            (_, Some(file), _) => (self.root(), file.clone()),
            (_, None, _) => (self.root(), self.root().join(".env")),
        }
    }
}

#[derive(Subcommand)]
pub(super) enum Operation {
    /// Make the files with new passwords. What is there is not overwritten
    InitSecrets {
        /// New folder for the password files
        #[arg(long)]
        directory: PathBuf,
        /// Address of the database server
        #[arg(long)]
        database_host: String,
        /// Port of the database server
        #[arg(long, default_value_t = 5432)]
        database_port: u16,
        /// Name of the database
        #[arg(long)]
        database_name: String,
        /// Path of the CA file to write into the connection. The file is not read. When
        /// left out, the path where compose.unified.yaml puts it for this server
        #[arg(long)]
        database_ca_path: Option<PathBuf>,
    },
    /// Check whether the files with the contract between app and server are those of this
    /// version
    VerifyContracts,
    /// Install a server on an empty computer from beginning to end: settings and database,
    /// the server, updates and backups that run by themselves, the recovery key of the
    /// backups. If it was cut off, run the same command again. It continues with the steps that
    /// are left
    Setup {
        #[command(flatten)]
        wishes: Box<beginning::command::Prepare>,
        /// The package of the server (server.tar) that this program came in
        #[arg(long)]
        package: PathBuf,
        #[command(flatten)]
        yes: Consent,
    },
    /// Only the first step of setup: make the settings, the passwords and the database of the
    /// server. After it comes install. If it was cut off, run the same command again. What
    /// was made stays as it is
    Prepare {
        #[command(flatten)]
        wishes: Box<beginning::command::Prepare>,
        #[command(flatten)]
        yes: Consent,
    },
    /// Install the server of this version for the first time and start it. A new server needs
    /// prepare first. To replace a lost computer, first put the settings and the password
    /// files in their places, and connect the NAS and the database
    Install {
        /// Folder for the server. It must have settings in it
        #[arg(long)]
        home: PathBuf,
        /// The package of the server (server.tar) that this program came in
        #[arg(long)]
        package: PathBuf,
        #[command(flatten)]
        yes: Consent,
    },
    /// Put the settings and the password files of a lost server back in their places from a
    /// locked backup. After it comes restore or install. Files that are there are not changed
    RestoreSettings {
        /// The .dump file of the backup. Only the .manifest.json beside it is read
        #[arg(long)]
        backup: PathBuf,
        /// File with the recovery key that you kept elsewhere. - reads one line from the
        /// standard input
        #[arg(long)]
        key_file: PathBuf,
        #[command(flatten)]
        yes: Consent,
    },
    /// Show the commands that register updates and backups with systemd, so that they run by
    /// themselves. Nothing is changed. To run them as they are, add `| sudo sh`
    Units {
        /// Folder where install put the server
        #[arg(long)]
        home: PathBuf,
    },
    #[command(flatten)]
    Configured(ConfiguredOperation),
}

#[derive(Subcommand)]
pub(super) enum ConfiguredOperation {
    /// Make a whole backup and check it. With --verify, check one that is there
    Backup {
        /// The .dump file to check. The list and the checksums beside it are read with it
        #[arg(long)]
        verify: Option<PathBuf>,
        /// The daily backup: once it is checked, only the newest daily backups are kept
        /// (MUSELENS_BACKUP_KEEP, seven when left out). If there is a second folder, it
        /// is copied there too
        #[arg(long, conflicts_with = "verify")]
        scheduled: bool,
        /// The backup just before a change of the database: it is never deleted, and goes
        /// to the second folder with the next copy
        #[arg(long, conflicts_with_all = ["verify", "scheduled"])]
        before_change: bool,
        /// The backup before a new version of the server: only the newest of these are kept
        /// (MUSELENS_BACKUP_KEEP), counted apart from the daily ones
        #[arg(long, conflicts_with_all = ["verify", "scheduled", "before_change"])]
        before_update: bool,
        /// Restore the newest daily backup into a temporary database to try it, then
        /// delete that. The database in use and the backup stay as they are. With a .dump
        /// file, it tries that one. The daily backup does this by itself once a month
        #[arg(long, value_name = "FILE", num_args = 0..=1, conflicts_with_all = ["verify", "scheduled", "before_change", "before_update"])]
        rehearse: Option<Option<PathBuf>>,
    },
    /// Make a lost database again from a backup. Only into an empty one; accounts and a
    /// database that are missing are made
    Restore {
        /// The .dump file in the backup folder. The list and the checksums beside it are
        /// read with it
        #[arg(long)]
        backup: PathBuf,
        /// Name of the account that manages PostgreSQL
        #[arg(long, default_value = "postgres")]
        administrator: String,
        /// File with the password of that account. - reads one line from the standard
        /// input. The PostgreSQL that prepare made does not need it, and if its container
        /// is gone, an empty one is made
        #[arg(long)]
        password_file: Option<PathBuf>,
        /// Trust all computers in the backup again. When left out, the connection of each
        /// computer is accepted once more. Leave it out if you disconnected a computer
        /// after the backup
        #[arg(long)]
        keep_computers: bool,
        #[command(flatten)]
        yes: Consent,
    },
    /// See whether this server is the one that saves photos to this NAS. Only one server
    /// saves at a time
    ArchiveOwner {
        /// From now on this server saves. The other one stops saving within a minute and
        /// waits
        #[arg(long)]
        take: bool,
    },
    /// See the copies of the daily backups and of those before a change of the database in
    /// the second folder (MUSELENS_BACKUP_COPY_DIR)
    BackupCopies {
        /// Mark the connected folder once as the right one. Nothing is written into a
        /// folder without the mark
        #[arg(long, group = "act")]
        mark: bool,
        /// Copy the backups now that are not copied yet
        #[arg(long, group = "act")]
        now: bool,
        /// Read all copies again and compare them with their checksums
        #[arg(long, group = "act")]
        verify: bool,
    },
    /// The recovery key that locks the backups. When nothing is added, it tells whether they
    /// are locked now. If the server and this key are both lost, nobody can open the locked
    /// backups, so locking begins only once the key is kept elsewhere
    RecoveryKey(backup::key_command::RecoveryKey),
    /// Count or delete the answers to requests that are older than 30 days. Photos and other
    /// records stay as they are. Make a backup first
    OldAnswers {
        /// The time that counting gave. When left out, it only counts
        #[arg(long, requires = "expected")]
        until: Option<chrono::DateTime<chrono::Utc>>,
        /// The number that counting gave. If it has changed meanwhile, nothing is deleted
        #[arg(long, requires = "until")]
        expected: Option<i64>,
    },
    /// Check whether the settings file and the password files are right
    ValidateConfig,
    /// Check whether all photos that a job saved are in their places
    VerifyJobLocations {
        /// Number of the job
        #[arg(long)]
        job_id: uuid::Uuid,
    },
    /// Look at a profile and its collection without changing anything
    ObserveProfile {
        /// Name of the profile
        #[arg(long)]
        profile: String,
        /// Number of the collection
        #[arg(long)]
        campaign_id: Option<uuid::Uuid>,
        /// Read the saved files again and compare them with the three hashes in the
        /// database
        #[arg(long)]
        verify_archive: bool,
    },
    /// Check that no work is going on. If there is some, it ends with 1
    CheckIdle,
    /// Update once: find a new release, download it, check it and install it
    Update {
        /// Folder with releases, settings, updates and current
        #[arg(long)]
        home: PathBuf,
        /// File with the key that can only read the repository
        #[arg(long)]
        token_file: PathBuf,
    },
}

impl ConfiguredOperation {
    /// The host starts these by its clock, and nobody sees what they answer.
    pub(super) fn runs_alone(&self) -> bool {
        matches!(
            self,
            Self::Backup { .. } | Self::BackupCopies { .. } | Self::Update { .. }
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_help_is_translated() {
        assert_eq!(help::untranslated(&Arguments::command()), [""; 0]);
    }
    #[test]
    fn the_commands_keep_the_rules_of_commands_md() {
        let commands = <Arguments as clap::CommandFactory>::command();
        assert_eq!(muselens_terminal::rules::broken(&commands), [""; 0]);
    }

    #[test]
    fn the_commands_are_those_of_the_list() {
        let list = std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/commands.txt"));
        assert_eq!(
            muselens_terminal::rules::changed(
                &<Arguments as clap::CommandFactory>::command(),
                list
            )
            .unwrap(),
            [""; 0]
        );
    }

    #[test]
    fn an_installed_program_works_with_its_own_server_unless_told_otherwise() {
        let place = |written: &[&str], home: Option<&str>| {
            let words = ["muselens-ops", "check-idle"].iter().chain(written);
            Arguments::try_parse_from(words)
                .unwrap()
                .place(home.map(Into::into))
        };
        let of = |root: &str, file: &str| (PathBuf::from(root), PathBuf::from(file));
        let home = Some("/home/sample/muselens");
        assert_eq!(
            place(&[], home),
            of(
                "/home/sample/muselens/current",
                "/home/sample/muselens/settings/operator.env"
            )
        );
        assert_eq!(place(&[], None), of(".", "./.env"));
        assert_eq!(
            place(&["--project-root", "/other"], home),
            of("/other", "/other/.env")
        );
        assert_eq!(
            place(&["--environment-file", "/other/a.env"], home),
            of(".", "/other/a.env")
        );
    }

    #[test]
    fn scheduled_backup_is_a_creation_and_never_a_verification() {
        let parse = |arguments: &[&str]| Arguments::try_parse_from(arguments);
        assert!(matches!(
            parse(&["muselens-ops", "backup", "--scheduled"])
                .unwrap()
                .command,
            Operation::Configured(ConfiguredOperation::Backup {
                verify: None,
                scheduled: true,
                before_change: false,
                before_update: false,
                rehearse: None
            })
        ));
        assert!(matches!(
            parse(&["muselens-ops", "backup"]).unwrap().command,
            Operation::Configured(ConfiguredOperation::Backup {
                scheduled: false,
                ..
            })
        ));
        assert!(
            parse(&[
                "muselens-ops",
                "backup",
                "--scheduled",
                "--verify",
                "/private/a.dump"
            ])
            .is_err()
        );
    }
}
