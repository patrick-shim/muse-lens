//! Why a look at the photos with another setting ended early.
use super::{Tone, Words};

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
