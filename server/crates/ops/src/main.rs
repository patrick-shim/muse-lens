//! Native operations entrypoint. Failures never echo parser or child diagnostics.

use std::path::{Path, PathBuf};

use muselens_core::{Error, ErrorKind, Result};
use muselens_language::{BEFORE, Language, VARIABLE};
use muselens_ops::{
    archive_owner, backup,
    base::config::DeploymentSettings,
    beginning, observation,
    readiness::{contracts, probes, secrets},
};
use muselens_terminal::{
    Consent, Speech, help,
    outcome::{Done, Exit, Failure, Out, agreed, wants_json},
};
use serde_json::json;

#[path = "main/answers.rs"]
mod answers;
#[path = "main/backups.rs"]
mod backups;
#[path = "main/restoring.rs"]
mod restoring;
#[path = "main/setting_up.rs"]
mod setting_up;
#[path = "main/setup.rs"]
mod setup;
#[path = "main/written.rs"]
mod written;
use answers::{encoded, failure, named, report};
use restoring::secret_from;
use written::{Arguments, ConfiguredOperation, Operation};

/// What it does goes to the journal of the host as the server's own lines do. The answer to a
/// person stays on standard output.
fn start_logs(settings: &DeploymentSettings) -> Result<()> {
    let environment = settings.values.get("MUSELENS_ENVIRONMENT");
    // The settings of a server that is in use say nothing else, as compose does.
    let environment = environment.map_or("production", String::as_str);
    let origin = muselens_logs::Origin::of("muselens-updater", Some(environment));
    muselens_logs::start_to(origin, "info", Box::new(std::io::stderr()), None, false)
        .map_err(|_| Error::internal("The log could not be opened."))
}
async fn configured(
    settings: DeploymentSettings,
    operation: ConfiguredOperation,
    out: &Out,
) -> Done {
    let ConfiguredOperation::Restore {
        backup,
        administrator,
        password_file,
        keep_computers,
        yes,
    } = operation
    else {
        return work(settings, operation, out).await.map_err(failure);
    };
    let from = restoring::Wanted {
        settings: &settings,
        backup: &backup,
        keep_computers,
    };
    match password_file {
        Some(password) => from.restore_as(&administrator, &password, yes, out).await,
        None => from.restore_own(yes, out).await,
    }
}
async fn work(
    settings: DeploymentSettings,
    operation: ConfiguredOperation,
    out: &Out,
) -> Result<()> {
    match operation {
        // `configured` asks for consent with what it found, and does it.
        ConfiguredOperation::Restore { .. } => {}
        ConfiguredOperation::Backup {
            verify,
            scheduled,
            before_change,
            before_update,
            rehearse,
        } => {
            let wish = backups::Wish {
                verify,
                scheduled,
                before_change,
                before_update,
                rehearse,
            };
            backups::make(&settings, wish, out).await?;
        }
        ConfiguredOperation::ArchiveOwner { take } => {
            let owner = archive_owner::owner(&settings, take).await?;
            let facts = json!({"result": "archive-owner", "owner": owner});
            out.tell(&facts, || format!("archive-owner {}", owner.as_str()));
        }
        ConfiguredOperation::BackupCopies { mark, now, verify } => {
            backups::copies(&settings, mark, now, verify, out).await?;
        }
        ConfiguredOperation::RecoveryKey(wish) => {
            let (facts, text) = wish.run(&settings, secret_from)?;
            out.tell(&facts, || text);
        }
        ConfiguredOperation::OldAnswers { until, expected } => {
            let role = muselens_postgres::base::connection::DatabaseRole::Schema;
            let pool = probes::pool(&settings, role).await?;
            probes::verify_compact_role_on(&pool, role).await?;
            let (word, found) = match (until, expected) {
                (Some(until), Some(expected)) => {
                    probes::ensure_idle(&settings).await?;
                    let found =
                        muselens_postgres::base::old_answers::delete(&pool, until, expected)
                            .await?;
                    ("old-answers-deleted", found)
                }
                _ => {
                    let found = muselens_postgres::base::old_answers::count(&pool, None).await?;
                    ("old-answers", found)
                }
            };
            pool.close().await;
            let (facts, line) = encoded(&found)?;
            out.tell(&json!({"result": word, "found": facts}), || {
                format!("{word} {line}")
            });
        }
        ConfiguredOperation::ValidateConfig => {
            probes::validate_secret_material(&settings)?;
            out.tell(&json!({"result": "configuration-ok"}), || {
                "configuration-ok".into()
            });
        }
        ConfiguredOperation::VerifyJobLocations { job_id } => {
            let found = observation::verify_job_locations(&settings, job_id).await?;
            report(out, &found)?;
            if found.retained != found.catalog_verified || found.changed_paths != 0 {
                return Err(Error::conflict("Some retained locations require review."));
            }
        }
        ConfiguredOperation::ObserveProfile {
            profile,
            campaign_id,
            verify_archive,
        } => {
            let found =
                observation::observe_profile(&settings, &profile, campaign_id, verify_archive)
                    .await?;
            report(out, &found)?;
        }
        ConfiguredOperation::CheckIdle => {
            probes::ensure_idle(&settings).await?;
            out.tell(&json!({"result": "idle"}), || "active-work|0|0|0|0".into());
        }
        ConfiguredOperation::Update { home, token_file } => {
            use muselens_ops::update;
            let releases =
                update::from_place(&settings.releases, token_file, home.join("updates/work"));
            let host = update::DockerHost {
                home: home.clone(),
                settings: &settings,
            };
            update::Updater {
                home,
                keys: muselens_release::TrustedKeys::built_in()
                    .map_err(|_| Error::internal("The built-in update keys are unusable."))?,
                releases: &*releases,
                host: &host,
                patience: update::Patience::default(),
            }
            .pass()
            .await?;
        }
    }
    Ok(())
}

async fn run(arguments: Arguments, out: &Out) -> Done {
    let (root, environment_file) = arguments.place(own_home());
    match arguments.command {
        Operation::InitSecrets {
            directory,
            database_host,
            database_port,
            database_name,
            database_ca_path,
        } => {
            let database_ca_path = database_ca_path.unwrap_or_else(|| {
                muselens_core::setup::settings::trusted_certificate(&database_host).into()
            });
            let policy = secrets::InitializationPolicy::new(
                database_host,
                database_port,
                database_name,
                database_ca_path,
            )
            .map_err(failure)?;
            secrets::initialize(&directory, &policy).map_err(failure)?;
            out.tell(&json!({"result": "secret-initialization-ok"}), || {
                "secret-initialization-ok".into()
            });
            Ok(())
        }
        Operation::VerifyContracts => {
            let count = contracts::verify(&arguments.root()).map_err(failure)?;
            out.tell(&json!({"result": "contracts-ok", "count": count}), || {
                format!("contracts-ok {count}")
            });
            Ok(())
        }
        Operation::Prepare { wishes, yes } => setting_up::prepare(*wishes, yes, out).await,
        Operation::Install { home, package, yes } => {
            setting_up::install(&home, &package, yes, out).await
        }
        Operation::RestoreSettings {
            backup,
            key_file,
            yes,
        } => restoring::settings(&backup, &key_file, yes, out),
        Operation::Setup {
            wishes,
            package,
            yes,
        } => setup::setup(*wishes, &package, yes, out).await,
        Operation::Units { home } => {
            let script = beginning::units::of(&home).await.map_err(failure)?.script();
            out.tell(&json!({"result": "units", "script": script}), || {
                script.trim_end().to_owned()
            });
            Ok(())
        }
        Operation::Configured(operation) => {
            let environment_file = if environment_file.is_absolute() {
                environment_file
            } else {
                std::env::current_dir()
                    .map_err(|_| failure(Error::invalid("The current directory is unavailable.")))?
                    .join(environment_file)
            };
            let settings = DeploymentSettings::load(&root, &environment_file).map_err(failure)?;
            if operation.runs_alone() {
                start_logs(&settings).map_err(failure)?;
            }
            configured(settings, operation, out).await
        }
    }
}

/// The folder of the server that this program was installed with: HOME/releases/BUILD/bin.
fn own_home() -> Option<PathBuf> {
    let program = std::env::current_exe().ok()?;
    let home = program.ancestors().nth(4)?;
    (home.join("releases") == program.ancestors().nth(3)?).then(|| home.to_owned())
}

/// What the settings of the server ask for. Those without a language were written before there
/// was a choice.
fn language_of(home: &Path) -> Language {
    std::fs::read_to_string(home.join("settings/operator.env"))
        .ok()
        .and_then(|text| {
            let line =
                |line: &str| Language::named(line.strip_prefix(VARIABLE)?.strip_prefix('=')?);
            text.lines().find_map(line)
        })
        .unwrap_or(BEFORE)
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let out = Out::to(Box::new(std::io::stdout()));
    let written: Vec<_> = std::env::args_os().collect();
    Speech::hear(&written, || own_home().map(|home| language_of(&home)));
    let arguments = match Arguments::read(&written) {
        Ok(arguments) => arguments,
        Err(error) if !error.use_stderr() => {
            let _ = error.print();
            return Exit::Ok.into();
        }
        // What was written may hold a secret, so it is never repeated.
        Err(_) => {
            out.as_json(wants_json(&written));
            out.fail(&Failure::usage(
                "The operator command arguments are invalid. Add --help to see them.",
            ));
            return Exit::Usage.into();
        }
    };
    out.as_json(arguments.json);
    let ended = run(arguments, &out).await;
    if let Err(failure) = &ended {
        tracing::error!(event="command_failed",error_type=%failure.code,"The command did not do what it should");
    }
    muselens_logs::finish();
    match ended {
        Ok(()) => Exit::Ok.into(),
        Err(failure) => {
            out.fail(&failure);
            failure.exit.into()
        }
    }
}
