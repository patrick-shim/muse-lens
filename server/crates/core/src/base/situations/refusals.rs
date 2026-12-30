//! Why something that the owner asked for was not done.
use super::{Tone, Words};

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
        DatabaseAway "database_unavailable" Bad
            "서버가 DB에 닿지 않습니다"
            "저장됐는지 아직 알 수 없습니다. 서버가 계속 다시 연결해 봅니다."
            youcan "DB가 있는 컴퓨터가 켜져 있고 디스크에 공간이 남았는지 확인해 주세요.";
        InvalidCsrf "invalid_csrf" Warn
            "로그인이 끝났습니다" "저장하지 않았습니다." youcan "다시 로그인해 주세요.";
        Unauthorized "unauthorized" Warn
            "로그인이 끝났습니다" "저장하지 않았습니다." youcan "다시 로그인해 주세요.";
        WrongPassword "wrong_password" Warn
            "지금 비밀번호가 맞지 않습니다" "바꾸지 않았습니다." youcan "다시 입력해 주세요.";
        PasswordTooSimple "password_too_simple" Warn
            "새 비밀번호로 쓸 수 없습니다"
            "바꾸지 않았습니다."
            youcan "앞뒤에 빈칸이 없이 14자 이상으로 정해 주세요.";
        TooManyAttempts "too_many_attempts" Warn
            "비밀번호를 너무 여러 번 틀렸습니다" "바꾸지 않았습니다." youcan "15분쯤 뒤에 다시 해 주세요.";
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
            youcan "목록에 없으면 뺀 프로필에서 다시 넣어 주세요.";
        ProfileBusy "profile_busy" Warn
            "지금 수집 중인 프로필입니다"
            "바꾸지 않았습니다."
            youcan "수집을 멈추거나 끝난 뒤 다시 해 주세요.";
        CaptionChanged "caption_changed" Warn
            "그사이 캡션이 바뀌었습니다"
            "덮어쓰지 않았습니다."
            youcan "지금 캡션을 확인하고 다시 해 주세요.";
        ConnectionRequestEnded "connection_request_ended" Warn
            "이 연결 요청은 이미 끝났습니다"
            "그 컴퓨터는 연결하지 않았습니다."
            youcan "그 컴퓨터의 앱에서 연결을 다시 눌러 주세요.";
        ComputerNameTaken "computer_name_taken" Warn
            "다른 컴퓨터가 이미 쓰는 이름입니다"
            "이름을 바꾸지 않았습니다. 연결을 끊은 컴퓨터의 이름도 그 기록에 남아 있습니다."
            youcan "다른 이름을 적어 주세요.";
        ComputerAway "computer_away" Warn
            "그 컴퓨터의 앱이 지금 답하지 않습니다"
            "아무것도 시키지 않았습니다. 앱이 꺼져 있거나 컴퓨터가 잠들었거나, 앱이 이전 버전입니다."
            youcan "그 컴퓨터에서 앱을 켠 뒤 1분쯤 뒤에 다시 해 주세요.";
        OrderNotNow "order_not_now" Warn
            "그 컴퓨터는 지금 그 일을 할 것이 없습니다"
            "아무것도 시키지 않았습니다. 그사이 멈췄거나, 다시 시작했거나, 이미 바뀌었습니다."
            youcan "지금 상태를 보고 다시 골라 주세요.";
        SetsFull "sets_full" Warn
            "그 컴퓨터에 묶음을 옮길 빈 자리가 모자랍니다"
            "아무것도 바꾸지 않았습니다. 묶음은 한 대에 3개까지입니다."
            youcan "그 컴퓨터의 묶음을 비우거나 다른 컴퓨터를 골라 주세요.";
        SetChanged "set_changed" Warn
            "그사이 이 묶음이 다른 곳에서 바뀌었습니다"
            "덮어쓰지 않았습니다."
            youcan "지금 묶음을 확인하고 다시 바꿔 주세요.";
        ComputerThere "computer_there" Warn
            "그 컴퓨터의 앱이 방금까지 켜져 있었습니다"
            "묶음은 그대로 두었습니다."
            youcan "그 컴퓨터에서 바꾸거나, 앱을 끄고 10분 뒤에 다시 해 주세요.";
        PhotoUnreadable "photo_unreadable" Warn
            "이 사진은 그림으로 보여 줄 수 없습니다"
            "사진 파일은 그대로 있습니다."
            youcan "원본을 내려받아 확인해 주세요.";
        PhotoChanged "photo_changed" Warn
            "NAS의 사진이 기록과 다릅니다"
            "바뀐 파일은 보여 주지 않습니다."
            youcan "다음 확인 때 서버가 기록을 NAS에 맞춥니다.";
        PhotosAway "photos_unavailable" Warn
            "지금은 NAS에서 사진을 읽을 수 없습니다"
            "사진과 기록은 그대로 있습니다."
            youcan "NAS가 켜져 있고 서버에 연결돼 있는지 확인한 뒤 다시 해 주세요.";
        CopiesChanged "copies_changed" Warn
            "그사이 이 사진의 파일이 바뀌었습니다"
            "아무것도 옮기지 않았습니다."
            youcan "목록을 다시 보고 골라 주세요.";
        AnotherQuestion "another_question" Warn
            "그사이 사라진 사진의 목록이 바뀌었습니다"
            "아직 아무것도 바꾸지 않았습니다."
            youcan "새 목록을 보고 다시 답해 주세요.";
        LastPlace "last_place" Warn
            "NAS에 남을 다른 파일을 확인하지 못했습니다"
            "아무것도 옮기지 않았습니다."
            youcan "마지막 한 장이면 사진을 열어 휴지통으로 옮겨 주세요.";
        FileMissing "file_missing" Warn
            "파일이 기록된 자리에 없습니다"
            "옮기지 않았습니다."
            youcan "다음 확인 때 서버가 기록을 NAS에 맞춥니다.";
        OtherBytes "other_bytes" Warn
            "파일의 내용이 기록과 다릅니다"
            "바뀐 파일은 옮기지 않고 그대로 두었습니다."
            youcan "다음 확인 때 서버가 기록을 NAS에 맞춥니다.";
        FileUnreadable "unreadable" Warn
            "NAS에서 파일을 읽지 못했습니다"
            "파일은 그대로 있습니다."
            youcan "파일의 권한을 확인하고 다시 해 주세요.";
        FileInUse "file_in_use" Warn
            "다른 프로그램이 파일을 쓰고 있습니다"
            "파일은 그대로 있습니다."
            youcan "잠시 뒤 다시 해 주세요.";
        NameTaken "name_taken" Warn
            "같은 이름의 다른 파일이 있습니다"
            "파일은 그대로 있습니다."
            youcan "다시 하면 다른 이름으로 해 봅니다.";
        LastCopy "last_copy" Warn
            "NAS에서 남을 파일을 찾지 못했습니다"
            "마지막 한 장이 될 수 있어 옮기지 않았습니다."
            youcan "남길 파일이 NAS에 있는지 확인해 주세요.";
        MoveNotAllowed "not_allowed" Warn
            "NAS가 이 파일을 옮기지 못하게 합니다"
            "파일은 그대로 있습니다."
            youcan "파일의 소유자와 권한을 확인해 주세요.";
        PlaceChanged "place_changed" Warn
            "그사이 파일의 자리가 바뀌었습니다"
            "옮기지 않았습니다."
            youcan "목록을 다시 보고 골라 주세요.";
        PhotoNotDropped "photo_not_dropped" Warn
            "지금은 받을 수 없는 사진입니다"
            "이미 받았거나, 날짜가 수집 범위를 벗어난 사진입니다."
            youcan "수집할 날짜를 확인해 주세요.";
        ProfileArchived "profile_archived" Warn
            "수집에서 뺀 프로필입니다"
            "저장하지 않았습니다."
            youcan "먼저 뺀 프로필에서 다시 넣어 주세요.";
        FolderTaken "folder_taken" Warn
            "다른 프로필이 쓰는 폴더입니다"
            "저장하지 않았습니다."
            youcan "다른 폴더 이름을 써 주세요.";
        FolderNameLong "folder_name_long" Warn
            "폴더 이름이 너무 깁니다"
            "저장하지 않았습니다. 암호화한 NAS 폴더에는 한글 47자, 영문 143자까지만 들어갑니다."
            youcan "더 짧은 폴더 이름을 써 주세요.";
        FolderRetained "folder_retained" Warn
            "예전에 지운 프로필입니다"
            "저장하지 않았습니다."
            youcan "그때 쓰던 NAS 폴더 이름을 그대로 써 주세요.";
        AppNotConnected "app_not_connected" Warn
            "앱이 아직 서버와 연결되지 않았습니다"
            "저장하지 않았습니다."
            youcan "설정에서 서버를 연결해 주세요.";
        EngineSilent "engine_silent" Warn
            "앱에 문제가 생겨 서버에 묻지 못했습니다"
            "서버가 멈췄다는 뜻은 아닙니다. 바꾼 것이 저장되지 않았을 수 있습니다."
            youcan "다시 시도해 주세요. 계속되면 앱을 다시 시작해 주세요.";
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
