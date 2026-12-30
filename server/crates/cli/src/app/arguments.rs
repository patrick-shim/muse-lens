//! What can be asked of the app on the command line.
use super::*;
use crate::shared::{computer_name, hours::HoursChange};
use muselens_terminal::{Consent, Wait};

#[derive(clap::Args)]
pub struct AppArguments {
    /// 앱의 데이터 폴더. 적지 않으면 설치한 앱의 폴더
    #[arg(long, env = "MUSELENS_APP_DATA", hide_env_values = true, global = true)]
    pub(super) data: Option<PathBuf>,
    #[command(subcommand)]
    pub(super) command: Command,
}
#[derive(clap::Args)]
#[group(required = true, multiple = false)]
pub(super) struct Choice {
    /// 프로필 이름
    #[arg(value_parser = crate::shared::profiles::account)]
    pub(super) profile: Option<String>,
    /// 켜 둔 프로필 모두
    #[arg(long)]
    pub(super) all: bool,
}
#[derive(clap::Subcommand)]
pub(super) enum Command {
    /// 앱을 창 없이 켜기
    Start(launch::Start),
    /// 하던 일을 안전하게 멈추고 앱 끝내기
    Quit,
    /// 앱 창 열기
    Open {
        /// 먼저 보일 화면
        #[arg(value_parser = SCREENS)]
        screen: Option<String>,
    },
    /// 앱 창이 열려 있는지 보고, 올리거나 최소화하기. 최소화해도 수집은 계속합니다
    Window {
        /// 무엇을 할지
        #[arg(value_enum, default_value = "show")]
        what: Window,
    },
    /// 지금 무엇을 하는지
    Status {
        /// 바뀔 때마다 계속 보여 줍니다
        #[arg(long)]
        watch: bool,
    },
    /// 수집이 끝나거나 멈출 때까지 기다리기
    Wait {
        /// 가장 긴 시간(초)
        #[arg(long, value_name = "초", default_value_t = 3600)]
        timeout: u64,
    },
    /// 받을 프로필 고르기
    Choose(Choice),
    /// 받기 시작하기. 멈춘 일이 있으면 이어서 합니다
    Collect {
        /// 이 프로필만. 여럿을 적으면 적은 순서대로 하나씩. 적지 않으면 지금 고른 것
        #[arg(conflicts_with = "all", value_parser = crate::shared::profiles::account)]
        profiles: Vec<String>,
        /// 켜 둔 프로필 모두를 고른 뒤에
        #[arg(long)]
        all: bool,
        /// 다른 프로필을 받는 중이면, 그 일을 보관해 두고 이 프로필로 바꾸기
        #[arg(long, requires = "profiles")]
        switch: bool,
        /// 골라 둔 프로필 가운데 아직 남은 것을 이 프로필들로, 이 순서대로 바꾸기. 받는 중인
        /// 것도 적으면 마저 받고, 적지 않으면 받은 사진을 두고 다음으로 넘어갑니다
        #[arg(long, requires = "profiles", conflicts_with_all = ["switch", "all"])]
        rest: bool,
        #[command(flatten)]
        wait: Wait,
    },
    /// 일시정지. 하던 사진까지 마무리될 때까지 기다립니다. 다시 받게 할 때까지 묶음의 차례가 와도
    /// 받지 않습니다
    Pause,
    /// 그만두고 하던 일을 옮겨 두기. 다른 프로필을 고를 수 있고, 다시 고르면 이어서 합니다
    Stop,
    /// 이어서 하기
    Resume {
        #[command(flatten)]
        wait: Wait,
    },
    /// 실패한 작업 다시 하기
    Retry {
        #[command(flatten)]
        wait: Wait,
    },
    /// 기다린 뒤 저절로 이어서 하기를 취소
    CancelWait,
    /// 인스타그램 화면을 앱에서 직접 쓰기. 받는 중이면 멈췄다가, --done이면 앱에 돌려주고 이어서 받기
    Instagram {
        /// 다 했으니 화면을 앱에 돌려주기
        #[arg(long)]
        done: bool,
    },
    /// 서버에 연결하기. 확인 번호가 나오면 서버 화면이나 muselens server computers accept로 수락합니다.
    /// 전에 연결한 서버의 주소만 바뀌었으면 번호 없이 바로 이어집니다
    Connect {
        /// 브라우저로 서버 화면을 여는 주소
        #[arg(required_unless_present_any = ["code_file", "stop"], conflicts_with = "code_file")]
        address: Option<String>,
        /// 주소 대신 쓸 일회용 연결 코드가 든 파일. -이면 표준 입력
        #[arg(long)]
        code_file: Option<PathBuf>,
        /// 서버에 보일 이 컴퓨터의 이름, 64자까지. 없으면 컴퓨터의 이름
        #[arg(long, value_parser = computer_name)]
        name: Option<String>,
        /// 수락을 기다리는 일을 그만두기
        #[arg(long, conflicts_with_all = ["address", "code_file", "name"])]
        stop: bool,
    },
    /// 서버 연결 확인
    Check,
    /// 이 컴퓨터를 서버에서 빼기. 받는 중이면 먼저 일시정지합니다. 저장한 사진은 그대로 있고, 다시 쓰려면
    /// connect로 연결을 요청합니다
    Disconnect {
        #[command(flatten)]
        yes: Consent,
    },
    /// 서버와 다른 컴퓨터에 보이는 이 컴퓨터의 이름
    ComputerName {
        /// 새 이름, 64자까지. 적지 않으면 지금 것을 보여 줍니다
        #[arg(value_parser = computer_name)]
        name: Option<String>,
    },
    /// 인스타그램에서 로그아웃. 새 로그인은 앱 창에서 직접 합니다
    SwitchAccount {
        #[command(flatten)]
        yes: Consent,
    },
    /// 서버의 프로필
    #[command(subcommand)]
    Profiles(ProfileCommand),
    /// 캡션을 만드는 컴퓨터
    #[command(subcommand)]
    Captions(Captions),
    /// 저장할 사진: any_trace는 사람이 조금이라도 보이면, person은 사람이 분명할 때만.
    /// 적지 않으면 지금 것을 보여 줍니다
    PhotoChoice {
        /// 저장할 사진
        #[arg(value_parser = ["any_trace", "person"])]
        choice: Option<String>,
        /// any_trace일 때 이 점수부터 저장하기. 0.01부터 확실한 사람의 점수 아래까지, 소수 셋째 자리까지
        #[arg(long, requires = "choice")]
        from: Option<f64>,
    },
    /// 하루 한도: slow는 보수, normal은 중간, fast는 공격적. 모든 컴퓨터에 다음 동작부터
    /// 적용됩니다. fast는 인스타그램이 요청을 막을 가능성이 더 큽니다. 적지 않으면 지금 것을 보여 줍니다
    Speed(SpeedChange),
    /// 하루 중 받는 시간(서버의 시간대). 모든 컴퓨터에 적용됩니다. 쉬는 시간에는 인스타그램에 아무것도
    /// 요청하지 않습니다. 하루 한도와 요청이 막힌 뒤의 대기는 그대로입니다. 적지 않으면 지금 것을 보여 줍니다
    Hours(HoursChange),
    /// 이 컴퓨터가 주기마다 스스로 받을 프로필. 다른 컴퓨터가 맡은 것은 그대로 두고, 모든 프로필을
    /// 받을 때는 건너뜁니다. 적지 않으면 지금 것을 보여 줍니다
    Schedule(ScheduleChange),
    /// 기준을 정하려고 서버의 사진 일부를 이 컴퓨터에서 다시 판정해 보기. 저장된 사진은 그대로입니다
    #[command(subcommand)]
    PhotoTrial(Trial),
    /// 최근 사람이 보이지 않아 받지 않은 사진. 사람에 가까운 것부터, 작은 그림이 있는 곳과 함께.
    /// 이 컴퓨터에서 본 300장까지 14일 동안 남습니다
    Dropped {
        /// 이 프로필만
        #[arg(long)]
        profile: Option<String>,
    },
    /// 컴퓨터를 켜면 앱도 켜고 하던 일을 이어서 하기
    AutoResume {
        /// 켜기나 끄기. 적지 않으면 지금 어떤지 보여 줍니다
        state: Option<Switch>,
    },
    /// 오래 걸린 수집이 끝나면 알리기
    Notify {
        /// 켜기나 끄기. 적지 않으면 지금 어떤지 보여 줍니다
        state: Option<Switch>,
    },
    /// 창을 띄우지 않고 최소화된 채로 켜기
    StartMinimized {
        /// 켜기나 끄기. 적지 않으면 지금 어떤지 보여 줍니다
        state: Option<Switch>,
    },
    /// 창을 쓰지 않으면 최소화할 때까지의 시간(분)
    AutoMinimize {
        /// 분. off면 최소화하지 않습니다. 적지 않으면 지금 것을 보여 줍니다
        #[arg(value_parser = ["off", "1", "3", "5"])]
        minutes: Option<String>,
    },
    /// 메뉴 아래에 흐르는 계기판을 보이거나 숨기기
    Ticker {
        /// 켜기나 끄기. 적지 않으면 지금 어떤지 보여 줍니다
        state: Option<Switch>,
    },
    /// 문제의 원인을 찾을 때, 다음 수집부터 자세한 기록 남기기
    DetailedTracing {
        /// 켜기나 끄기. 적지 않으면 지금 어떤지 보여 줍니다
        state: Option<Switch>,
    },
    /// 이 컴퓨터의 기록을 서버로 보내기. 아무것도 적지 않으면 지금 어떤지 보여 줍니다
    LogSending {
        /// 켜기나 끄기. 꺼져 있으면 기록은 이 컴퓨터에만 남습니다
        state: Option<Switch>,
        /// 이 정도 이상만 보내기
        #[arg(long, value_parser = ["debug", "info", "warn", "error"])]
        level: Option<String>,
        /// 서버에 닿지 않을 때 모아 둘 크기(MB). 넘치면 오래된 것부터 버립니다
        #[arg(long, value_parser = ["10", "20", "50", "100"])]
        keep_mb: Option<String>,
    },
    /// 이 컴퓨터가 지금 얼마나 바쁜지: CPU, GPU, 메모리, 디스크, 네트워크. 잴 수 없는 것은 빼고 보여 줍니다
    Machine,
    /// 연결된 컴퓨터마다 지금 받는 프로필과, 포스트 몇 개 가운데 몇 개까지 했는지. 서버에 바로 물어봅니다.
    /// 다른 컴퓨터에 일시정지, 이어서 하기, 업데이트를 시킬 수도 있습니다
    Computers {
        #[command(subcommand)]
        order: Option<Order>,
    },
    /// 서버, DB, NAS, 백업, 캡션이 지금 어떤지와, 알려야 할 문제
    Health,
    /// 앱, 엔진, 서버, 캡션 컴퓨터, 기다리는 까닭, 버전, 최근 오류를 한 번에 점검하고, 상태와 기록을
    /// 파일 하나로 남기기. 파일은 이 컴퓨터에만 있고, 앱이 꺼져 있어도 만듭니다
    Report {
        /// 앱이 만들어서 파일이 있는 폴더를 열어 보이기. 앱 화면의 단추와 같습니다
        #[arg(long)]
        show: bool,
    },
    /// 앱의 새 버전
    #[command(subcommand)]
    Update(Update),
    /// 화면 색
    Theme {
        /// 컴퓨터를 따르기, 밝게, 어둡게. 적지 않으면 지금 것을 보여 줍니다
        #[arg(value_parser = ["system", "light", "dark"])]
        theme: Option<String>,
    },
    /// 앱에서 서버의 갤러리 열기
    Gallery,
    /// 앱에서 서버의 화면 열기. 열쇠가 확인된 서버만 앱의 창에 열리고, 암호화를 모르는 이전 버전의 서버는
    /// 브라우저에 열립니다
    ServerScreen {
        /// 진행 상황, 갤러리, 사진 정리, 프로필, 컴퓨터, 설정
        #[arg(default_value = "progress", value_parser = ["progress", "gallery", "cleanup", "profiles", "computers", "settings"])]
        screen: String,
    },
    /// 앱 화면의 알림 닫기
    Dismiss,
    /// 읽지 못한 앱 파일을 알리는 글 닫기. 무엇이었는지는 status에 있습니다
    FilesSeen,
    /// 앱이 로그인, 설정, 기록을 두는 폴더. 앱이 꺼져 있어도 볼 수 있습니다
    Folder,
    /// 앱의 기록. 앱이 꺼져 있어도 볼 수 있습니다. --follow는 앱이 끝나면 함께 끝납니다
    Logs(Logs),
}
#[derive(clap::ValueEnum, Clone, Copy, PartialEq)]
pub(super) enum Window {
    /// 지금 상태 보기
    Show,
    /// 창 올리기
    Open,
    /// 최소화하기
    Minimize,
}
#[derive(clap::ValueEnum, Clone, Copy, PartialEq)]
pub(super) enum Switch {
    On,
    Off,
}
#[derive(clap::Subcommand)]
pub(super) enum Trial {
    /// 살펴보기 시작하기
    Start {
        /// 살펴볼 사진 수
        #[arg(long, default_value_t = 500, value_parser = clap::value_parser!(u16).range(1..=3000))]
        count: u16,
        #[command(flatten)]
        wait: Wait,
    },
    /// 살펴본 사진과, 지금 기준이나 다른 기준이면 몇 장을 저장하는지
    Show {
        /// 이 점수부터 저장한다면
        #[arg(long)]
        from: Option<f64>,
    },
    /// 그만 살펴보기. 지금까지 본 것은 남습니다
    Stop,
}
#[derive(clap::Subcommand)]
pub(super) enum Update {
    /// 클라이언트, 서버, DB의 버전, 이 버전에서 바뀐 것, 새 버전이 있는지
    Show,
    /// 새 버전이 있는지 지금 확인하기. 결과는 `show`로 봅니다
    Look,
    /// 기다리지 않고 지금 바꾸기. 하던 일은 멈췄다가 이어서 합니다
    Install,
}
pub(super) const SCREENS: [&str; 6] = [
    "collect", "captions", "profiles", "health", "history", "settings",
];
impl AppArguments {
    pub(super) fn folder(&self) -> Option<PathBuf> {
        self.data.clone().or_else(usual)
    }
    /// Where the app writes what it did, once it has run.
    pub(crate) fn logs(&self) -> Option<PathBuf> {
        let operations = self.folder()?.join("Operations");
        operations.is_dir().then(|| operations.join("logs"))
    }
}
