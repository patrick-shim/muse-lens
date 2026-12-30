//! The parts of the server, what can be wrong with them, and what of it the owner is told.
use super::{Line, Situation, Tone};
use crate::base::reasons::{HealthPart, ProblemKind};

news! {
    /// How a part of the server does, as long as it has no problem of its own.
    Shape {
        ServerFine "server_fine" Ok "잘 돌고 있습니다";
        ServerRoom "server_room" Ok "잘 돌고 있습니다. 디스크가 {count}GB 남았습니다";
        DatabaseFine "database_fine" Ok "연결되어 있습니다";
        ArchiveFine "archive_fine" Ok "사진을 저장할 수 있습니다";
        ArchiveRests "archive_rests" Ok "점검하는 동안 저장을 쉽니다";
        ArchiveNew "archive_new" Warn "NAS를 아직 확인하지 않았습니다. 곧 확인합니다";
        ArchiveNone "archive_none" Warn "사진을 저장할 곳을 아직 정하지 않았습니다";
        ArchiveSilent "archive_silent" Bad "저장하는 프로그램이 응답하지 않습니다. 서버를 다시 켜 주세요";
        BackupDone "backup_done" Ok "DB를 백업해 두었습니다";
        BackupOpen "backup_open" Ok "DB를 백업해 두었습니다. 아직 잠그지 않았습니다. 잠그려면 서버 컴퓨터에서 muselens-ops recovery-key --show를 실행해 주세요";
        BackupFirst "backup_first" Ok "첫 백업을 기다립니다";
        BackupUnknown "backup_unknown" Warn "백업한 기록을 찾지 못했습니다";
        CaptionsDone "captions_done" Ok "기다리는 사진이 없습니다";
        CaptionsWork "captions_work" Ok "캡션을 쓰는 중이고 {count}장이 기다립니다";
        CaptionsIdle "captions_idle" Warn "{count}장이 기다리는데 새로 쓰는 캡션이 없습니다. 캡션 컴퓨터가 켜져 있는지, 앱의 캡션 화면에 쓰지 못한 사진이 있는지 살펴봐 주세요";
    }
}

pub fn part_name(part: HealthPart) -> &'static str {
    match part {
        HealthPart::Server => "서버",
        HealthPart::Database => "DB",
        HealthPart::Archive => "NAS",
        HealthPart::Backup => "백업",
        HealthPart::Captions => "캡션",
    }
}

/// Minutes that something may last before the owner is notified. What usually passes by itself
/// is only on the screen and in the log until then.
pub type Minutes = u32;
const AT_ONCE: Minutes = 0;
const LONG: Minutes = 30;

/// After how long the owner of this computer hears of a situation. Work that has stopped is
/// told at once; what is waited for only when it lasts. `None`: never.
pub fn told_after(situation: Situation) -> Option<Minutes> {
    match situation {
        Situation::ServerAway
        | Situation::ServerStarting
        | Situation::DatabaseAway
        | Situation::StorageAway => Some(LONG),
        other => (other.words().tone == Tone::Bad).then_some(AT_ONCE),
    }
}

/// A problem in the list of the server. `{who}` is the profile and `{count}` the number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProblemWords {
    /// Fits in a column.
    pub label: &'static str,
    pub title: &'static str,
    pub text: &'static str,
    pub tone: Tone,
    /// The part of the server that has it. `None`: it is one of a profile.
    pub part: Option<HealthPart>,
    /// After how long the owner is notified. `None`: never, as it goes away by itself or can wait.
    pub told_after: Option<Minutes>,
}

pub fn problem(kind: ProblemKind) -> ProblemWords {
    let words = |label, title, text| ProblemWords {
        label,
        title,
        text,
        tone: Tone::Warn,
        part: None,
        told_after: None,
    };
    let of = |part, tone, told: Minutes, words: ProblemWords| ProblemWords {
        tone,
        part: Some(part),
        told_after: Some(told),
        ..words
    };
    match kind {
        ProblemKind::FailedJob => words(
            "수집 실패",
            "{who} 수집이 실패했습니다",
            "최근 7일에 {count}번. 다음 수집이 성공하면 사라집니다.",
        ),
        ProblemKind::FailedPhotos => words(
            "사진 저장 실패",
            "{who} 사진을 저장하지 못했습니다",
            "최근 7일에 {count}장. 다음 수집 때 스스로 다시 받고, 저장되면 사라집니다. 계속 남으면 서버 기록에 이유가 있습니다.",
        ),
        ProblemKind::Archive => of(
            HealthPart::Archive,
            Tone::Bad,
            LONG,
            words(
                "NAS 확인 안 됨",
                "NAS 저장소를 확인할 수 없습니다",
                "{count}곳에 문제가 있습니다.",
            ),
        ),
        ProblemKind::DatabaseCertificate => of(
            HealthPart::Database,
            Tone::Warn,
            AT_ONCE,
            words(
                "DB 인증서 {count}일 남음",
                "DB 인증서를 새로 바꿔야 합니다",
                "{count}일 남았습니다. 만료되면 DB에 연결하지 못해 수집과 저장, 백업이 멈출 수 있습니다.",
            ),
        ),
        ProblemKind::DatabaseCertificateEnded => of(
            HealthPart::Database,
            Tone::Bad,
            AT_ONCE,
            words(
                "DB 인증서 만료",
                "DB 인증서가 만료되었습니다",
                "DB에 연결하지 못해 수집과 저장, 백업이 멈출 수 있습니다. 인증서를 새로 바꾸면 사라집니다.",
            ),
        ),
        ProblemKind::DatabaseFull => of(
            HealthPart::Database,
            Tone::Bad,
            AT_ONCE,
            words(
                "DB 디스크 가득 참",
                "DB가 있는 컴퓨터의 디스크가 가득 찼습니다",
                "사진을 잃지 않도록 저장을 멈추고 기다립니다. 그 컴퓨터에서 쓰지 않는 파일을 지우면 스스로 이어서 합니다. DB의 파일은 지우지 마세요. 그래도 그대로면 PostgreSQL이 켜져 있는지 확인해 주세요.",
            ),
        ),
        ProblemKind::DatabaseReadOnly => of(
            HealthPart::Database,
            Tone::Bad,
            AT_ONCE,
            words(
                "DB가 읽기만 됨",
                "DB가 새 기록을 받지 않습니다",
                "사진을 잃지 않도록 저장을 멈추고 기다립니다. DB가 복구 중이면 끝난 뒤 스스로 이어서 합니다. 오래 그대로면 DB가 읽기 전용으로 바뀌었는지 확인해 주세요.",
            ),
        ),
        ProblemKind::RecordsBroken => records_broken(),
        ProblemKind::DatabaseUnsafe => database_unsafe(),
        ProblemKind::BackupUnproven => backup_unproven(),
        ProblemKind::ArchiveOfAnother => archive_of_another(),
        ProblemKind::KeptNames => words(
            "이름을 못 바꾼 사진",
            "이름을 바꾸지 못한 사진이 있습니다",
            "{count}장. 다른 프로그램이 쓰는 중이거나 권한이 없어 옛 이름 그대로 두었습니다. 사진은 포스트에 연결되어 있고, 이름은 스스로 다시 바꿔 봅니다.",
        ),
        ProblemKind::BackupOverdue => of(
            HealthPart::Backup,
            Tone::Warn,
            AT_ONCE,
            words(
                "DB 백업이 늦음",
                "DB 백업이 이틀 넘게 없습니다",
                "사진과 DB는 그대로이고 수집도 계속됩니다. 서버의 백업 작업과 백업을 두는 디스크를 확인해 주세요. 백업이 되면 사라집니다.",
            ),
        ),
        ProblemKind::BackupCopyOverdue => of(
            HealthPart::Backup,
            Tone::Warn,
            AT_ONCE,
            words(
                "DB 백업의 복사본이 늦음",
                "DB 백업을 두 번째 자리에 복사하지 못하고 있습니다",
                "서버에 있는 백업은 그대로입니다. NAS가 켜져 있고 서버에 연결되어 있는지, 빈 자리가 있는지 확인해 주세요. 다음 백업 때 밀린 것까지 다시 복사하고, 되면 사라집니다.",
            ),
        ),
        ProblemKind::ServerDiskFull => of(
            HealthPart::Server,
            Tone::Bad,
            AT_ONCE,
            words(
                "서버 디스크 부족",
                "서버의 디스크가 거의 찼습니다",
                "{count}GB 남았습니다. 다 차면 새 사진을 받지 못하고 백업이 멈춥니다. 서버에서 쓰지 않는 파일을 지우면 사라집니다.",
            ),
        ),
        ProblemKind::ArchiveFull => of(
            HealthPart::Archive,
            Tone::Warn,
            AT_ONCE,
            words(
                "NAS 공간 부족",
                "NAS가 거의 찼습니다",
                "{count}GB 남았습니다. 다 차면 새 사진은 서버에서 기다리고, NAS에 공간이 생기면 스스로 이어서 저장합니다. 이미 저장한 사진은 그대로입니다.",
            ),
        ),
        ProblemKind::ArchiveSlow => of(
            HealthPart::Archive,
            Tone::Warn,
            LONG,
            words(
                "NAS가 느림",
                "NAS가 평소보다 많이 느립니다",
                "사진 한 장을 저장하는 데 {count}초쯤 걸립니다. 사진은 차례로 모두 저장됩니다. NAS가 백업이나 디스크 점검, 큰 파일 복사를 하는 중이면 끝난 뒤 빨라집니다. 오래 그대로면 NAS의 관리 화면에서 디스크에 문제가 없는지 봐 주세요.",
            ),
        ),
        ProblemKind::WorkStuck => of(
            HealthPart::Archive,
            Tone::Bad,
            AT_ONCE,
            words(
                "사진 저장이 멈춤",
                "사진이 NAS에 저장되지 않고 기다립니다",
                "{count}장이 한 시간 넘게 기다립니다. 사진은 서버에 있어 없어지지 않습니다. NAS에 남은 공간이 있는지 먼저 봐 주세요. 공간이 있는데도 계속되면 서버를 다시 켜 주세요.",
            ),
        ),
        ProblemKind::SkippedPosts => words(
            "건너뛴 포스트가 많음",
            "건너뛴 포스트가 갑자기 늘었습니다",
            "최근 24시간에 {count}개. 인스타그램 화면이 바뀌었거나 연결이 나쁠 수 있습니다. 대부분은 다음 수집 때 스스로 다시 열고, 나머지는 프로필 화면에서 그 프로필을 열고 다시 받을 수 있습니다.",
        ),
        ProblemKind::SmallPhotos => words(
            "작은 사진",
            "받은 사진이 평소보다 작습니다",
            "최근 24시간에 받은 사진 가운데 {count}장이 평소보다 작습니다. 인스타그램이 작은 파일을 주고 있을 수 있습니다. 사진은 안전하게 저장되어 있고, 큰 파일은 나중에 다시 받을 수 있습니다.",
        ),
        ProblemKind::DamagedPhotos => of(
            HealthPart::Archive,
            Tone::Warn,
            AT_ONCE,
            words(
                "깨진 사진",
                "{who} 사진이 NAS에서 깨졌습니다",
                "{count}장이 열리지 않습니다. 백업에 있으면 그 파일로 바꿔 주세요. 없으면 깨진 파일을 지워 주세요. 다음 수집 때 다시 받습니다. 서버가 스스로 지우거나 덮어쓰지는 않습니다.",
            ),
        ),
        ProblemKind::ArchiveCheckFailed => of(
            HealthPart::Archive,
            Tone::Warn,
            AT_ONCE,
            words(
                "NAS 확인 실패",
                "NAS 확인을 끝내지 못하고 있습니다",
                "이어서 {count}번 실패했습니다. 사진과 기록은 그대로이고 수집도 계속됩니다. NAS가 켜져 있고 서버에 연결되어 있는지 본 뒤, 사진 정리의 'NAS 확인'에서 지금 확인을 눌러 주세요. 한 번 끝나면 사라집니다.",
            ),
        ),
        ProblemKind::ChosenLate => chosen_late(),
        ProblemKind::MissingFiles => of(
            HealthPart::Archive,
            Tone::Warn,
            AT_ONCE,
            words(
                "사라진 사진",
                "NAS에서 사진이 많이 사라졌습니다",
                "파일 {count}개가 제자리에 없습니다. 직접 지웠는지 사진 정리의 'NAS 확인'에서 알려 주세요. 답할 때까지 기록은 그대로 둡니다.",
            ),
        ),
        ProblemKind::DamagedFiles => of(
            HealthPart::Archive,
            Tone::Warn,
            AT_ONCE,
            words(
                "깨진 사진",
                "NAS에 깨진 사진이 있습니다",
                "파일 {count}개의 내용이 저장했을 때와 다릅니다. 어느 파일인지는 사진 정리의 'NAS 확인'에 있습니다. 백업에 있으면 그 파일로 바꿔 주세요.",
            ),
        ),
    }
}

const fn records_broken() -> ProblemWords {
    ProblemWords {
        label: "맞지 않는 기록",
        title: "DB의 기록이 서로 맞지 않습니다",
        text: "{count}건. 사진은 NAS에 그대로 있고, 서버가 스스로 고치거나 지우지는 않습니다. 어느 기록인지는 서버에서 muselens server database verify로 볼 수 있습니다. 맞으면 사라집니다.",
        tone: Tone::Warn,
        part: Some(HealthPart::Database),
        told_after: Some(AT_ONCE),
    }
}
const fn database_unsafe() -> ProblemWords {
    ProblemWords {
        label: "DB가 정전에 약함",
        title: "DB가 디스크에 다 쓰기 전에 저장했다고 답합니다",
        text: "정전이 되면 방금 저장한 기록을 잃거나 DB가 깨질 수 있습니다. PostgreSQL의 fsync, full_page_writes, synchronous_commit을 모두 on으로 되돌리면 사라집니다.",
        tone: Tone::Warn,
        part: Some(HealthPart::Database),
        told_after: Some(AT_ONCE),
    }
}
const fn backup_unproven() -> ProblemWords {
    ProblemWords {
        label: "되살려 보지 못한 백업",
        title: "백업을 시험 삼아 되살리지 못했습니다",
        text: "쓰는 DB와 사진은 그대로입니다. 서버 컴퓨터에서 muselens-ops backup --rehearse를 실행하면 까닭을 알 수 있습니다. 한 번 되살아나면 사라집니다.",
        tone: Tone::Warn,
        part: Some(HealthPart::Backup),
        told_after: Some(AT_ONCE),
    }
}
const fn archive_of_another() -> ProblemWords {
    ProblemWords {
        label: "다른 서버가 쓰는 NAS",
        title: "이 NAS에는 다른 서버가 저장하고 있습니다",
        text: "사진이 어긋나지 않도록 이 서버는 저장을 멈췄습니다. 되살리기 전의 옛 서버라면 끄세요. 이 서버가 맞으면 서버 컴퓨터에서 muselens-ops archive-owner --take를 실행하세요.",
        tone: Tone::Bad,
        part: Some(HealthPart::Archive),
        told_after: Some(AT_ONCE),
    }
}
const fn chosen_late() -> ProblemWords {
    ProblemWords {
        label: "늦은 선택 수집",
        title: "골라 둔 프로필을 며칠째 받지 못했습니다",
        text: "{count}개 프로필이 예정일을 3일 넘겼습니다. 맡은 컴퓨터의 앱을 켜면 바로 받습니다. 켤 수 없으면 다른 컴퓨터에서 맡거나 전체 수집을 시작해 주세요.",
        part: Some(HealthPart::Server),
        tone: Tone::Warn,
        told_after: Some(AT_ONCE),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_stays_or_needs_the_owner_is_told() {
        for each in Situation::ALL {
            let told = told_after(*each);
            // Whoever is called has to find something to do.
            assert!(
                told.is_none() || each.words().you_can.is_some(),
                "{}",
                each.name()
            );
        }
        for calm in [
            Situation::Rest,
            Situation::TooManyRequests,
            Situation::NetworkAway,
            Situation::EngineAgain,
            Situation::EngineSilent,
            Situation::PageAgain,
            Situation::Updating,
        ] {
            assert_eq!(told_after(calm), None, "{}", calm.name());
        }
        assert_eq!(told_after(Situation::SignIn), Some(AT_ONCE));
        assert_eq!(told_after(Situation::DatabaseAway), Some(LONG));
        assert_eq!(problem(ProblemKind::Archive).told_after, Some(LONG));
        assert_eq!(problem(ProblemKind::SkippedPosts).told_after, None);
    }
}
