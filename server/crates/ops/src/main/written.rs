//! The commands as they are written. What each does is beside it, in `main.rs`.
use super::*;
use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "muselens-ops",
    version = muselens_core::SERVER_LINE.as_str(),
    about = "서버를 설치하고 돌보는 사람의 명령. 규칙은 COMMANDS.md에 있습니다"
)]
pub(super) struct Arguments {
    /// 답을 한 줄에 JSON 하나로
    #[arg(long, global = true)]
    pub(super) json: bool,
    /// 서버 릴리스가 있는 폴더. 적지 않으면 이 프로그램이 설치된 서버의 것이나 지금 폴더
    #[arg(long, global = true)]
    pub(super) project_root: Option<PathBuf>,
    /// 운영자 설정 파일. 적지 않으면 이 프로그램이 설치된 서버의 것이나 위 폴더의 .env
    #[arg(long, global = true)]
    pub(super) environment_file: Option<PathBuf>,
    #[command(subcommand)]
    pub(super) command: Operation,
}

impl Arguments {
    pub(super) fn read(written: &[std::ffi::OsString]) -> std::result::Result<Self, clap::Error> {
        let matches = korean::spoken(Self::command()).try_get_matches_from(written)?;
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
    /// 빈 컴퓨터에 서버를 처음부터 끝까지 설치하기: 설정과 DB, 서버, 저절로 도는 업데이트와
    /// 백업, 백업의 복구 열쇠. 끊겼으면 같은 명령을 다시 하세요. 남은 단계부터 이어집니다
    Setup {
        #[command(flatten)]
        wishes: Box<beginning::command::Prepare>,
        /// 이 프로그램이 들어 있던 서버 묶음(server.tar)
        #[arg(long)]
        package: PathBuf,
        #[command(flatten)]
        yes: Consent,
    },
    /// setup의 첫 단계만: 서버의 설정, 비밀번호와 DB를 만들기. 그다음은 install. 끊겼으면 같은 명령을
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
    /// 잃어버린 서버의 설정과 비밀번호 파일을 잠긴 백업에서 제자리에 되돌리기. 그다음은 restore나
    /// install. 이미 있는 파일은 바꾸지 않습니다
    RestoreSettings {
        /// 백업의 .dump 파일. 곁에 있는 .manifest.json만 읽습니다
        #[arg(long)]
        backup: PathBuf,
        /// 따로 저장해 둔 복구 열쇠가 든 파일. -면 표준 입력에서 한 줄을 읽습니다
        #[arg(long)]
        key_file: PathBuf,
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
pub(super) enum ConfiguredOperation {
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
