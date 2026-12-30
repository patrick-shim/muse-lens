//! In which hours is collected, as it is asked and told: the same for the app and the server.
use crate::shared::time::{shown, written, zone_of};
use serde_json::{Value, json};

#[derive(clap::Args)]
pub(crate) struct HoursChange {
    /// 받는 시간. 예: 10-13,17-22 또는 9:30-12
    #[arg(long, value_delimiter = ',', value_parser = window)]
    pub windows: Vec<Value>,
    /// 받는 시간을 지키기
    #[arg(long, conflicts_with = "off")]
    pub on: bool,
    /// 시간과 상관없이 받기
    #[arg(long)]
    pub off: bool,
    /// 이때까지만 쉬지 않고 받기, 최대 2주. 이 컴퓨터의 시간으로 적습니다. 예: "2026-01-31 13:00"
    #[arg(long, value_parser = written, conflicts_with_all = ["once", "keep"])]
    pub free_until: Option<i64>,
    /// 다음 받는 시간까지, 이번 한 번만 쉬지 않고 받기
    #[arg(long, conflicts_with = "keep")]
    pub once: bool,
    /// 쉬지 않고 받던 것을 끝내고 다시 시간을 지키기
    #[arg(long)]
    pub keep: bool,
}
/// `10-13` or `9:30-12:00` as minutes of the day.
fn window(text: &str) -> Result<Value, String> {
    let minutes = |text: &str| {
        let (hour, minute) = text.split_once(':').unwrap_or((text, "0"));
        let (hour, minute): (i64, i64) = (hour.parse().ok()?, minute.parse().ok()?);
        ((0..=24).contains(&hour) && (0..60).contains(&minute)).then_some(hour * 60 + minute)
    };
    match text
        .split_once('-')
        .and_then(|(from, to)| Some((minutes(from)?, minutes(to)?)))
        .filter(|(from, to)| *from.max(to) <= 1440)
    {
        Some((from, to)) if from < to => Ok(json!({"from": from, "to": to})),
        Some((from, to)) if from > to => {
            Err("자정을 넘기는 시간은 0-2,22-24처럼 둘로 나누어 적으세요.".into())
        }
        Some(_) => Err("시작과 끝이 같습니다. 온종일이면 0-24로 적으세요.".into()),
        None => Err("10-13처럼 적으세요.".into()),
    }
}

/// In the order of the day, however they were written.
pub(crate) fn in_order(mut windows: Vec<Value>) -> Value {
    windows.sort_by_key(|window| window["from"].as_i64());
    json!(windows)
}

/// The hours may be over before the collection goes on, when a limit lasts longer.
fn goes_on(opens: &str, opens_at: &Value, run: &Value) -> String {
    let opened = opens_at
        .as_str()
        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
        .map_or(0, |at| at.timestamp_millis());
    let later = run["until"]
        .as_i64()
        .filter(|until| run["state"] == "waiting" && *until >= opened + 5 * 60_000)
        .and_then(chrono::DateTime::from_timestamp_millis)
        .and_then(|until| shown(&json!(until.to_rfc3339())));
    match later {
        None => format!("지금은 쉬는 시간입니다. {opens}에 이어서 받습니다."),
        Some(until) => format!(
            "지금은 쉬는 시간이고 {opens}에 끝납니다. 지금 하는 수집은 {until}에 이어집니다. {}",
            crate::shared::show::situation(&run["situation"]).unwrap_or_default()
        )
        .trim_end()
        .to_owned(),
    }
}

/// `run` is what the app does now. The server knows nothing of it.
pub(crate) fn told(hours: &Value, run: &Value) -> String {
    let clock = |minutes: &Value| {
        let minutes = minutes.as_i64().unwrap_or(0);
        format!("{}:{:02}", minutes / 60, minutes % 60)
    };
    let windows = hours["windows"].as_array().into_iter().flatten();
    let windows: Vec<_> = windows
        .map(|w| format!("{}~{}", clock(&w["from"]), clock(&w["to"])))
        .collect();
    let mut lines = vec![match hours["on"] == true {
        true => format!(
            "받는 시간: {} ({})",
            windows.join(", "),
            zone_of(&hours["zone"])
        ),
        false => "시간과 상관없이 받습니다.".into(),
    }];
    if let Some(until) = shown(&hours["free_until"]) {
        lines.push(format!("{until}까지는 쉬지 않고 받습니다."));
    }
    if let Some(opens) = shown(&hours["opens_at"]) {
        lines.push(goes_on(&opens, &hours["opens_at"], run));
    }
    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_later_end_is_told_with_its_reason() {
        let opens = json!("2026-12-28T17:00:00+09:00");
        let told = |run: Value| goes_on("12월 28일 17:00", &opens, &run);
        let at = |text: &str| {
            let time = chrono::DateTime::parse_from_rfc3339(text).unwrap();
            time.timestamp_millis()
        };
        let plain = "지금은 쉬는 시간입니다. 12월 28일 17:00에 이어서 받습니다.";
        let same = at("2026-12-28T17:00:10+09:00");
        assert_eq!(told(json!({"state":"waiting","until":same})), plain);
        assert_eq!(told(json!({"state":"idle"})), plain);
        let later = at("2026-12-28T20:43:10+09:00");
        let words = told(json!({"state":"waiting","until":later,"situation":"pace_day_lowered"}));
        assert!(words.contains("12월 28일 20:43에 이어집니다. 하루에 받을 양을 다 받아 앱이"));
    }

    #[test]
    fn hours_that_cannot_be_are_told_with_the_way_to_write_them() {
        assert_eq!(window("9:30-12").unwrap(), json!({"from": 570, "to": 720}));
        assert!(window("22-2").unwrap_err().contains("0-2,22-24"));
        assert!(window("10-10").unwrap_err().contains("0-24"));
        assert!(window("25-26").unwrap_err().contains("10-13"));
    }
}
