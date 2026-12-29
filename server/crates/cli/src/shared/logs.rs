//! `logs`: what the server or the app wrote down, now and as it happens.
use crate::{
    outcome::{Done, Failure, Out},
    shared::show::{self, text},
};
use chrono::{DateTime, TimeDelta, Utc};
use muselens_logs::{Entry, Follow, Level, Query};
use serde_json::{Value, json};
use std::{path::Path, time::Duration};
use uuid::Uuid;

#[derive(clap::Args)]
pub struct Logs {
    /// 새 기록이 생기는 대로 계속 보여 줍니다
    #[arg(long, short)]
    follow: bool,
    /// 이 시각부터: 10m, 2h, 3d 또는 2026-12-27T09:00:00+09:00
    #[arg(long, value_parser = since)]
    since: Option<DateTime<Utc>>,
    /// 이 정도 이상만: debug, info, warn, error
    #[arg(long, default_value = "info")]
    level: Level,
    /// 한 곳만: 서버는 apis, profile-manager, worker, cli / 앱은 app, captions(Mac의 캡션 프로그램)
    #[arg(long)]
    source: Option<String>,
    /// 이 수집 작업의 기록만. 번호는 muselens server jobs list에 있고, 서버와 앱에서 같습니다
    #[arg(long)]
    job: Option<Uuid>,
    /// 이 글자가 든 기록만
    #[arg(long)]
    search: Option<String>,
    /// 마지막 몇 줄
    #[arg(long, default_value_t = 100)]
    last: usize,
}

fn since(text: &str) -> Result<DateTime<Utc>, String> {
    if let Ok(time) = DateTime::parse_from_rfc3339(text) {
        return Ok(time.to_utc());
    }
    let wrong = || "10m, 2h, 3d 또는 2026-12-27T09:00:00+09:00처럼 적으세요".to_owned();
    let (number, unit) = text
        .split_at_checked(text.len().saturating_sub(1))
        .ok_or_else(wrong)?;
    let number: u32 = number.parse().map_err(|_| wrong())?;
    let minutes = i64::from(number)
        * match unit {
            "m" => 1,
            "h" => 60,
            "d" => 24 * 60,
            _ => return Err(wrong()),
        };
    Utc::now()
        .checked_sub_signed(TimeDelta::minutes(minutes))
        .ok_or_else(wrong)
}

/// One record in words.
pub fn line(entry: &Entry) -> String {
    let fields = entry.fields.as_object().cloned().unwrap_or_default();
    // What happened first, then its circumstances.
    let (what, more): (Vec<_>, Vec<_>) = fields.iter().partition(|(name, value)| {
        ["event", "code", "message"].contains(&name.as_str()) && value.is_string()
    });
    let words: Vec<String> = what
        .into_iter()
        .map(|(_, value)| text(value))
        .chain(
            more.into_iter()
                .map(|(name, value)| format!("{name}={}", text(value))),
        )
        .collect();
    format!(
        "{}  {:5}  {}  {}",
        show::when(entry.time),
        format!("{:?}", entry.level).to_uppercase(),
        entry.source,
        words.join("  ")
    )
}

fn tell(out: &Out, entry: &Entry) {
    let facts = json!({"time": entry.time, "level": format!("{:?}", entry.level).to_lowercase(),
        "source": entry.source, "fields": entry.fields});
    out.tell(&facts, || line(entry));
}

/// Following ends with a record that `last` knows as the last one.
pub async fn run(logs: Logs, folder: &Path, out: &Out, last: impl Fn(&Entry) -> bool) -> Done {
    let failed = |error: std::io::Error| {
        Failure::away(format!(
            "기록을 읽지 못했습니다: {}",
            crate::shared::show::why(&error)
        ))
    };
    let query = Query {
        since: logs.since,
        level: logs.level,
        source: logs.source,
        job: logs.job,
        text: logs.search,
        last: logs.last,
    };
    // Begun before reading, so nothing is missed in between.
    let mut follow = logs
        .follow
        .then(|| Follow::new(folder, query.clone()))
        .transpose()
        .map_err(failed)?;
    let mut entries = muselens_logs::read(folder, &query).map_err(failed)?;
    if entries.is_empty() && !logs.follow && !out.json() {
        out.tell(&Value::Null, || "기록이 없습니다.".into());
    }
    entries.iter().for_each(|entry| tell(out, entry));
    while let Some(follow) = &mut follow {
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(500)) => {}
            _ = crate::interrupted() => break,
        }
        let more = follow.more().map_err(failed)?;
        let mut ended = false;
        for entry in more.iter().filter(|entry| !entries.contains(entry)) {
            tell(out, entry);
            ended |= last(entry);
        }
        if ended {
            break;
        }
        entries.clear();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_time_is_a_distance_or_a_moment() {
        let ago = |text| {
            let time = since(text).unwrap();
            (Utc::now() - time).num_minutes()
        };
        assert_eq!((ago("10m"), ago("2h"), ago("3d")), (10, 120, 4320));
        assert_eq!(
            since("2026-12-27T09:00:00+09:00").unwrap().to_rfc3339(),
            "2026-12-27T00:00:00+00:00"
        );
        for wrong in ["", "m", "10", "10y", "가"] {
            assert!(since(wrong).is_err(), "{wrong}");
        }
    }
}
