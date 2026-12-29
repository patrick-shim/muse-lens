//! What an owner is told when work waits, stops or is refused: what happened, what the
//! program does about it and what the owner can do. This is the only place for these
//! words. `muselens-contract-gen` writes them for the screens; the command line reads them
//! here. A name is stable, so logs and answers carry the name and never the words.
use crate::base::reasons::{PaceReason, WaitReason};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// All is well, or it goes on by itself soon.
    Ok,
    /// It goes on by itself, but takes longer than it should.
    Warn,
    /// Nothing goes on until the owner does something.
    Bad,
}
impl Tone {
    pub fn name(self) -> &'static str {
        match self {
            Self::Ok => "ok",
            Self::Warn => "warn",
            Self::Bad => "bad",
        }
    }
}

/// Stands in `doing` and in labels for "07:20에", or "때가 되면" when no time is known.
pub const WHEN: &str = "{when}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Words {
    pub tone: Tone,
    pub title: &'static str,
    pub doing: &'static str,
    /// Left out when there is nothing for the owner to do.
    pub you_can: Option<&'static str>,
    /// The same for Windows, where the owner does something else there.
    pub on_windows: Option<&'static str>,
}
impl Words {
    /// What the owner of this computer can do.
    pub fn here(self) -> Option<&'static str> {
        self.on_windows.filter(|_| cfg!(windows)).or(self.you_can)
    }
}

macro_rules! said {
    ($(#[$about:meta])* $group:ident {
        $($variant:ident $name:literal $tone:ident $title:literal $doing:literal $(youcan $can:literal)? $(windows $windows:literal)?;)+
    }) => {
        $(#[$about])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $group { $($variant),+ }
        impl $group {
            pub const ALL: &[Self] = &[$(Self::$variant),+];
            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }
            pub fn named(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)+ _ => None }
            }
            pub fn words(self) -> Words {
                match self {
                    $(Self::$variant => Words {
                        tone: Tone::$tone,
                        title: $title,
                        doing: $doing,
                        you_can: None$(.or(Some($can)))?,
                        on_windows: None$(.or(Some($windows)))?,
                    }),+
                }
            }
        }
    };
}

said! {
    /// Why work waits or stands still.
    Situation {
        TooManyRequests "too_many_requests" Warn
            "인스타그램이 요청을 잠시 막았습니다"
            "계정을 지키려고 쉽니다. {when} 자동으로 이어서 합니다.";
        TooManyRequestsOpen "too_many_requests_open" Warn
            "인스타그램이 요청을 잠시 막았습니다"
            "언제 이어서 할지는 서버가 아직 모릅니다."
            youcan "수집하던 컴퓨터의 앱에서 확인해 주세요.";
        Pace "pace" Warn
            "계정을 지키려고 천천히 가고 있습니다"
            "{when} 자동으로 이어서 합니다.";
        PaceDay "pace_day" Ok
            "하루에 받을 양을 다 받아 앱이 쉬는 중입니다"
            "인스타그램이 막은 것이 아니라, 계정을 지키려고 하루에 받는 양을 정해 두었습니다. {when} 자동으로 이어서 받습니다."
            youcan "하루 양은 인스타그램 계정 하나로 세므로 프로필을 바꿔도 같습니다. 설정의 하루 한도에서 볼 수 있습니다.";
        PaceDayLowered "pace_day_lowered" Ok
            "하루에 받을 양을 다 받아 앱이 쉬는 중입니다"
            "지금 막힌 것이 아닙니다. 전에 인스타그램이 요청을 막은 적이 있어, 계정을 지키려고 하루에 받는 양을 줄여 두었습니다. {when} 자동으로 이어서 받습니다."
            youcan "하루 양은 인스타그램 계정 하나로 세므로 프로필을 바꿔도 같습니다. 문제없이 수집한 날이 7일 쌓일 때마다 두 배로 늘고, 길면 14일쯤 뒤에 원래 양으로 돌아옵니다.";
        Hours "hours" Ok
            "지금은 쉬는 시간입니다"
            "정해 둔 시간에만 받습니다. {when} 자동으로 이어서 받습니다."
            youcan "받는 시간은 설정에서 바꿀 수 있습니다.";
        Rest "rest" Ok
            "잠깐 쉬는 시간입니다"
            "{when} 자동으로 이어서 합니다.";
        Network "network" Warn
            "인터넷 연결이 끊겼습니다"
            "연결되면 멈춘 곳부터 이어서 합니다."
            youcan "와이파이나 랜선을 확인해 주세요.";
        ServerAway "server_away" Warn
            "서버에 닿지 않습니다"
            "계속 다시 연결해 봅니다. 받은 것은 그대로 있습니다."
            youcan "오래 이어지면 서버가 켜져 있고, 집 네트워크나 VPN에 연결돼 있는지 확인해 주세요.";
        DatabaseAway "database_away" Bad
            "서버가 DB에 닿지 않습니다"
            "사진을 잃지 않도록 저장을 멈추고 계속 다시 연결해 봅니다. 받은 것은 그대로 있습니다."
            youcan "DB가 있는 컴퓨터가 켜져 있고 디스크에 공간이 남았는지 확인해 주세요. 그래도 안 되면 PostgreSQL이 켜져 있는지 봐 주세요.";
        ServerStarting "server_starting" Warn
            "서버가 켜지는 중입니다"
            "잠시 뒤에 저절로 이어서 합니다."
            youcan "몇 분이 지나도 그대로면 서버의 기록을 확인해 주세요.";
        NetworkAway "network_away" Warn
            "인터넷 연결이 끊겼습니다"
            "다시 연결되면 저절로 이어서 받습니다. 받은 것은 그대로 있습니다."
            youcan "오래 이어지면 이 컴퓨터의 인터넷 연결을 확인해 주세요.";
        EngineAgain "engine_again" Warn
            "사진을 받는 프로그램이 갑자기 끝났습니다"
            "저절로 다시 시작해 멈춘 곳부터 이어서 받습니다. 받은 것은 그대로 있습니다."
            youcan "거듭 끝나면 멈추고 알려 드립니다.";
        EngineSilent "engine_silent" Warn
            "앱이 서버의 상태를 묻지 못했습니다"
            "이 컴퓨터의 앱에서 생긴 문제입니다. 서버가 멈췄다는 뜻은 아닙니다. 잠시 뒤에 다시 묻습니다."
            youcan "계속 이 말이 보이면 앱을 다시 시작해 주세요.";
        PageAgain "page_again" Warn
            "인스타그램 화면이 갑자기 멈췄습니다"
            "저절로 화면을 새로 열어 멈춘 곳부터 이어서 받습니다. 받은 것은 그대로 있습니다."
            youcan "거듭 멈추면 쉬고 알려 드립니다.";
        Again "again" Warn
            "하던 일이 도중에 멈춰 잠시 쉽니다" "조금 뒤에 멈춘 곳부터 저절로 다시 해 봅니다. 받은 것은 그대로 있습니다."
            youcan "거듭 멈추면 까닭을 알려 드립니다.";
        StorageAway "storage_away" Bad
            "NAS에 닿지 않습니다"
            "사진을 잃지 않도록 저장을 멈추고 NAS를 기다립니다."
            youcan "NAS가 켜져 있는지 확인해 주세요.";
        StorageLost "storage_lost" Bad
            "NAS에 닿지 않습니다"
            "받은 것은 그대로 있고 멈춰 있습니다."
            youcan "NAS가 켜져 있는지 확인한 뒤 계속을 눌러 주세요.";
        SignIn "sign_in" Bad
            "인스타그램 로그인이 필요합니다"
            "로그인하면 멈춘 곳부터 이어서 합니다."
            youcan "앱의 인스타그램 화면에서 로그인해 주세요.";
        OtherLogin "other_login" Bad
            "인스타그램에 다른 계정으로 로그인되어 있습니다"
            "어느 계정으로 받을지 정할 때까지 멈춰 있습니다."
            youcan "이 계정으로 받으려면 계속을 눌러 주세요. 아니면 먼저 원래 계정으로 로그인해 주세요.";
        CheckScreen "check_screen" Bad
            "인스타그램이 확인을 요청합니다"
            "확인이 끝날 때까지 멈춰 있습니다."
            youcan "앱의 인스타그램 화면에서 직접 확인해 주세요.";
        Restricted "restricted" Bad
            "인스타그램이 계정 사용을 제한했습니다"
            "수집을 멈췄고 자동으로 다시 시작하지 않습니다."
            youcan "인스타그램의 안내를 확인한 뒤 계속을 눌러 주세요.";
        GaveUp "gave_up" Bad
            "인스타그램이 계속 요청을 막습니다"
            "세 번 다시 해 봤고, 더는 스스로 시작하지 않습니다."
            youcan "하루쯤 둔 뒤에 직접 다시 시작해 주세요. 받던 곳부터 이어집니다.";
        RateLimitStopped "rate_limit_stopped" Bad
            "인스타그램이 요청을 잠시 막았습니다"
            "계정을 지키려고 멈췄고, 스스로 다시 시작하지 않습니다."
            youcan "몇 시간 둔 뒤에 계속을 눌러 주세요.";
        Paused "paused" Ok
            "일시정지했습니다"
            "받은 것은 그대로 있습니다."
            youcan "계속을 누르면 이어서 합니다.";
        Stopped "stopped" Ok
            "중지했습니다"
            "스스로 다시 시작하지 않습니다."
            youcan "새 사진 받기를 누르면 다시 시작합니다.";
        Cancelled "cancelled" Ok
            "이 일은 취소됐습니다"
            "다시 시작하지 않습니다. 저장한 사진은 그대로 있습니다.";
        OtherComputer "other_computer" Ok
            "다른 컴퓨터가 이 일을 하고 있습니다"
            "같은 프로필을 두 번 받지 않습니다.";
        OwnRunEnding "own_run_ending" Ok
            "하던 수집을 이어받을 준비를 하고 있습니다"
            "서버가 지난 연결을 정리하면, 2분 안에 멈춘 곳부터 저절로 이어서 받습니다.";
        ComputerNotAnswering "computer_not_answering" Warn
            "수집하던 컴퓨터가 응답하지 않습니다"
            "받은 것은 그대로 있습니다."
            youcan "그 컴퓨터가 켜져 있고 앱이 열려 있는지 확인해 주세요.";
        WaitingForComputer "waiting_for_computer" Ok
            "수집할 컴퓨터를 기다립니다"
            "앱이 수집하고 있거나 새로 시작하면 차례대로 합니다.";
        ProfileOff "profile_off" Ok
            "꺼 둔 프로필입니다"
            "받다 만 것은 그대로 두었습니다."
            youcan "프로필을 다시 켜면 이어서 합니다.";
        Saving "saving" Ok
            "저장을 마무리하고 있습니다"
            "받은 사진을 NAS에 넣는 중입니다.";
        Scheduled "scheduled" Ok
            "정해진 시간을 기다립니다"
            "{when} 시작할 수 있습니다.";
        NoCaptionComputer "no_caption_computer" Warn
            "캡션을 쓸 컴퓨터가 없습니다"
            "캡션만 쉬고 사진은 계속 받습니다. 한 대가 돌아오면 캡션을 이어서 씁니다."
            youcan "캡션 컴퓨터 한 대를 켜 주세요.";
        CaptionsNoServer "captions_no_server" Warn
            "캡션 프로그램이 서버에 닿지 않습니다"
            "캡션만 쉬고 사진은 계속 받습니다. 다시 닿으면 남은 캡션을 저절로 이어서 씁니다."
            youcan "서버가 켜져 있는데도 계속되면 Mac의 시스템 설정, 개인정보 보호 및 보안, 로컬 네트워크에서 MuseLens와 muselens-captions를 켜 주세요."
            windows "서버가 켜져 있는데도 계속되면 이 PC가 서버와 같은 네트워크에 있는지 보고, 보안 프로그램이 MuseLens와 muselens-captions를 막지 않는지 봐 주세요.";
        CaptionsNoOllama "captions_no_ollama" Warn
            "캡션을 쓰는 Ollama를 찾지 못했습니다"
            "캡션만 쉬고 사진은 계속 받습니다."
            youcan "ollama.com에서 Ollama를 설치해 켜 주세요. 이미 있다면 켜져 있는지 봐 주세요.";
        CaptionsNoModel "captions_no_model" Warn
            "Ollama에 사진을 볼 수 있는 모델이 없습니다"
            "캡션만 쉬고 사진은 계속 받습니다."
            youcan "Ollama에서 사진을 볼 수 있는(vision) 모델을 하나 받은 뒤 다시 찾아 주세요.";
        CaptionsSetupFailed "captions_setup_failed" Warn
            "캡션 프로그램을 시작하지 못했습니다"
            "바뀐 것은 없습니다. 사진은 계속 받습니다."
            youcan "잠시 뒤 다시 시작해 주세요. 되풀이되면 앱을 새로 설치해 주세요.";
        DetectorBroken "detector_broken" Bad
            "사람 확인이 작동하지 않습니다"
            "확인하지 못한 사진을 올리지 않도록 멈췄습니다."
            youcan "앱을 다시 열어 주세요. 그래도 멈추면 앱의 파일이 깨진 것이니 앱을 새로 설치해 주세요.";
        Updating "updating" Ok
            "서버를 점검하거나 새 버전으로 바꾸고 있습니다"
            "끝나면 멈춘 곳부터 자동으로 이어서 합니다.";
        UpdateRequired "update_required" Bad
            "앱이 오래됐습니다"
            "새 버전으로 바꾸기 전에는 수집하지 않습니다."
            youcan "앱을 업데이트해 주세요.";
        ServerLost "server_lost" Bad
            "서버에 닿지 않습니다"
            "받은 것은 그대로 있고 멈춰 있습니다."
            youcan "서버가 켜져 있고, 집 네트워크나 VPN에 연결돼 있는지 확인한 뒤 다시 해 주세요.";
        ServerUnread "server_unread" Bad
            "서버의 답을 읽지 못했습니다"
            "서버는 켜져 있지만 앱이 그 답을 이해하지 못했습니다. 잘못하신 것은 없고 받은 사진도 그대로 있으며, 저절로 다시 확인합니다."
            youcan "계속되면 앱과 서버를 모두 새 버전으로 업데이트해 주세요.";
        ServerBusy "server_busy" Bad
            "서버가 앞의 일을 마치지 못했습니다"
            "오래 기다려도 차례가 오지 않아 멈췄습니다. 받은 것은 그대로 있습니다."
            youcan "잠시 뒤에 계속을 눌러 주세요.";
        ServerTooOld "server_too_old" Bad
            "서버가 이 앱보다 이전 버전입니다"
            "인스타그램을 열지 않았고, 받은 것은 그대로 있습니다."
            youcan "서버를 먼저 업데이트해 주세요.";
        ServerBehind "server_behind" Warn
            "서버가 이 앱보다 이전 버전입니다"
            "사진은 그대로 받습니다. 이 서버가 모르는 설정은 이 컴퓨터에만 남고, 보이지 않는 화면이 있을 수 있습니다."
            youcan "서버를 업데이트해 주세요.";
        NotUnderstood "not_understood" Warn
            "앱이 이 요청을 처리하지 못했습니다" "바뀌지 않았을 수 있습니다."
            youcan "입력한 내용을 확인해 주세요. 되풀이되면 상태 화면에서 점검 보고서를 만들어 주세요.";
        ServerPaused "server_paused" Bad
            "서버에서 멈춰 둔 일입니다"
            "받은 것은 그대로 있습니다."
            youcan "서버 화면에서 다시 시작해 주세요.";
        Turn "turn" Ok
            "차례를 기다립니다"
            "서버가 앞의 일을 마치면 이어서 합니다.";
        StorageOff "storage_off" Bad
            "NAS에 저장하기가 꺼져 있습니다"
            "사진을 둘 곳이 없어 받지 않습니다."
            youcan "서버 설정에서 저장을 켜 주세요.";
        UnfinishedBefore "unfinished_before" Bad
            "이 프로필에는 받다 만 일이 있습니다"
            "같은 프로필을 두 번 받지 않습니다."
            youcan "프로필 목록에서 이 프로필을 다시 골라 이어서 받아 주세요.";
        TakenOver "taken_over" Bad
            "다른 컴퓨터가 이 일을 이어받았습니다"
            "두 번 받지 않도록 이 컴퓨터는 멈췄습니다."
            youcan "이 컴퓨터에서 받으려면 그 일이 끝난 뒤 계속을 눌러 주세요.";
        PostsUnread "posts_unread" Bad
            "읽지 못한 포스트가 있습니다"
            "받은 사진은 모두 그대로 있습니다."
            youcan "계속을 누르면 남은 포스트를 다시 봅니다.";
        PageChanged "page_changed" Bad
            "인스타그램 화면이 바뀐 것 같습니다"
            "포스트를 하나도 읽지 못해 멈췄습니다. 앱을 고쳐야 할 수 있습니다. 받은 것은 그대로 있습니다."
            youcan "앱을 최신 버전으로 업데이트한 뒤 계속을 눌러 주세요. 그래도 같으면 앱이 고쳐진 뒤에 이어서 받을 수 있습니다.";
        ProfilePrivate "profile_private" Bad
            "비공개 프로필이라 포스트를 볼 수 없습니다"
            "앱에 로그인한 계정이 팔로우해야 보입니다. 받은 사진은 그대로 있습니다."
            youcan "팔로우가 받아들여진 뒤 이 프로필을 다시 받아 주세요.";
        ProfileGone "profile_gone" Bad
            "인스타그램에 이 이름의 프로필이 없습니다"
            "이름을 바꿨거나 없앤 프로필입니다. 받은 사진은 그대로 있습니다."
            youcan "인스타그램에서 지금 이름을 확인하고, 프로필 메뉴에서 이 프로필의 이름을 바꿔 주세요.";
        ProfileReplaced "profile_replaced" Bad
            "예전에 받은 포스트가 이 프로필에 하나도 없습니다"
            "다른 사람이 이 이름을 쓰고 있을 수 있어서, 사진을 받지 않고 멈췄습니다."
            youcan "인스타그램에서 프로필을 확인해 주세요. 같은 사람이면 계속을 눌러 이어서 받고, 아니면 그 일을 멈추고 프로필 메뉴에서 이름을 바꿔 주세요.";
        ListUnread "list_unread" Bad
            "포스트 목록을 읽지 못했습니다"
            "인스타그램이 느리거나 화면이 바뀌었습니다. 받은 것은 그대로 있습니다."
            youcan "계속을 누르면 다시 해 봅니다.";
        DiskFull "disk_full" Bad
            "이 컴퓨터에 남은 공간이 없습니다"
            "사진을 잃지 않도록 멈췄습니다. 받은 것은 그대로 있고, 공간이 생기면 저절로 이어서 받습니다."
            youcan "디스크 공간을 1GB 넘게 마련해 주세요. 몇 분이 지나도 그대로면 계속을 눌러 주세요.";
        FilesUnreadable "files_unreadable" Bad
            "앱이 이 컴퓨터에 둔 파일을 쓸 수 없습니다"
            "망가뜨리지 않도록 멈췄습니다. 저장한 사진은 그대로 있습니다."
            youcan "앱을 다시 열어 보고, 그래도 안 되면 설정에서 서버와 다시 연결해 주세요.";
        ConnectionCode "connection_code" Bad
            "서버 주소를 읽지 못했습니다"
            "아직 연결하지 않았습니다."
            youcan "브라우저에서 서버 화면을 열고, 주소창의 주소를 http부터 복사해 주세요.";
        ConnectionDeclined "connection_declined" Warn
            "서버에서 이 컴퓨터의 연결을 거절했습니다"
            "연결하지 않았습니다."
            youcan "잘못 거절했으면 다시 연결해 주세요.";
        ConnectionExpired "connection_expired" Warn
            "10분 안에 수락하지 않아 연결 요청이 끝났습니다"
            "연결하지 않았습니다."
            youcan "다시 연결한 뒤, 서버 화면에서 같은 번호를 찾아 수락해 주세요.";
        ConnectionsFull "connections_full" Warn
            "연결을 기다리는 컴퓨터가 너무 많습니다"
            "연결하지 않았습니다."
            youcan "서버의 컴퓨터 화면에서 모르는 요청을 거절한 뒤 다시 연결해 주세요.";
        ConnectionRefused "connection_refused" Bad
            "서버가 이 컴퓨터를 받아 주지 않습니다"
            "서버에서 이 컴퓨터를 뺐거나, 넣은 코드가 맞지 않습니다."
            youcan "서버 주소를 넣어 다시 연결해 주세요. 저장한 사진은 그대로 있습니다.";
        NotConnected "not_connected" Bad
            "서버에 연결하지 못했습니다"
            "아직 연결하지 않았습니다."
            youcan "서버 주소를 확인하고 다시 연결해 주세요.";
        EngineEnded "engine_ended" Bad
            "사진을 받는 프로그램이 갑자기 끝났습니다"
            "저절로 이어지지 않아 멈췄습니다. 받은 것은 그대로 있습니다."
            youcan "앱을 다시 연 뒤 계속을 누르면 멈춘 곳부터 이어서 합니다.";
        PageEnded "page_ended" Bad
            "인스타그램 화면이 거듭 멈췄습니다"
            "저절로 이어지지 않아 멈췄습니다. 받은 것은 그대로 있습니다."
            youcan "앱을 다시 연 뒤 계속을 누르면 멈춘 곳부터 이어서 합니다.";
        ServerMoved "server_moved" Bad
            "서버가 이 주소로 온 요청을 받지 않습니다"
            "서버의 주소가 바뀐 것 같습니다. 받은 것은 그대로 있습니다."
            youcan "브라우저로 서버 화면이 열리는 주소를 확인하고, 설정에서 그 주소로 다시 연결해 주세요.";
        StorageUnclear "storage_unclear" Bad
            "사진을 저장할 곳이 하나로 정해져 있지 않습니다"
            "저장소가 등록되지 않았거나 둘 이상 켜져 있어 받지 않습니다."
            youcan "서버의 관리 화면에서 저장소를 하나만 켠 뒤 새 사진 받기를 눌러 주세요.";
        NoFolder "no_folder" Bad
            "이 프로필의 폴더가 정해져 있지 않습니다"
            "사진을 어디에 둘지 몰라 받지 않습니다."
            youcan "프로필 메뉴에서 폴더를 정한 뒤 다시 받아 주세요. 다른 프로필은 지금도 받을 수 있습니다.";
        NoProfiles "no_profiles" Bad
            "켜 둔 프로필이 없습니다"
            "받을 프로필이 없어 시작하지 않았습니다."
            youcan "프로필 메뉴에서 프로필을 추가하거나 다시 켜 주세요.";
        ServerSettings "server_settings" Bad
            "서버의 수집 설정이 준비되지 않았습니다"
            "설정이 없거나 옛 버전의 것이라 새로 받지 않습니다. 받은 것은 그대로 있습니다."
            youcan "서버의 관리 화면에서 수집 설정을 새로 켜 주세요. 받다가 멈춘 프로필은 지금도 이어서 받을 수 있습니다.";
        SavedFull "saved_full" Bad
            "멈춰 둔 일이 가득 찼습니다"
            "멈춰 둔 일은 256개까지 둘 수 있어, 하던 일을 옮겨 두지 못했습니다. 받은 것은 그대로 있습니다."
            youcan "계속을 눌러 하던 일을 끝내 주세요. 끝나면 다른 프로필을 고를 수 있습니다.";
        ListLimited "list_limited" Bad
            "포스트가 정해 둔 목록의 한도보다 많습니다"
            "끝까지 읽었는지 알 수 없어 멈췄습니다. 받은 것은 그대로 있습니다."
            youcan "서버의 관리 화면에서 한 번에 읽는 포스트 수의 한도를 늘려 주세요. 다른 프로필은 지금도 받을 수 있습니다.";
        ServerDisagrees "server_disagrees" Bad
            "서버와 앱의 기록이 서로 맞지 않습니다"
            "서버가 이 일을 이어 받지 않아 멈췄습니다. 받은 것은 그대로 있습니다."
            youcan "계속을 눌러 다시 해 주세요. 또 멈추면 다른 프로필을 먼저 받고, 상태 화면에서 점검 보고서를 만들어 주세요.";
        Problem "problem" Bad
            "까닭을 알 수 없이 멈췄습니다"
            "앱이 까닭을 알아내지 못했습니다. 받은 것은 그대로 있습니다."
            youcan "계속을 눌러 다시 해 주세요. 또 멈추면 다른 프로필을 먼저 받고, 상태 화면에서 점검 보고서를 만들어 주세요.";
    }
}

/// One line of the history of a collection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    pub tone: Tone,
    /// `{count}` stands for the number that comes with it.
    pub text: &'static str,
}

macro_rules! news {
    ($(#[$about:meta])* $group:ident { $($variant:ident $name:literal $tone:ident $text:literal;)+ }) => {
        $(#[$about])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub enum $group { $($variant),+ }
        impl $group {
            pub const ALL: &[Self] = &[$(Self::$variant),+];
            pub fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }
            pub fn line(self) -> Line {
                match self { $(Self::$variant => Line { tone: Tone::$tone, text: $text }),+ }
            }
        }
    };
}

news! {
    /// What the engine did, as far as an owner wants to know it. Everything else that it
    /// tells is only for the log.
    News {
        Connected "connected" Ok "서버에 연결했습니다";
        Begun "begun" Ok "수집을 시작했습니다";
        ListRead "list_read" Ok "포스트 목록을 읽었습니다. {count}개를 확인합니다";
        NothingNew "nothing_new" Ok "새로 올라온 포스트가 없습니다";
        ListAgain "list_again" Ok "포스트 목록을 다시 여는 중";
        PostOpened "post_opened" Ok "포스트를 열었습니다";
        PostKnown "post_known" Ok "이미 받은 포스트라 넘어갔습니다";
        PostLater "post_later" Warn "포스트 하나를 나중에 다시 보기로 했습니다";
        PostUnread "post_unread" Warn "포스트 하나를 읽지 못해 나중에 다시 봅니다";
        PostSkipped "post_skipped" Warn "열 수 없는 포스트를 건너뛰었습니다";
        PostOfOthers "post_of_others" Ok "다른 사람의 포스트라 넘어갔습니다";
        PhotoKnown "photo_known" Ok "{count}번째 사진은 이미 있어서 넘어갔습니다";
        PhotoKept "photo_kept" Ok "{count}번째 사진은 NAS에 이미 있습니다";
        PhotoSent "photo_sent" Ok "{count}번째 사진을 NAS로 보냈습니다";
        PhotoNoPerson "photo_no_person" Ok "{count}번째 사진은 사람이 없어 저장하지 않았습니다";
        Video "video" Ok "{count}번째는 영상이라 넘어갔습니다";
        ProfilePassed "profile_passed" Ok "끄거나 뺐거나 다른 컴퓨터가 맡은 프로필이라 다음 프로필로 넘어갔습니다";
        PrivatePassed "private_passed" Warn "비공개 프로필이라 다음 프로필로 넘어갔습니다";
        GonePassed "gone_passed" Warn "인스타그램에 없는 프로필이라 다음 프로필로 넘어갔습니다";
        WhosePassed "whose_passed" Warn "다른 사람의 것이 됐을 수 있는 프로필이라, 답을 주실 때까지 다음 프로필로 넘어갑니다";
        ListPassed "list_passed" Warn "포스트 목록을 읽지 못해 다음 프로필로 넘어갔습니다";
        RestPassed "rest_passed" Warn "이 프로필의 남은 포스트는 다음에 다시 보기로 하고 다음 프로필로 넘어갔습니다";
        WaitTaken "wait_taken" Ok "다른 컴퓨터가 이어받았거나 취소된 수집이라 이 컴퓨터는 그만 기다립니다";
        Rests "rests" Ok "계정을 지키려고 잠깐 쉬는 중";
        NoticeUnclear "notice_unclear" Warn "인스타그램이 까닭 없이 나중에 다시 하라고 해서, 10분 쉬고 한 번 더 봅니다";
        ServerAwaited "server_awaited" Warn "서버의 답을 기다리는 중";
        Woke "woke" Ok "잠자기에서 깨어나 이어서 하는 중";
        ClockOff "clock_off" Warn "이 컴퓨터의 시계가 서버와 {count}분 다릅니다. 서버의 시각으로 계산해 계속 받습니다";
        WorkUnknown "work_unknown" Warn "서버에 없는 지난 작업의 기록을 치웠습니다. 다시 시작하면 처음부터 확인하고, 이미 있는 사진은 다시 저장하지 않습니다";
        WorkDamaged "work_damaged" Warn "깨져서 읽을 수 없는 지난 작업의 기록을 따로 치웠습니다. 다시 시작하면 처음부터 확인하고, 이미 있는 사진은 다시 저장하지 않습니다";
        ServerRenewed "server_renewed" Ok "서버가 새 버전으로 바뀌는 동안 기다립니다";
        ReviewAsked "review_asked" Warn "인스타그램이 확인을 요청했습니다";
        AllSaved "all_saved" Ok "받은 사진이 모두 저장된 것을 확인했습니다";
    }
}

said! {
    /// Where the app keeps its login and settings, and what became of the folder under the
    /// name of the earlier app.
    Folder {
        Moved "moved" Ok
            "앱 데이터를 MuseLens 폴더로 옮겼습니다"
            "로그인과 설정은 그대로이고, 예전 이름의 폴더는 남아 있지 않습니다.";
        Update "update" Ok
            "새 버전이 잘 도는지 확인하고 있습니다"
            "확인이 끝나면 앱 데이터를 MuseLens 폴더로 옮깁니다. 그때까지 예전 폴더를 씁니다.";
        Running "running" Ok
            "예전 이름의 폴더를 아직 쓰고 있습니다"
            "앱을 다음에 켤 때 MuseLens 폴더로 옮깁니다.";
        Kept "kept" Warn
            "앱 데이터를 아직 옮기지 못했습니다"
            "예전 폴더를 그대로 쓰므로 로그인과 설정은 안전합니다. 다음에 켤 때 다시 옮깁니다.";
        CaptionsLeft "captions_left" Warn
            "캡션 프로그램이 아직 쉬고 있습니다"
            "앱 데이터는 MuseLens 폴더로 옮겼고, 다음에 켤 때 캡션 프로그램을 다시 등록합니다."
            youcan "바로 쓰려면 앱을 다시 켜 주세요.";
        Remains "remains" Warn
            "예전 이름의 폴더가 조금 남았습니다"
            "앱은 MuseLens 폴더를 씁니다. 다음에 켤 때 나머지를 다시 정리합니다.";
        Both "both" Warn
            "예전 이름의 폴더가 하나 더 있습니다"
            "앱은 MuseLens 폴더만 쓰고, 예전 폴더는 덮어쓰거나 지우지 않습니다."
            youcan "필요한 것이 없는지 확인한 뒤 직접 지워 주세요.";
    }
}

said! {
    /// Why the app does not start at all. It then has changed nothing.
    Start {
        FolderTooLong "folder_too_long" Bad
            "앱 데이터 폴더의 경로가 너무 깁니다"
            "Windows에서는 경로가 이렇게 길면 로그인이 저장되지 않아 앱을 켜지 않았습니다."
            youcan "앱 데이터를 더 짧은 경로에 두고 다시 켜 주세요.";
        FolderElsewhere "folder_elsewhere" Bad
            "앱 데이터 폴더가 네트워크에 있습니다"
            "앱 데이터는 이 컴퓨터의 디스크에 있어야 안전해서 앱을 켜지 않았습니다."
            youcan "앱 데이터를 이 컴퓨터의 디스크에 두고 다시 켜 주세요.";
        FolderClosed "folder_closed" Bad
            "앱 데이터 폴더에 쓸 수 없습니다"
            "로그인과 하던 작업을 저장할 수 없어서 앱을 켜지 않았습니다."
            youcan "앱 데이터 폴더를 읽고 쓸 수 있게 권한을 바꾼 뒤 다시 켜 주세요.";
    }
}

/// How a waiting job is shown: a label that fits in a list, and its situation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Waiting {
    pub label: &'static str,
    pub situation: Situation,
}

/// The words for a waiting job. `timed` says whether the time it goes on is known.
pub fn waiting(reason: WaitReason, timed: bool) -> Waiting {
    let (label, situation) = match (reason, timed) {
        (WaitReason::ArchiveUnavailable, _) => ("NAS 기다림", Situation::StorageAway),
        (WaitReason::ProfileOff, _) => ("꺼진 프로필", Situation::ProfileOff),
        (WaitReason::RateLimited, true) => ("요청 제한, {when} 재개", Situation::TooManyRequests),
        (WaitReason::RateLimited, false) => ("요청 제한", Situation::TooManyRequestsOpen),
        (WaitReason::SignedOut, _) => ("로그인 필요", Situation::SignIn),
        (WaitReason::Restricted, _) => ("계정 제한", Situation::Restricted),
        (WaitReason::Paused, _) => ("일시정지", Situation::Paused),
        (WaitReason::Saving, _) => ("저장 마무리 중", Situation::Saving),
        (WaitReason::ComputerNotAnswering, _) => {
            ("컴퓨터 응답 없음", Situation::ComputerNotAnswering)
        }
        (WaitReason::Scheduled, true) => ("{when} 시작", Situation::Scheduled),
        (WaitReason::Scheduled, false) => ("시작 예정", Situation::Scheduled),
        (WaitReason::WaitingForComputer, _) => ("차례 기다림", Situation::WaitingForComputer),
    };
    Waiting { label, situation }
}

/// The server hands out no work, as a newer version of it waits.
pub const SERVER_UPDATING: &str = "server_updating";
/// Why an app is given no work yet, by what the server answers and what the engine finds.
pub const CLAIM_WAITS: [(&str, Situation); 11] = [
    ("browser_busy", Situation::OtherComputer),
    ("own_run_ending", Situation::OwnRunEnding),
    ("campaign_waiting", Situation::Turn),
    ("claim_archive_unavailable", Situation::StorageAway),
    ("claim_archive_disabled", Situation::StorageOff),
    ("claim_profile_unavailable", Situation::ProfileOff),
    ("claim_processing", Situation::Saving),
    ("claim_not_due", Situation::Scheduled),
    ("claim_paused", Situation::ServerPaused),
    ("server_unreachable", Situation::ServerAway),
    (SERVER_UPDATING, Situation::Updating),
];
pub fn claim_wait(reason: &str) -> Option<Situation> {
    CLAIM_WAITS
        .into_iter()
        .find_map(|(name, situation)| (name == reason).then_some(situation))
}

/// Why the shared pace makes a computer wait.
pub fn pace_wait(reason: PaceReason) -> Situation {
    match reason {
        PaceReason::Limit => Situation::Pace,
        PaceReason::Rest => Situation::Rest,
        PaceReason::SlowDown => Situation::TooManyRequests,
        PaceReason::Stopped => Situation::GaveUp,
    }
}

mod captions;
mod files;
mod parts;
mod posts;
mod refusals;
mod trials;
pub use captions::*;
pub use files::*;
pub use parts::*;
pub use posts::*;
pub use refusals::*;
pub use trials::*;

#[cfg(test)]
mod tests {
    use super::*;

    fn check(name: &str, words: Words) {
        assert!(
            !words.on_windows.is_some_and(|can| can.contains("Mac")),
            "{name}"
        );
        let can = [words.you_can, words.on_windows].map(|can| can.unwrap_or("-"));
        for text in [words.title, words.doing].into_iter().chain(can) {
            assert!(!text.trim().is_empty(), "{name}");
            // Neither a code nor a placeholder that nobody fills in.
            let rest = text.replace(WHEN, "");
            assert!(!rest.contains(['_', '{', '}']), "{name}: {text}");
        }
        assert!(!words.title.contains(WHEN), "{name}");
        // Nothing goes on by itself, so the owner has to learn what to do.
        assert!(words.tone != Tone::Bad || words.you_can.is_some(), "{name}");
    }

    #[test]
    fn every_name_has_its_own_words_and_leads_back() {
        for each in Situation::ALL {
            check(each.name(), each.words());
            assert_eq!(Situation::named(each.name()), Some(*each));
        }
        for each in Refusal::ALL {
            check(each.name(), each.words());
            assert_eq!(Refusal::named(each.name()), Some(*each));
        }
        assert_eq!(Refusal::named("some_new_code"), None);
        for each in Folder::ALL {
            check(each.name(), each.words());
            assert_eq!(Folder::named(each.name()), Some(*each));
        }
        for each in Start::ALL {
            check(each.name(), each.words());
            assert_eq!(Start::named(each.name()), Some(*each));
        }
        for each in Unread::ALL {
            check(each.name(), each.words());
            assert_eq!(Unread::named(each.name()), Some(*each));
        }
        for each in Trial::ALL {
            check(each.name(), each.words());
            assert_eq!(Trial::named(each.name()), Some(*each));
        }
    }

    #[test]
    fn a_line_of_the_history_is_no_code() {
        let lines = News::ALL.iter().map(|each| each.line());
        let lines = lines.chain(Skip::ALL.iter().map(|each| each.line()));
        for line in lines.chain(Shape::ALL.iter().map(|each| each.line())) {
            let text = line.text.replace("{count}", "");
            assert!(
                !text.is_empty() && !text.contains(['_', '{', '}']),
                "{text}"
            );
        }
    }

    #[test]
    fn a_time_is_promised_only_when_it_is_known() {
        let open = waiting(WaitReason::RateLimited, false);
        assert!(!open.label.contains(WHEN));
        assert!(!open.situation.words().doing.contains(WHEN));
        assert!(waiting(WaitReason::RateLimited, true).label.contains(WHEN));
    }
}
