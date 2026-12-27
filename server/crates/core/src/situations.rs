//! What an owner is told when work waits, stops or is refused: what happened, what the
//! program does about it and what the owner can do. This is the only place for these
//! words. `muselens-contract-gen` writes them for the screens; the command line reads them
//! here. A name is stable, so logs and answers carry the name and never the words.
use crate::contracts::{
    updates::SERVER_UPDATING,
    web::{PaceReason, ProblemKind, WaitReason},
};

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
}

macro_rules! said {
    ($(#[$about:meta])* $group:ident {
        $($variant:ident $name:literal $tone:ident $title:literal $doing:literal $(youcan $can:literal)?;)+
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
            "오늘 받을 만큼 받았습니다"
            "계정을 지키려고 하루에 받는 양을 정해 두었습니다. {when} 자동으로 이어서 받습니다."
            youcan "하루에 받는 포스트 수는 설정의 수집 속도에서 바꿀 수 있습니다.";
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
            youcan "오래 이어지면 서버가 켜져 있는지 확인해 주세요.";
        NetworkAway "network_away" Warn
            "인터넷 연결이 끊겼습니다"
            "다시 연결되면 저절로 이어서 받습니다. 받은 것은 그대로 있습니다."
            youcan "오래 이어지면 이 컴퓨터의 인터넷 연결을 확인해 주세요.";
        StorageAway "storage_away" Bad
            "NAS에 닿지 않습니다"
            "사진을 잃지 않도록 저장을 멈추고 NAS를 기다립니다."
            youcan "NAS가 켜져 있는지 확인해 주세요.";
        SignIn "sign_in" Bad
            "인스타그램 로그인이 필요합니다"
            "로그인하면 멈춘 곳부터 이어서 합니다."
            youcan "앱의 인스타그램 화면에서 로그인해 주세요.";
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
            youcan "한동안 둔 뒤에 새 사진 받기를 눌러 주세요.";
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
            youcan "서버가 켜져 있는데도 계속되면 Mac의 시스템 설정, 개인정보 보호 및 보안, 로컬 네트워크에서 MuseLens와 muselens-captions를 켜 주세요.";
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
            youcan "앱을 다시 열어 주세요.";
        Updating "updating" Ok
            "새 버전으로 바꾸고 있습니다"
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
            "받은 것은 그대로 있습니다. 서버가 꺼진 것이 아니라 앱이 답을 이해하지 못했고, 저절로 다시 확인합니다."
            youcan "계속되면 새 버전이 있는지 확인해 주세요.";
        ServerBusy "server_busy" Bad
            "서버가 앞의 일을 마치지 못했습니다"
            "오래 기다려도 차례가 오지 않아 멈췄습니다. 받은 것은 그대로 있습니다."
            youcan "잠시 뒤에 계속을 눌러 주세요.";
        ServerTooOld "server_too_old" Bad
            "서버가 이 앱보다 이전 버전입니다"
            "인스타그램을 열지 않았고, 받은 것은 그대로 있습니다."
            youcan "서버를 먼저 업데이트해 주세요.";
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
        ListUnread "list_unread" Bad
            "포스트 목록을 읽지 못했습니다"
            "인스타그램이 느리거나 화면이 바뀌었습니다. 받은 것은 그대로 있습니다."
            youcan "계속을 누르면 다시 해 봅니다.";
        DiskFull "disk_full" Bad
            "이 컴퓨터에 남은 공간이 없습니다"
            "사진을 잃지 않도록 멈췄습니다. 받은 것은 그대로 있습니다."
            youcan "디스크 공간을 마련한 뒤 계속을 눌러 주세요.";
        FilesUnreadable "files_unreadable" Bad
            "앱이 이 컴퓨터에 둔 파일을 쓸 수 없습니다"
            "망가뜨리지 않도록 멈췄습니다. 저장한 사진은 그대로 있습니다."
            youcan "앱을 다시 열어 보고, 그래도 안 되면 설정에서 서버와 다시 연결해 주세요.";
        ConnectionCode "connection_code" Bad
            "연결 코드가 다 들어오지 않았습니다"
            "아직 연결하지 않았습니다."
            youcan "서버 화면의 코드를 http부터 끝까지 복사해 주세요. 그래도 안 되면 서버를 먼저 업데이트해 주세요.";
        ConnectionRefused "connection_refused" Bad
            "서버가 이 컴퓨터를 받아 주지 않습니다"
            "연결 코드가 틀렸거나 시간이 지났거나, 서버에서 이 컴퓨터를 뺐습니다."
            youcan "서버 화면에서 새 코드를 만들어 넣어 주세요.";
        NotConnected "not_connected" Bad
            "서버에 연결하지 못했습니다"
            "아직 연결하지 않았습니다."
            youcan "코드를 다시 확인하거나 새 코드를 만들어 넣어 주세요.";
        EngineEnded "engine_ended" Bad
            "사진을 받는 프로그램이 갑자기 끝났습니다"
            "받은 것은 그대로 있습니다."
            youcan "계속을 누르면 멈춘 곳부터 이어서 합니다. 되풀이되면 앱을 다시 열어 주세요.";
        Problem "problem" Bad
            "확인이 필요합니다"
            "받은 것은 그대로 있고 멈춰 있습니다."
            youcan "인스타그램 화면을 확인한 뒤 계속을 눌러 주세요.";
    }
}

said! {
    /// Why something the owner asked for was not done. The names are the codes of the
    /// answers, and `Unknown` is for every other code.
    Refusal {
        Unknown "unknown" Bad
            "요청을 처리하지 못했습니다"
            "저장됐는지 확실하지 않습니다."
            youcan "새로 고친 뒤 다시 해 주세요.";
        Network "network" Warn
            "서버에 닿지 않습니다"
            "바꾼 내용이 저장됐는지 아직 알 수 없습니다."
            youcan "연결을 확인하고 다시 해 주세요.";
        RequestTimeout "request_timeout" Warn
            "서버의 답이 늦습니다"
            "저장됐는지 아직 알 수 없습니다."
            youcan "새로 고쳐 확인해 주세요.";
        ServiceUnavailable "service_unavailable" Warn
            "서버가 아직 준비 중입니다"
            "잠시 뒤에 다시 됩니다."
            youcan "조금 뒤에 다시 해 주세요.";
        InvalidCsrf "invalid_csrf" Warn
            "로그인이 끝났습니다" "저장하지 않았습니다." youcan "다시 로그인해 주세요.";
        Unauthorized "unauthorized" Warn
            "로그인이 끝났습니다" "저장하지 않았습니다." youcan "다시 로그인해 주세요.";
        InvalidRequest "invalid_request" Warn
            "입력한 내용을 받을 수 없습니다"
            "저장하지 않았습니다."
            youcan "입력한 내용을 확인해 주세요.";
        RequestBodyTooLarge "request_body_too_large" Warn
            "보낸 내용이 너무 큽니다" "저장하지 않았습니다." youcan "내용을 줄여 주세요.";
        Conflict "conflict" Warn
            "지금은 바꿀 수 없습니다"
            "저장하지 않았습니다."
            youcan "새로 고친 뒤 다시 해 주세요.";
        StateChanged "state_changed" Warn
            "그사이 다른 곳에서 바뀌었습니다"
            "덮어쓰지 않았습니다."
            youcan "새로 고친 뒤 다시 해 주세요.";
        NotFound "not_found" Warn
            "이 항목이 더는 없습니다"
            "바꾸지 않았습니다."
            youcan "새로 고친 뒤 다시 해 주세요.";
        UnfinishedJobs "unfinished_jobs" Warn
            "아직 끝나지 않은 일이 있습니다"
            "바꾸지 않았습니다."
            youcan "일이 끝나거나 취소한 뒤 다시 해 주세요.";
        ProfileChanged "profile_changed" Warn
            "그사이 다른 곳에서 바뀌었습니다"
            "덮어쓰지 않았습니다."
            youcan "지금 값을 확인하고 다시 해 주세요.";
        ProfileExists "profile_exists" Warn
            "이미 있는 이름입니다"
            "저장하지 않았습니다."
            youcan "목록에 없으면 보관함에서 다시 넣어 주세요.";
        ProfileBusy "profile_busy" Warn
            "지금 수집 중인 프로필입니다"
            "바꾸지 않았습니다."
            youcan "수집을 멈추거나 끝난 뒤 다시 해 주세요.";
        ProfileArchived "profile_archived" Warn
            "수집에서 뺀 프로필입니다"
            "저장하지 않았습니다."
            youcan "먼저 보관함에서 다시 넣어 주세요.";
        FolderTaken "folder_taken" Warn
            "다른 프로필이 쓰는 폴더입니다"
            "저장하지 않았습니다."
            youcan "다른 폴더 이름을 써 주세요.";
        FolderRetained "folder_retained" Warn
            "예전에 지운 프로필입니다"
            "저장하지 않았습니다."
            youcan "그때 쓰던 NAS 폴더 이름을 그대로 써 주세요.";
        AppNotConnected "app_not_connected" Warn
            "앱이 아직 서버와 연결되지 않았습니다"
            "저장하지 않았습니다."
            youcan "설정에서 서버를 연결해 주세요.";
        AppRefused "app_refused" Bad
            "서버가 이 앱을 받아 주지 않습니다"
            "저장하지 않았습니다."
            youcan "설정에서 서버와 다시 연결해 주세요.";
        ServerTooOld "server_too_old" Warn
            "서버가 이전 버전입니다"
            "이 버전의 서버에서는 앱으로 프로필을 관리할 수 없습니다."
            youcan "서버를 업데이트해 주세요.";
        TooManyStreams "too_many_streams" Warn
            "열어 둔 화면이 너무 많습니다"
            "잠시 뒤에 다시 연결합니다."
            youcan "쓰지 않는 탭을 닫아 주세요.";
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
        ListRead "list_read" Ok "받을 포스트 {count}개를 찾았습니다";
        NothingNew "nothing_new" Ok "새로 올라온 포스트가 없습니다";
        ListAgain "list_again" Ok "포스트 목록을 다시 여는 중";
        PostOpened "post_opened" Ok "포스트를 열었습니다";
        PostKnown "post_known" Ok "이미 받은 포스트라 넘어갔습니다";
        PostLater "post_later" Warn "포스트 하나를 나중에 다시 보기로 했습니다";
        PostUnread "post_unread" Warn "포스트 하나를 읽지 못해 나중에 다시 봅니다";
        PostSkipped "post_skipped" Warn "열 수 없는 포스트를 넘어갔습니다";
        PostOfOthers "post_of_others" Ok "다른 사람의 포스트라 넘어갔습니다";
        PhotoKnown "photo_known" Ok "{count}번째 사진은 이미 있어서 넘어갔습니다";
        PhotoKept "photo_kept" Ok "{count}번째 사진은 NAS에 이미 있습니다";
        PhotoSent "photo_sent" Ok "{count}번째 사진을 NAS로 보냈습니다";
        PhotoNoPerson "photo_no_person" Ok "{count}번째 사진은 사람이 없어 저장하지 않았습니다";
        Video "video" Ok "{count}번째는 영상이라 넘어갔습니다";
        ProfilePassed "profile_passed" Ok "꺼졌거나 뺀 프로필이라 다음 프로필로 넘어갔습니다";
        Rests "rests" Ok "계정을 지키려고 잠깐 쉬는 중";
        ServerAwaited "server_awaited" Warn "서버의 답을 기다리는 중";
        Woke "woke" Ok "잠자기에서 깨어나 이어서 하는 중";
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
    /// Why a trial of the line for doubtful photos ended before it had looked at them all.
    Trial {
        AppNotConnected "app_not_connected" Warn
            "앱이 아직 서버와 연결되지 않았습니다"
            "살펴볼 사진을 서버에서 받지 못했습니다."
            youcan "설정에서 서버를 연결해 주세요.";
        AppRefused "app_refused" Bad
            "서버가 이 앱을 받아 주지 않습니다"
            "살펴볼 사진을 서버에서 받지 못했습니다."
            youcan "설정에서 서버와 다시 연결해 주세요.";
        ServerTooOld "server_too_old" Warn
            "서버가 이전 버전입니다"
            "이 버전의 서버는 살펴볼 사진을 내주지 못합니다."
            youcan "서버를 업데이트한 뒤 다시 해 주세요.";
        ServerAway "server_away" Warn
            "서버에 닿지 않습니다"
            "살펴보기를 멈췄습니다. 지금까지 본 사진은 그대로 볼 수 있습니다."
            youcan "서버가 켜져 있는지 확인하고 다시 살펴봐 주세요.";
        StorageAway "storage_away" Warn
            "서버가 NAS에 닿지 못합니다"
            "살펴보기를 멈췄습니다. 지금까지 본 사진은 그대로 볼 수 있습니다."
            youcan "NAS가 켜져 있는지 확인하고 다시 살펴봐 주세요.";
        DetectorBroken "detector_broken" Bad
            "이 컴퓨터의 사람 확인이 작동하지 않습니다"
            "결과를 믿을 수 없어 살펴보기를 멈췄습니다."
            youcan "앱을 다시 열고 다시 살펴봐 주세요.";
        Failed "failed" Bad
            "살펴보기가 끝까지 가지 못했습니다"
            "저장된 사진과 설정은 그대로입니다."
            youcan "잠시 뒤에 다시 살펴봐 주세요.";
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

/// Why an app is given no work yet, by what the server answers and what the engine finds.
pub const CLAIM_WAITS: [(&str, Situation); 10] = [
    ("browser_busy", Situation::OtherComputer),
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

/// A problem in the list of the server. `{who}` is the profile and `{count}` the number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProblemWords {
    /// Fits in a column.
    pub label: &'static str,
    pub title: &'static str,
    pub text: &'static str,
}

pub fn problem(kind: ProblemKind) -> ProblemWords {
    let (label, title, text) = match kind {
        ProblemKind::FailedJob => (
            "수집 실패",
            "{who} 수집이 실패했습니다",
            "최근 7일에 {count}번. 다음 수집이 성공하면 사라집니다.",
        ),
        ProblemKind::FailedPhotos => (
            "사진 저장 실패",
            "{who} 사진을 저장하지 못했습니다",
            "최근 7일에 {count}장.",
        ),
        ProblemKind::Archive => (
            "NAS 확인 안 됨",
            "NAS 저장소를 확인할 수 없습니다",
            "{count}곳에 문제가 있습니다.",
        ),
        ProblemKind::DatabaseCertificate => (
            "DB 인증서 만료",
            "DB 인증서를 새로 바꿔야 합니다",
            "{count}일 남았습니다. 만료되면 DB에 연결하지 못해 수집과 저장, 백업이 멈출 수 있습니다.",
        ),
    };
    ProblemWords { label, title, text }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(name: &str, words: Words) {
        let said = [words.title, words.doing, words.you_can.unwrap_or("-")];
        for text in said {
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
        for each in Trial::ALL {
            check(each.name(), each.words());
            assert_eq!(Trial::named(each.name()), Some(*each));
        }
    }

    #[test]
    fn a_line_of_the_history_is_no_code() {
        for each in News::ALL {
            let text = each.line().text.replace("{count}", "");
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
