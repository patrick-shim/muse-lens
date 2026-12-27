//! What an owner is told when work waits, stops or is refused: what happened, what the
//! program does about it and what the owner can do. This is the only place for these
//! words. `scrapper-contract-gen` writes them for the screens; the command line reads them
//! here. A name is stable, so logs and answers carry the name and never the words.
use crate::contracts::web::{PaceReason, WaitReason};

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

/// Why the shared pace makes a computer wait.
pub fn pace_wait(reason: PaceReason) -> Situation {
    match reason {
        PaceReason::Limit => Situation::Pace,
        PaceReason::Rest => Situation::Rest,
        PaceReason::SlowDown => Situation::TooManyRequests,
        PaceReason::Stopped => Situation::GaveUp,
    }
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
    }

    #[test]
    fn a_time_is_promised_only_when_it_is_known() {
        let open = waiting(WaitReason::RateLimited, false);
        assert!(!open.label.contains(WHEN));
        assert!(!open.situation.words().doing.contains(WHEN));
        assert!(waiting(WaitReason::RateLimited, true).label.contains(WHEN));
    }
}
