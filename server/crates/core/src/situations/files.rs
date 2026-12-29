//! What the app tells when a file that it keeps for itself could not be read as it started.
use super::{Tone, Words};

said! {
    /// Which file it was, and whether the one before it (`_before`) or nothing (`_lost`) was
    /// left to start from.
    Unread {
        SettingsBefore "settings_before" Warn
            "앱의 설정 파일을 읽지 못했습니다"
            "바로 전에 저장한 설정으로 시작했습니다. 서버에 연결되면 서버에 있는 설정에 맞춥니다."
            youcan "마지막에 바꾼 설정이 그대로인지 설정 화면에서 확인해 주세요.";
        SettingsLost "settings_lost" Warn
            "앱의 설정 파일을 읽지 못했습니다"
            "기본 설정으로 시작했습니다. 서버에 연결되면 서버에 있는 설정을 다시 가져옵니다."
            youcan "연결한 뒤에도 예전과 다르면 설정 화면에서 다시 골라 주세요.";
        WorkBefore "work_before" Warn
            "하던 일을 적어 둔 파일을 읽지 못했습니다"
            "바로 전에 적어 둔 내용으로 시작했습니다. 받은 사진은 그대로입니다."
            youcan "멈춰 둔 수집이 다시 이어지거나 하던 수집이 멈춰 있지 않은지 수집 화면에서 확인해 주세요.";
        WorkLost "work_lost" Warn
            "하던 일을 적어 둔 파일을 읽지 못했습니다"
            "하던 수집이 있었는지 몰라서 저절로 이어 가지 않습니다. 받은 사진은 그대로입니다."
            youcan "하던 수집이 있었다면 수집 화면에서 다시 시작해 주세요. 멈춘 곳부터 이어집니다.";
        CountsBefore "counts_before" Warn
            "진행 상황을 적어 둔 파일을 읽지 못했습니다"
            "바로 전에 적어 둔 숫자로 시작했습니다. 받은 사진과 수집에는 영향이 없습니다."
            youcan "수집 화면의 장 수가 조금 다를 수 있습니다. 따로 하실 일은 없습니다.";
        CountsLost "counts_lost" Warn
            "진행 상황을 적어 둔 파일을 읽지 못했습니다"
            "수집 화면의 장 수와 걸린 시간을 처음부터 다시 셉니다. 받은 사진과 수집에는 영향이 없습니다."
            youcan "따로 하실 일은 없습니다.";
    }
}
