//! Why a photo has no caption, although a computer looked at it.
use super::{Line, Tone};

news! {
    /// By the names that the programs which write captions give.
    Unwritten {
        Long "format_long" Warn "글이 너무 깁니다";
        Tokens "format_tokens" Warn "글이 너무 깁니다";
        Cut "format_length_limit" Warn "글이 너무 길어 중간에 끊겼습니다";
        Short "format_short" Warn "글이 너무 짧습니다";
        Repeat "format_repeat" Warn "같은 문장을 되풀이합니다";
        Charset "format_charset" Warn "영어가 아닌 글자가 섞였습니다";
        Empty "format_empty" Warn "모델이 글을 쓰지 않았습니다";
        Format "format" Warn "글이 캡션의 형식에 맞지 않습니다";
        Unavailable "unavailable" Warn "NAS에서 사진 파일을 읽지 못했습니다";
        Analysis "analysis_error" Warn "사진에 사람이 있는지 확인하지 못했습니다";
        Model "model" Warn "캡션 컴퓨터가 답을 끝내지 못했습니다";
        Inference "inference" Warn "캡션 컴퓨터가 답을 끝내지 못했습니다";
        Incompatible "incompatible" Warn "캡션 컴퓨터의 답을 읽지 못했습니다";
        NotSent "not_sent" Warn "캡션 컴퓨터에 사진을 보내지 못했습니다";
        NotFetched "not_fetched" Warn "서버에서 사진을 가져오다가 연결이 끊겼습니다";
        Late "late" Warn "사진을 가져오는 데 너무 오래 걸립니다";
        Unconfirmed "unconfirmed" Warn "서버가 캡션을 저장하지 못했습니다";
        NoPerson "no_person" Ok "사진에 사람이 보이지 않아 저절로 쓰지 않습니다";
        Waiting "waiting" Ok "캡션 차례를 기다립니다";
        NotReady "not_ready" Warn "사진 파일의 확인이 아직 끝나지 않았습니다";
        Unknown "unknown" Warn "캡션을 쓰지 못했습니다";
    }
}

/// The words for the name of a reason. A newer app may know more of them.
pub fn unwritten(reason: &str) -> &'static str {
    let named = |name: &str| Unwritten::ALL.iter().find(|each| each.name() == name);
    let known = named(reason).or_else(|| reason.starts_with("format").then(|| named("format"))?);
    known.unwrap_or(&Unwritten::Unknown).line().text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reason_of_a_newer_app_has_words_too() {
        assert_eq!(unwritten("format_short"), "글이 너무 짧습니다");
        assert_eq!(unwritten("format_rhyme"), Unwritten::Format.line().text);
        assert_eq!(unwritten("tired"), Unwritten::Unknown.line().text);
    }
}
