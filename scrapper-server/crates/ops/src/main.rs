//! Native operations entrypoint. Failures never echo parser or child diagnostics.

use std::path::PathBuf;

use clap::{Parser, Subcommand};
use scrapper_core::Result;
use scrapper_ops::{backup, config::DeploymentSettings, contracts, observation, probes, secrets};

#[derive(Parser)]
#[command(
    name = "scrapper-ops",
    version = scrapper_core::PRODUCT_LINE.as_str(),
    about = "Verified operations for Scrapper Server Core"
)]
struct Arguments {
    #[arg(long, global = true, default_value = ".")]
    project_root: PathBuf,
    #[arg(long, global = true)]
    environment_file: Option<PathBuf>,
    #[command(subcommand)]
    command: Operation,
}

#[derive(Subcommand)]
enum Operation {
    /// Privately create new credentials; existing credentials are never overwritten.
    InitSecrets {
        #[arg(long)]
        directory: PathBuf,
        #[arg(long)]
        database_host: String,
        #[arg(long, default_value_t = 5432)]
        database_port: u16,
        #[arg(long, default_value = "media")]
        database_name: String,
        /// Logical CA path declared inside each DSN; no physical CA file is read.
        /// The path that compose.unified.yaml mounts for this host when omitted.
        #[arg(long)]
        database_ca_path: Option<PathBuf>,
    },
    /// Verify the exact language-neutral contract source snapshot.
    VerifyContracts,
    /// Set up automatic updates for a server that was installed by hand. It copies the
    /// present release and its settings into the update folder and touches nothing else.
    UpdateAdopt {
        #[arg(long)]
        home: PathBuf,
        /// Folder of the release that runs now.
        #[arg(long)]
        present: PathBuf,
        #[arg(long)]
        version: String,
        #[arg(long)]
        build: i64,
    },
    #[command(flatten)]
    Configured(ConfiguredOperation),
}

#[derive(Subcommand)]
enum ConfiguredOperation {
    /// Review or activate the audited current configuration without rewriting old jobs.
    UpgradeProcessingConfiguration {
        #[arg(long)]
        expected_revision_id: i64,
        #[arg(long)]
        apply: bool,
    },
    /// Review or start saving uncertain photos too; the values are the ones the owner chose.
    SaveUncertainPhotos {
        #[arg(long)]
        expected_revision_id: i64,
        /// Photos from this value on are saved as uncertain.
        #[arg(long, default_value_t = scrapper_core::configuration::OWNER_UNCERTAIN_THRESHOLD)]
        lower_value: f64,
        #[arg(long)]
        apply: bool,
    },
    /// Create a verified full snapshot backup or verify a dump and its sibling evidence.
    Backup {
        /// Existing .dump path; the matching native manifest and checksum are read automatically.
        #[arg(long)]
        verify: Option<PathBuf>,
        /// The daily run: after verifying, keep the newest seven sets this run type made.
        #[arg(long, conflicts_with = "verify")]
        scheduled: bool,
    },
    /// Validate literal operator configuration and protected credential separation.
    ValidateConfig,
    /// Check retained receipts in one job. Report counts and fail on any exception.
    VerifyJobLocations {
        #[arg(long)]
        job_id: uuid::Uuid,
    },
    /// Observe a production profile and optional campaign without changing data or storage.
    ObserveProfile {
        #[arg(long)]
        profile: String,
        #[arg(long)]
        campaign_id: Option<uuid::Uuid>,
        /// Independently verify retained archive bytes against all three database hashes.
        #[arg(long)]
        verify_archive: bool,
    },
    /// Refuse deployment while client leases or accepted worker tasks remain.
    CheckIdle,
    /// One pass of the automatic update: look for a release, fetch, check and install it.
    Update {
        /// The folder with `releases`, `settings`, `updates` and the link `current`.
        #[arg(long)]
        home: PathBuf,
        /// Private file with the read-only access key of the repository.
        #[arg(long)]
        token_file: PathBuf,
    },
}

async fn idle_configurations(
    settings: &DeploymentSettings,
) -> Result<(
    sqlx::PgPool,
    scrapper_postgres::configurations::ConfigurationRepository,
)> {
    probes::ensure_idle(settings).await?;
    let pool = probes::pool(
        settings,
        scrapper_postgres::connection::DatabaseRole::Runtime,
    )
    .await?;
    scrapper_postgres::schema::verify(&pool).await?;
    let configurations =
        scrapper_postgres::configurations::ConfigurationRepository::new(pool.clone());
    Ok((pool, configurations))
}
fn print_change(
    result: &scrapper_postgres::configurations::ProcessingConfigurationUpgrade,
) -> Result<()> {
    println!(
        "{}",
        serde_json::to_string(result).map_err(|_| scrapper_core::Error::internal(
            "Processing upgrade result cannot be encoded."
        ))?
    );
    Ok(())
}
async fn configured(settings: DeploymentSettings, operation: ConfiguredOperation) -> Result<()> {
    match operation {
        ConfiguredOperation::UpgradeProcessingConfiguration {
            expected_revision_id,
            apply,
        } => {
            if !apply {
                println!(
                    "Processing configuration upgrade plan: require idle work and the exact active revision; create person-only configuration 4 and audited current profile overrides; preserve all historical jobs and reports. No change applied."
                );
            } else {
                let (pool, configurations) = idle_configurations(&settings).await?;
                let result = configurations
                    .upgrade_person_configuration(expected_revision_id, "native-operator")
                    .await?;
                pool.close().await;
                print_change(&result)?;
            }
        }
        ConfiguredOperation::SaveUncertainPhotos {
            expected_revision_id,
            lower_value,
            apply,
        } => {
            if !apply {
                println!(
                    "Plan: require idle work and the exact active revision {expected_revision_id}; create and activate the same configuration with version 5, which also saves photos with a value of at least {lower_value} as uncertain. Existing jobs keep their settings. To go back, activate revision {expected_revision_id} again. No change applied."
                );
            } else {
                let (pool, configurations) = idle_configurations(&settings).await?;
                let result = configurations
                    .save_uncertain_photos(expected_revision_id, "native-operator", lower_value)
                    .await?;
                pool.close().await;
                print_change(&result)?;
            }
        }
        ConfiguredOperation::Backup { verify, scheduled } => {
            let path = if let Some(path) = verify {
                backup::verify(&settings, &path).await?
            } else if scheduled {
                let made = backup::create_scheduled(&settings).await?;
                if made.unverified_sets > 0 {
                    eprintln!(
                        "backup-retention-review: {} older scheduled sets could not be verified and were kept.",
                        made.unverified_sets
                    );
                }
                if made.uncleared_leftovers > 0 {
                    eprintln!(
                        "backup-leftover-review: {} remains of interrupted runs could not be removed.",
                        made.uncleared_leftovers
                    );
                }
                made.path
            } else {
                backup::create(&settings).await?
            };
            println!("backup-ok {}", path.display());
        }
        ConfiguredOperation::ValidateConfig => {
            probes::validate_secret_material(&settings)?;
            println!("configuration-ok");
        }
        ConfiguredOperation::VerifyJobLocations { job_id } => {
            let report = observation::verify_job_locations(&settings, job_id).await?;
            println!(
                "{}",
                serde_json::to_string(&report)
                    .map_err(|_| scrapper_core::Error::internal("Encoding failed."))?
            );
            if report.retained != report.catalog_verified || report.changed_paths != 0 {
                return Err(scrapper_core::Error::conflict(
                    "Some retained locations require review.",
                ));
            }
        }
        ConfiguredOperation::ObserveProfile {
            profile,
            campaign_id,
            verify_archive,
        } => {
            let report =
                observation::observe_profile(&settings, &profile, campaign_id, verify_archive)
                    .await?;
            let encoded = serde_json::to_string(&report).map_err(|_| {
                scrapper_core::Error::internal("The profile observation could not be encoded.")
            })?;
            println!("{encoded}");
        }
        ConfiguredOperation::CheckIdle => {
            probes::ensure_idle(&settings).await?;
            println!("active-work|0|0|0|0");
        }
        ConfiguredOperation::Update { home, token_file } => {
            use scrapper_ops::update;
            let releases = update::GitHub {
                address: update::GITHUB_ADDRESS.to_owned(),
                token_file,
                work: home.join("updates/work"),
            };
            let host = update::DockerHost {
                home: home.clone(),
                settings: &settings,
            };
            update::Updater {
                home,
                keys: scrapper_release::TrustedKeys::built_in().map_err(|_| {
                    scrapper_core::Error::internal("The built-in update keys are unusable.")
                })?,
                releases: &releases,
                host: &host,
                patience: update::Patience::default(),
            }
            .pass()
            .await?;
        }
    }
    Ok(())
}

async fn run(arguments: Arguments) -> Result<()> {
    match arguments.command {
        Operation::InitSecrets {
            directory,
            database_host,
            database_port,
            database_name,
            database_ca_path,
        } => {
            let database_ca_path = database_ca_path.unwrap_or_else(|| {
                scrapper_core::settings::trusted_certificate(&database_host).into()
            });
            let policy = secrets::InitializationPolicy::new(
                database_host,
                database_port,
                database_name,
                database_ca_path,
            )?;
            secrets::initialize(&directory, &policy)?;
            println!("secret-initialization-ok");
            Ok(())
        }
        Operation::VerifyContracts => {
            let count = contracts::verify(&arguments.project_root)?;
            println!("contracts-ok {count}");
            Ok(())
        }
        Operation::UpdateAdopt {
            home,
            present,
            version,
            build,
        } => {
            let updater = std::env::current_exe().map_err(|_| {
                scrapper_core::Error::unavailable("This program cannot be found on the disk.")
            })?;
            scrapper_ops::update::adopt(
                &home,
                &present,
                &updater,
                scrapper_ops::update::Installed { version, build },
            )?;
            println!("update-adopted build {build}");
            Ok(())
        }
        Operation::Configured(operation) => {
            let environment_file = arguments
                .environment_file
                .unwrap_or_else(|| arguments.project_root.join(".env"));
            let environment_file = if environment_file.is_absolute() {
                environment_file
            } else {
                std::env::current_dir()
                    .map_err(|_| {
                        scrapper_core::Error::invalid("The current directory is unavailable.")
                    })?
                    .join(environment_file)
            };
            configured(
                DeploymentSettings::load(&arguments.project_root, &environment_file)?,
                operation,
            )
            .await
        }
    }
}

#[tokio::main]
async fn main() {
    let arguments = match Arguments::try_parse() {
        Ok(arguments) => arguments,
        Err(error)
            if matches!(
                error.kind(),
                clap::error::ErrorKind::DisplayHelp | clap::error::ErrorKind::DisplayVersion
            ) =>
        {
            let _ = error.print();
            return;
        }
        Err(_) => {
            eprintln!("invalid_request: The operator command arguments are invalid.");
            std::process::exit(2);
        }
    };
    if let Err(error) = run(arguments).await {
        eprintln!("{}: {}", error.code, error.message);
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scheduled_backup_is_a_creation_and_never_a_verification() {
        let parse = |arguments: &[&str]| Arguments::try_parse_from(arguments);
        assert!(matches!(
            parse(&["scrapper-ops", "backup", "--scheduled"])
                .unwrap()
                .command,
            Operation::Configured(ConfiguredOperation::Backup {
                verify: None,
                scheduled: true
            })
        ));
        assert!(matches!(
            parse(&["scrapper-ops", "backup"]).unwrap().command,
            Operation::Configured(ConfiguredOperation::Backup {
                scheduled: false,
                ..
            })
        ));
        assert!(
            parse(&[
                "scrapper-ops",
                "backup",
                "--scheduled",
                "--verify",
                "/private/a.dump"
            ])
            .is_err()
        );
    }
}
