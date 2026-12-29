//! How fast is collected, in words: the app and the server tell the same.
use crate::{
    outcome::{Done, agreed},
    shared::{show::text, time::in_korea},
};
use muselens_terminal::Consent;
use serde_json::{Value, json};

pub(crate) const NAMES: [&str; 3] = ["slow", "normal", "fast"];

fn called(speed: &Value) -> String {
    let name = text(speed);
    match name.as_str() {
        "slow" => "보수 (slow)".into(),
        "normal" => "중간 (normal)".into(),
        "fast" => "공격적 (fast)".into(),
        _ => name,
    }
}
fn counted(speed: &Value) -> Option<String> {
    let counted = speed.get("counted").filter(|counted| counted.is_object())?;
    let since = in_korea(&counted["since"]).map_or("24시간 동안".to_owned(), |at| {
        format!("{at}부터 다시 세어")
    });
    Some(format!(
        "{since} 포스트 {}개, 목록 {}번을 셌습니다. 지금 받는 시간에는 {}개까지 엽니다.",
        counted["posts"], counted["lists"], counted["most_posts"]
    ))
}
/// Nothing begins anew by a slip.
pub(crate) fn agreed_anew(yes: Consent, speed: &Value) -> Done {
    let now = counted(speed).map_or(String::new(), |now| format!(" {now}"));
    agreed(
        yes,
        format!(
            "오늘 센 수를 0으로 돌립니다. 하루에 더 많이 열수록 인스타그램이 요청을 막기 쉽습니다. 한 시간 한도와, 요청이 막힌 뒤의 대기와 느려짐은 그대로입니다.{now}"
        ),
        json!({"counted": speed["counted"]}),
    )
}
pub(crate) fn told(speed: &Value) -> String {
    let offers = speed["offers"].as_array().into_iter().flatten();
    let mut lines: Vec<_> = offers
        .map(|offer| {
            let chosen = offer["speed"] == speed["speed"];
            format!(
                "{} {}: 포스트 100개에 약 {}분, 하루 최대 {}개",
                if chosen { "*" } else { " " },
                called(&offer["speed"]),
                offer["minutes_for_100_posts"],
                offer["posts_a_day"]
            )
        })
        .collect();
    lines.extend(counted(speed));
    for used in speed["used"].as_array().into_iter().flatten() {
        let part = |name: &str| {
            let part = &used[name];
            format!("포스트 {}, 목록 {}", part["posts"], part["lists"])
        };
        lines.push(format!(
            "인스타그램에서 연 것: 한 시간 {} / 24시간 {} / 가장 많던 한 시간 {}",
            part("last_hour"),
            part("last_24_hours"),
            part("busiest_hour")
        ));
    }
    if let Some(posts) = speed["lowered"]["posts_a_day"].as_i64() {
        let why = if speed["lowered"]["refused"] == true {
            "인스타그램이 요청을 막아"
        } else {
            "인스타그램이 느려져"
        };
        lines.push(format!("지금은 {why} 하루 최대 {posts}개로 줄여 받습니다."));
    }
    if let Some(from) = in_korea(&speed["posts_from"]) {
        lines.push(format!("다음 포스트는 {from}부터 엽니다."));
    }
    if let Some(until) = in_korea(&speed["hours"]["day_free_until"]) {
        lines.push(format!("{until}까지는 하루 한도 없이 받습니다. 요청이 막혔거나 느려진 동안에는 하루 한도를 지킵니다."));
    }
    lines.join("\n")
}
