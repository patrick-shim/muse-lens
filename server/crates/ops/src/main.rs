//! Native operations entrypoint. Failures never echo parser or child diagnostics.

use std::path::{Path, PathBuf};

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use muselens_core::{Error, ErrorKind, Result};
use muselens_ops::{
    archive_owner, backup,
    base::config::DeploymentSettings,
    beginning, observation,
    readiness::{contracts, probes, secrets},
};
use muselens_terminal::{
    Consent, korean,
    outcome::{Done, Exit, Failure, Out, agreed, wants_json},
};
use serde_json::json;

#[derive(Parser)]
#[command(
    name = "muselens-ops",
    version = muselens_core::SERVER_LINE.as_str(),
    about = "서버를 설치하고 돌보는 사람의 명령. 규칙은 COMMANDS.md에 있습니다"
)]
struct Arguments {
    /// 답을 한 줄에 JSON 하나로
    #[arg(long, global = true)]
    json: bool,
    /// 서버 릴리스가 있는 폴더
    #[arg(long, global = true, default_value = ".")]
    project_root: PathBuf,
    /// 운영자 설정 파일. 적지 않으면 그 폴더의 .env
    #[arg(long, global = true)]
    environment_file: Option<PathBuf>,
    #[command(subcommand)]
    command: Operation,
}

impl Arguments {
    fn read(written: &[std::ffi::OsString]) -> std::result::Result<Self, clap::Error> {
        let matches = korean::spoken(Self::command()).try_get_matches_from(written)?;
        Self::from_arg_matches(&matches)
    }
}

#[derive(Subcommand)]
enum Operation {
    /// 새 비밀번호 파일 만들기. 있는 것은 덮어쓰지 않습니다
    InitSecrets {
        /// 비밀번호 파일을 둘 새 폴더
        #[arg(long)]
        directory: PathBuf,
        /// DB 서버의 주소
        #[arg(long)]
        database_host: String,
        /// DB 서버의 포트
        #[arg(long, default_value_t = 5432)]
        database_port: u16,
        /// DB의 이름
        #[arg(long)]
        database_name: String,
        /// 연결에 적을 CA 파일의 경로. 파일을 읽지는 않습니다. 적지 않으면
        /// compose.unified.yaml이 이 서버에 붙이는 경로
        #[arg(long)]
        database_ca_path: Option<PathBuf>,
    },
    /// 앱과 서버의 약속(contract) 파일이 이 버전의 것인지 확인하기
    VerifyContracts,
    /// 빈 컴퓨터에 서버의 설정, 비밀번호와 DB를 만들기. 그다음은 install. 끊겼으면 같은 명령을
    /// 다시 하세요. 이미 만든 것은 그대로 둡니다
    Prepare {
        #[command(flatten)]
        wishes: Box<beginning::command::Prepare>,
        #[command(flatten)]
        yes: Consent,
    },
    /// 이 버전의 서버를 처음 설치하고 켜기. 새 서버는 prepare가 먼저입니다. 잃어버린 컴퓨터를
    /// 대신할 때는 설정과 비밀번호 파일을 먼저 제자리에 두고, NAS와 DB를 연결해 두세요
    Install {
        /// 서버를 둘 폴더. 그 안에 settings가 있어야 합니다
        #[arg(long)]
        home: PathBuf,
        /// 이 프로그램이 들어 있던 서버 묶음(server.tar)
        #[arg(long)]
        package: PathBuf,
        #[command(flatten)]
        yes: Consent,
    },
    /// 업데이트와 백업이 스스로 돌게 하는 systemd 등록 명령을 보여 주기. 아무것도 바꾸지 않습니다.
    /// 그대로 실행하려면 뒤에 `| sudo sh`를 붙이세요
    Units {
        /// install로 서버를 둔 폴더
        #[arg(long)]
        home: PathBuf,
    },
    #[command(flatten)]
    Configured(ConfiguredOperation),
}

#[derive(Subcommand)]
enum ConfiguredOperation {
    /// 전체 백업을 만들고 확인하기. --verify면 있는 백업 확인하기
    Backup {
        /// 확인할 .dump 파일. 곁에 있는 목록과 검사값을 함께 읽습니다
        #[arg(long)]
        verify: Option<PathBuf>,
        /// 매일의 백업: 확인한 뒤 매일의 백업 가운데 새것만 남깁니다(MUSELENS_BACKUP_KEEP,
        /// 적지 않으면 일곱 벌). 두 번째 폴더가 있으면 거기에도 복사합니다
        #[arg(long, conflicts_with = "verify")]
        scheduled: bool,
        /// DB를 바꾸기 직전의 백업: 지우지 않고, 다음 복사 때 두 번째 폴더에도 갑니다
        #[arg(long, conflicts_with_all = ["verify", "scheduled"])]
        before_change: bool,
        /// 가장 새 매일의 백업을 임시 DB에 되살려 보고 지우기. 쓰는 DB와 백업은 그대로입니다.
        /// .dump 파일을 적으면 그것을 해 봅니다. 매일의 백업이 한 달에 한 번 스스로 합니다
        #[arg(long, value_name = "FILE", num_args = 0..=1, conflicts_with_all = ["verify", "scheduled", "before_change"])]
        rehearse: Option<Option<PathBuf>>,
    },
    /// 백업에서 잃어버린 DB를 다시 만들기. 빈 DB에만 하고, 없는 계정과 DB는 만듭니다
    Restore {
        /// 백업 폴더에 있는 .dump 파일. 곁에 있는 목록과 검사값을 함께 읽습니다
        #[arg(long)]
        backup: PathBuf,
        /// PostgreSQL을 관리하는 계정의 이름
        #[arg(long, default_value = "postgres")]
        administrator: String,
        /// 그 계정의 비밀번호가 든 파일. -면 표준 입력에서 한 줄을 읽습니다. prepare가 만든
        /// PostgreSQL에는 필요 없고, 그 컨테이너가 없으면 빈 것으로 다시 만듭니다
        #[arg(long)]
        password_file: Option<PathBuf>,
        /// 백업에 있는 컴퓨터를 모두 다시 믿기. 적지 않으면 컴퓨터마다 연결을 한 번 다시 승인합니다.
        /// 백업한 뒤에 연결을 끊은 컴퓨터가 있으면 적지 마세요
        #[arg(long)]
        keep_computers: bool,
        #[command(flatten)]
        yes: Consent,
    },
    /// 이 NAS에 사진을 저장하는 서버가 이 서버인지 보기. 한 번에 한 서버만 저장합니다
    ArchiveOwner {
        /// 지금부터 이 서버가 저장하기. 다른 서버는 1분 안에 저장을 멈추고 기다립니다
        #[arg(long)]
        take: bool,
    },
    /// 두 번째 폴더(MUSELENS_BACKUP_COPY_DIR)에 있는, 매일의 백업과 DB를 바꾸기 직전 백업의 복사본 보기
    BackupCopies {
        /// 연결된 폴더가 맞다고 처음 한 번 표시하기. 표시가 없는 폴더에는 쓰지 않습니다
        #[arg(long, group = "act")]
        mark: bool,
        /// 아직 복사하지 않은 백업을 지금 복사하기
        #[arg(long, group = "act")]
        now: bool,
        /// 복사본을 모두 다시 읽어 검사값과 비교하기
        #[arg(long, group = "act")]
        verify: bool,
    },
    /// 백업을 잠그는 복구 열쇠. 적지 않으면 지금 잠그고 있는지 봅니다. 서버와 이 열쇠를 함께 잃으면
    /// 잠긴 백업은 아무도 열 수 없으니, 열쇠를 다른 곳에 저장한 뒤에만 잠그기 시작합니다
    RecoveryKey(backup::key_command::RecoveryKey),
    /// 30일이 지난 요청의 답을 세거나 지우기. 사진과 다른 기록은 그대로입니다. 먼저 백업하세요
    OldAnswers {
        /// 앞서 세었을 때 나온 시각. 적지 않으면 세기만 합니다
        #[arg(long, requires = "expected")]
        until: Option<chrono::DateTime<chrono::Utc>>,
        /// 앞서 세었을 때 나온 수. 그사이 달라졌으면 지우지 않습니다
        #[arg(long, requires = "until")]
        expected: Option<i64>,
    },
    /// 설정 파일과 비밀번호 파일이 바른지 확인하기
    ValidateConfig,
    /// 한 작업이 저장한 사진이 모두 제자리에 있는지 확인하기
    VerifyJobLocations {
        /// 작업의 번호
        #[arg(long)]
        job_id: uuid::Uuid,
    },
    /// 프로필 하나와 그 수집을 읽기만 해서 살펴보기
    ObserveProfile {
        /// 프로필 이름
        #[arg(long)]
        profile: String,
        /// 수집의 번호
        #[arg(long)]
        campaign_id: Option<uuid::Uuid>,
        /// 저장된 파일을 다시 읽어 DB의 해시 셋과 비교하기
        #[arg(long)]
        verify_archive: bool,
    },
    /// 하고 있는 일이 없는지 확인하기. 있으면 1로 끝납니다
    CheckIdle,
    /// 자동 업데이트를 한 번: 새 릴리스를 찾아 받고, 확인하고, 설치하기
    Update {
        /// releases, settings, updates와 current가 있는 폴더
        #[arg(long)]
        home: PathBuf,
        /// 저장소를 읽기만 하는 열쇠가 든 파일
        #[arg(long)]
        token_file: PathBuf,
    },
}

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
/// What a library found, as facts and as the line that a person sees.
fn encoded(found: &impl serde::Serialize) -> Result<(serde_json::Value, String)> {
    let failed = |_| Error::internal("Encoding failed.");
    let facts = serde_json::to_value(found).map_err(failed)?;
    Ok((facts, serde_json::to_string(found).map_err(failed)?))
}
/// The same with the name of the result, as COMMANDS.md asks for.
fn named(out: &Out, result: &str, found: &impl serde::Serialize) -> Result<()> {
    let (mut facts, line) = encoded(found)?;
    facts["result"] = result.into();
    out.tell(&facts, || format!("{result} {line}"));
    Ok(())
}
fn tell_damaged(sets: &[String]) {
    if !sets.is_empty() {
        tracing::warn!(
            event = "backup_sets_damaged",
            damaged = sets.len(),
            "Scheduled sets are damaged here and were not copied"
        );
    }
}
/// The last step of a daily backup, once a month. The backup is there whatever comes of it, and
/// the server tells the owner when this does not work.
async fn rehearse_when_due(settings: &DeploymentSettings) {
    if !backup::rehearsal::is_due(settings) {
        return;
    }
    match backup::rehearsal::rehearse(settings, None).await {
        Ok(done) => tracing::info!(
            event = "backup_rehearsed",
            count = done.photos,
            duration_ms = done.seconds * 1000,
            "The backup was restored for a trial"
        ),
        Err(error) => {
            tracing::warn!(event="backup_not_rehearsed",error_type=%error.code,detail=%error.message,"The backup could not be restored for a trial")
        }
    }
}
fn report(out: &Out, found: &impl serde::Serialize) -> Result<()> {
    let (facts, line) = encoded(found)?;
    out.tell(&facts, || line);
    Ok(())
}
impl ConfiguredOperation {
    /// The host starts these by its clock, and nobody sees what they answer.
    fn runs_alone(&self) -> bool {
        matches!(
            self,
            Self::Backup { .. } | Self::BackupCopies { .. } | Self::Update { .. }
        )
    }
}
/// The exit of a command tells the kind of its failure. COMMANDS.md has the list.
fn failure(error: Error) -> Failure {
    let exit = match error.kind {
        ErrorKind::Invalid => Exit::Usage,
        ErrorKind::Unavailable => Exit::Away,
        _ => Exit::Refused,
    };
    Failure::new(exit, error.code, error.message)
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
    let Some(password_file) = password_file else {
        return restore_own(&settings, &backup, keep_computers, yes, out).await;
    };
    let password = administrator_password(&password_file).map_err(failure)?;
    let administrator = muselens_postgres::base::provisioning::Administrator::new(
        &settings.postgres_policy,
        &administrator,
        &password,
    );
    restore(&settings, &backup, &administrator, keep_computers, yes, out).await
}
/// Into the PostgreSQL that `prepare` made, whose superuser has a password only meanwhile.
async fn restore_own(
    settings: &DeploymentSettings,
    backup: &Path,
    keep_computers: bool,
    yes: Consent,
    out: &Out,
) -> Done {
    use beginning::postgres;
    let home = settings
        .postgres_container
        .as_ref()
        .and(settings.environment_file.parent())
        .and_then(Path::parent)
        .ok_or_else(|| failure(Error::invalid("This PostgreSQL needs --password-file.")))?;
    postgres::start(home, settings).await.map_err(failure)?;
    let done = match postgres::administrator(home, settings).await {
        Ok(administrator) => {
            restore(settings, backup, &administrator, keep_computers, yes, out).await
        }
        Err(error) => Err(failure(error)),
    };
    let sealed = postgres::seal(home).await.map_err(failure);
    done.and(sealed)
}
/// From a protected file, or as one line that is typed or piped in.
fn administrator_password(file: &Path) -> Result<String> {
    if file != Path::new("-") {
        return muselens_postgres::base::connection::read_protected_text(file, 1, 4096);
    }
    let mut line = String::new();
    std::io::stdin()
        .read_line(&mut line)
        .map_err(|_| Error::invalid("The password could not be read."))?;
    let password = line.trim_end_matches(['\r', '\n']);
    if password.is_empty() {
        return Err(Error::invalid("The password is empty."));
    }
    Ok(password.to_owned())
}
async fn restore(
    settings: &DeploymentSettings,
    set: &Path,
    administrator: &muselens_postgres::base::provisioning::Administrator,
    keep_computers: bool,
    yes: Consent,
    out: &Out,
) -> Done {
    use backup::restoring;
    let plan = restoring::plan(settings, set, administrator)
        .await
        .map_err(failure)?;
    let (facts, _) = encoded(&plan).map_err(failure)?;
    agreed(
        yes,
        format!(
            "{}의 빈 DB {}에 {}의 백업을 되돌립니다. 만들 계정은 {}개입니다. {} 그 뒤에 저장한 기록은 백업에 없으므로 NAS와 다시 맞추어야 합니다.",
            plan.server,
            plan.database,
            plan.made_at.format("%Y-%m-%d %H:%M UTC"),
            plan.accounts_to_make.len(),
            if keep_computers {
                "백업에 있는 컴퓨터는 모두 연결된 채로 둡니다."
            } else {
                "컴퓨터는 모두 연결을 다시 승인해야 합니다(--keep-computers로 그대로 둘 수 있습니다)."
            },
        ),
        facts,
    )?;
    let restored = restoring::restore(settings, set, administrator, keep_computers)
        .await
        .map_err(failure)?;
    named(out, "database-restored", &restored).map_err(failure)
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
            rehearse,
        } => {
            if let Some(path) = rehearse {
                let done = backup::rehearsal::rehearse(&settings, path.as_deref()).await?;
                return named(out, "backup-rehearsed", &done);
            }
            let mut copied = None;
            let mut locked = None;
            let path = if let Some(path) = verify {
                backup::verify(&settings, &path).await?
            } else if scheduled {
                if probes::stands_still(&settings).await? {
                    out.tell(&json!({"result": "backup-later"}), || {
                        "backup-later The owner stopped all work.".into()
                    });
                    return Ok(());
                }
                let made = backup::create_scheduled(&settings).await?;
                if made.unverified_sets > 0 {
                    tracing::warn!(
                        event = "backup_sets_unverified",
                        count = made.unverified_sets,
                        "Older scheduled sets could not be verified and were kept"
                    );
                }
                if made.uncleared_leftovers > 0 {
                    tracing::warn!(
                        event = "backup_leftovers_kept",
                        count = made.uncleared_leftovers,
                        "Remains of interrupted runs could not be removed"
                    );
                }
                if !made.noted {
                    tracing::warn!(
                        event = "backup_not_noted",
                        "The server cannot see when this backup was made"
                    );
                }
                // Its own step after the backup is whole and noted: it may take long or fail.
                if settings.backup_copy_directory.is_some() {
                    let copy = backup::copies::carry(&settings).await;
                    copied = Some(copy.is_ok());
                    match copy {
                        Ok(done) => tell_damaged(&done.damaged),
                        Err(error) => {
                            tracing::warn!(event="backup_not_copied",error_type=%error.code,detail=%error.message,"The backup is only in the first folder")
                        }
                    }
                } else {
                    backup::copies::none_expected(&settings);
                }
                rehearse_when_due(&settings).await;
                locked = Some(made.locked);
                made.path
            } else if before_change {
                let made = backup::create_before_change(&settings).await?;
                locked = Some(made.locked);
                made.path
            } else {
                let made = backup::create(&settings).await?;
                locked = Some(made.locked);
                made.path
            };
            tracing::info!(
                event = "backup_made",
                copied,
                locked,
                "The backup is whole and checked"
            );
            let mut facts = json!({"result": "backup-ok", "path": path});
            if let Some(locked) = locked {
                facts["locked"] = locked.into();
            }
            if let Some(copied) = copied {
                facts["copied"] = copied.into();
            }
            out.tell(&facts, || format!("backup-ok {}", path.display()));
        }
        ConfiguredOperation::ArchiveOwner { take } => {
            let owner = archive_owner::owner(&settings, take).await?;
            let facts = json!({"result": "archive-owner", "owner": owner});
            out.tell(&facts, || format!("archive-owner {}", owner.as_str()));
        }
        ConfiguredOperation::BackupCopies { mark, now, verify } => {
            let copies = backup::copies::Copies::of(&settings)?;
            if mark {
                let kind = copies.mark().await?;
                out.tell(
                    &json!({"result": "backup-copies-marked", "kind": kind}),
                    || format!("backup-copies-marked {kind}"),
                );
            } else if now {
                let done = backup::copies::carry(&settings).await?;
                tell_damaged(&done.damaged);
                named(out, "backup-copies-ok", &done)?;
            } else if verify {
                let read = copies.read().await?;
                named(out, "backup-copies-read", &read)?;
                if !read.damaged.is_empty() {
                    return Err(Error::conflict("Some copies are damaged."));
                }
            } else {
                named(out, "backup-copies", &copies.state().await?)?;
            }
        }
        ConfiguredOperation::RecoveryKey(wish) => {
            let (facts, text) = wish.run(&settings, administrator_password)?;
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
            let releases = update::GitHub {
                address: settings.releases_address.clone(),
                token_file,
                work: home.join("updates/work"),
            };
            let host = update::DockerHost {
                home: home.clone(),
                settings: &settings,
            };
            update::Updater {
                home,
                keys: muselens_release::TrustedKeys::built_in()
                    .map_err(|_| Error::internal("The built-in update keys are unusable."))?,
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

async fn prepare(wishes: beginning::command::Prepare, yes: Consent, out: &Out) -> Done {
    let beginning = wishes.read(administrator_password).map_err(failure)?;
    let plan = beginning.look().await.map_err(failure)?;
    let (facts, _) = encoded(&plan).map_err(failure)?;
    let what = if plan.goes_on {
        format!(
            "{}에 이미 있는 설정으로 준비를 이어서 합니다. 지금 적은 다른 값은 쓰지 않습니다.",
            plan.home.display()
        )
    } else {
        let database = if plan.own_database {
            "이 컴퓨터에 새 PostgreSQL을 만들고"
        } else {
            "적은 PostgreSQL에 새 DB를 만들고"
        };
        format!(
            "{}에 새 서버의 설정과 비밀번호를 만들고, {database}, {}에 이 서버의 사진 폴더라는 표시를 합니다. 주소는 {}, 관리자는 {}, 시간대는 {}입니다.",
            plan.home.display(),
            plan.photos.display(),
            plan.address,
            plan.owner,
            plan.time_zone,
        )
    };
    let what = if plan.photos_known && !plan.goes_on {
        format!(
            "{what} 이 사진 폴더는 다른 서버가 쓰던 것입니다. 그 서버가 아직 돌고 있으면 하지 마세요. 두 서버가 같은 사진을 함께 바꾸게 됩니다."
        )
    } else {
        what
    };
    agreed(yes, what, facts)?;
    let prepared = beginning.run().await.map_err(failure)?;
    let (mut facts, _) = encoded(&prepared).map_err(failure)?;
    facts["result"] = "server-prepared".into();
    out.tell(&facts, || {
        format!(
            "server-prepared\naddress: {}\nadministrator: {}\npassword: in {}\nnext: muselens-ops install --home {} --package server.tar --yes",
            prepared.address,
            prepared.owner,
            prepared.password_file.display(),
            prepared.home.display(),
        )
    });
    Ok(())
}

async fn install(home: &Path, package: &Path, yes: Consent, out: &Out) -> Done {
    use muselens_ops::update;
    let absent = |_| failure(Error::invalid("The folder or the package is not there."));
    let home = home.canonicalize().map_err(absent)?;
    let package = package.canonicalize().map_err(absent)?;
    let settings = update::settings_of(&home).map_err(failure)?;
    probes::validate_secret_material(&settings).map_err(failure)?;
    let host = update::DockerHost {
        home: home.clone(),
        settings: &settings,
    };
    let build = muselens_core::SERVER_BUILD;
    let installation = update::Installation {
        home: &home,
        package: &package,
        installed: update::Installed {
            version: muselens_core::SERVER_VERSION.into(),
            build,
        },
        database: probes::compact_digest(),
        host: &host,
    };
    let missing = installation.look().await.map_err(failure)?;
    agreed(
        yes,
        format!(
            "{}에 서버 {}(빌드 {build})을 설치하고 켭니다. 새로 만들 폴더는 {}개입니다. 같은 DB와 NAS를 쓰는 다른 서버가 켜져 있으면 안 됩니다. 옛 컴퓨터가 정말 꺼져 있는지 먼저 확인하세요.",
            home.display(),
            muselens_core::SERVER_VERSION,
            missing.len(),
        ),
        json!({"home": home, "build": build, "folders_to_make": missing}),
    )?;
    installation.run().await.map_err(failure)?;
    out.tell(
        &json!({"result": "server-installed", "build": build}),
        || format!("server-installed build {build}"),
    );
    Ok(())
}

async fn run(arguments: Arguments, out: &Out) -> Done {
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
            let count = contracts::verify(&arguments.project_root).map_err(failure)?;
            out.tell(&json!({"result": "contracts-ok", "count": count}), || {
                format!("contracts-ok {count}")
            });
            Ok(())
        }
        Operation::Prepare { wishes, yes } => prepare(*wishes, yes, out).await,
        Operation::Install { home, package, yes } => install(&home, &package, yes, out).await,
        Operation::Units { home } => {
            let script = beginning::units::commands(&home).await.map_err(failure)?;
            out.tell(&json!({"result": "units", "script": script}), || {
                script.trim_end().to_owned()
            });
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
                    .map_err(|_| failure(Error::invalid("The current directory is unavailable.")))?
                    .join(environment_file)
            };
            let settings = DeploymentSettings::load(&arguments.project_root, &environment_file)
                .map_err(failure)?;
            if operation.runs_alone() {
                start_logs(&settings).map_err(failure)?;
            }
            configured(settings, operation, out).await
        }
    }
}

#[tokio::main]
async fn main() -> std::process::ExitCode {
    let out = Out::to(Box::new(std::io::stdout()));
    let written: Vec<_> = std::env::args_os().collect();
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_commands_keep_the_rules_of_commands_md() {
        let commands = <Arguments as clap::CommandFactory>::command();
        assert_eq!(muselens_terminal::rules::broken(&commands), [""; 0]);
    }

    /// Others have these in their own programs. Before 1.00.00 a changed line is a decision;
    /// after it a line may only be added. `MUSELENS_WRITE=1` writes the list anew.
    #[test]
    fn the_commands_are_those_of_the_list() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/commands.txt");
        let now =
            muselens_terminal::rules::written(&<Arguments as clap::CommandFactory>::command());
        if std::env::var_os("MUSELENS_WRITE").is_some() {
            std::fs::write(path, &now).unwrap();
        }
        let kept = std::fs::read_to_string(path).unwrap();
        let only = |here: &str, there: &str| -> Vec<String> {
            let there: Vec<&str> = there.lines().collect();
            here.lines()
                .filter(|line| !there.contains(line))
                .map(ToOwned::to_owned)
                .collect()
        };
        assert_eq!(only(&kept, &now), [""; 0], "gone or changed");
        assert_eq!(only(&now, &kept), [""; 0], "not in commands.txt yet");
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
