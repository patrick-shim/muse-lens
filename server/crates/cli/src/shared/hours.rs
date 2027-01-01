//! In which hours is collected, as it is asked and told: the same for the app and the server.
use crate::shared::time::{shown, written, zone_of};
use muselens_core::base::hours::{BEGINS_WITHIN, BY_DAY, Window};
use muselens_language::say;
use serde_json::{Value, json};

#[derive(clap::Args)]
pub(crate) struct HoursChange {
    /// Collecting hours between 9 and 22 o'clock, for example 10-13,17-22 or 9:30-12
    #[arg(long, value_delimiter = ',', value_parser = window)]
    pub windows: Vec<Value>,
    /// Keep to the collecting hours
    #[arg(long, conflicts_with = "off")]
    pub on: bool,
    /// Collect the whole day, from 9 to 22 o'clock
    #[arg(long)]
    pub off: bool,
    /// Set the collecting hours aside until then, two weeks at most, and collect from 9 to 22
    /// o'clock. In the time of this computer, for example "2026-01-31 13:00"
    #[arg(long, value_parser = written, conflicts_with_all = ["once", "keep"])]
    pub free_until: Option<i64>,
    /// Skip this rest until the next collecting hours, only this time. Nothing is collected from
    /// 22 to 9 o'clock
    #[arg(long, conflicts_with = "keep")]
    pub once: bool,
    /// Keep to the collecting hours again that were set aside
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
        Some((from, to)) if from == to => Err(say!(
            "The beginning and the end are the same. Write 9-22 for the whole day."
        )
        .into()),
        // The server would leave out the night. Here it is said.
        Some((from, to)) if from > to || !(Window { from, to }).is_by_day() => Err(say!(
            "Nothing is collected from 22 to 9 o'clock. Write hours between 9 and 22, like 10-13."
        )
        .into()),
        Some((from, to)) => Ok(json!({"from": from, "to": to})),
        None => Err(say!("Write them like 10-13.").into()),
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
        None => say!("It rests now. Collecting continues at {opens}.", opens),
        Some(until) => say!(
            "It rests now, until {opens}. The current collection continues at {until}. {why}",
            opens,
            until,
            why = crate::shared::show::situation(&run["situation"]).unwrap_or_default()
        )
        .trim_end()
        .to_owned(),
    }
}

/// `run` is what the app does now. The server knows nothing of it, and tells of all computers.
pub(crate) fn told(hours: &Value, run: &Value) -> String {
    let clock = |minutes: &Value| {
        let minutes = minutes.as_i64().unwrap_or(0);
        format!("{}:{:02}", minutes / 60, minutes % 60)
    };
    // Without a choice the whole day counts. Only a server of before tells it like this.
    let chosen = hours["windows"].as_array().filter(|_| hours["on"] == true);
    let whole = vec![json!(BY_DAY)];
    let windows = chosen.filter(|w| !w.is_empty()).unwrap_or(&whole);
    let times: Vec<_> = windows
        .iter()
        .map(|w| format!("{}~{}", clock(&w["from"]), clock(&w["to"])))
        .collect();
    let mut lines = vec![say!(
        "Collecting hours: {hours} ({zone})",
        hours = times.join(", "),
        zone = zone_of(&hours["zone"])
    )];
    if let Some(until) = shown(&hours["free_until"]) {
        lines.push(say!(
            "They are set aside until {until}. Until then it collects from 9:00 to 22:00.",
            until
        ));
    }
    // Hours that begin later, or end before all have begun, have no such span.
    let first = match hours["free_until"].is_null() {
        true => &windows[0],
        false => &whole[0],
    };
    let all_began = BY_DAY.from + BEGINS_WITHIN;
    if run.is_null()
        && first["from"].as_i64().is_some_and(|from| from < all_began)
        && first["to"].as_i64().is_some_and(|to| to >= all_began)
    {
        lines.push(say!(
            "Each computer begins its day at a time of its own between {from} and 11:00.",
            from = clock(&first["from"])
        ));
    }
    if let Some(opens) = shown(&hours["opens_at"]) {
        lines.push(match run.is_null() {
            true => say!(
                "It rests now. Collecting continues at {opens} at the earliest.",
                opens
            ),
            false => goes_on(&opens, &hours["opens_at"], run),
        });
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
    fn the_hours_are_told_for_this_computer_or_for_all() {
        let hours = json!({"zone":"Asia/Seoul","on":true,"windows":[{"from":540,"to":1320}],
            "opens_at":"2026-12-29T09:43:00+09:00"});
        let own = told(&hours, &json!({"state":"idle"}));
        assert_eq!(
            own,
            "받는 시간: 9:00~22:00 (한국 시간)\n지금은 쉬는 시간입니다. 12월 29일 09:43에 이어서 받습니다."
        );
        let all = told(&hours, &Value::Null);
        assert!(all.contains("컴퓨터마다 9:00~11:00"), "{all}");
        assert!(all.contains("빠르면 12월 29일 09:43에"), "{all}");
        let split = json!({"on":true,"windows":[{"from":600,"to":780},{"from":1020,"to":1320}]});
        assert!(told(&split, &Value::Null).contains("컴퓨터마다 10:00~11:00"));
        let late = json!({"on":true,"windows":[{"from":780,"to":1080}]});
        assert!(!told(&late, &Value::Null).contains("컴퓨터마다"));
        // A server of before has no hours at all.
        let off = json!({"on":false,"windows":[{"from":600,"to":780}]});
        assert!(told(&off, &json!({})).starts_with("받는 시간: 9:00~22:00"));
    }

    #[test]
    fn hours_that_cannot_be_are_told_with_the_way_to_write_them() {
        assert_eq!(window("9:30-12").unwrap(), json!({"from": 570, "to": 720}));
        assert!(window("10-10").unwrap_err().contains("9-22"));
        assert!(window("9-22").is_ok());
        for night in ["22-2", "0-24", "8:59-10", "21-22:01"] {
            assert!(window(night).unwrap_err().contains("22시부터 9시까지는"));
        }
        assert!(window("25-26").unwrap_err().contains("10-13"));
    }
}
