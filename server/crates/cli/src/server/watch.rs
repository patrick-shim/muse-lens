//! `status`: what the server knows of the collections, once, continuously or until they end.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out},
    shared::show::{self, text},
};
use futures_util::StreamExt;
use muselens_core::{
    base::situations::{self, Situation},
    contracts::pace::Limited,
};
use muselens_language::say;
use serde_json::Value;
use std::time::Duration;
use tokio::time::Instant;

#[derive(clap::Args)]
pub(super) struct Watch {
    /// Keep showing it whenever it changes
    #[arg(long)]
    watch: bool,
    /// Wait until nothing is being collected and nothing waits
    #[arg(long)]
    until_idle: bool,
    /// Longest time to wait with --until-idle, in seconds
    #[arg(
        long,
        value_name = "seconds",
        default_value_t = 3600,
        requires = "until_idle"
    )]
    timeout: u64,
}

pub(super) fn rests(row: &Value) -> String {
    let reason = &row["waiting"]["reason"];
    if let Ok(limit) = serde_json::from_value(row["waiting"]["limit"].clone()) {
        let situation = match limit {
            Limited::Day => Situation::PaceDay,
            Limited::DayLowered => Situation::PaceDayLowered,
            Limited::Hours => Situation::Hours,
        };
        return situation.words().title.to_owned();
    }
    serde_json::from_value(reason.clone()).map_or_else(
        |_| text(reason),
        |reason| situations::pace_wait(reason).words().title.to_owned(),
    )
}

fn words(progress: &Value) -> String {
    let rows = |name: &str| progress[name].as_array().cloned().unwrap_or_default();
    let mut lines = String::new();
    let mut part = |title: &str, body: String| {
        lines.push_str(&format!("[{title}]\n{}\n\n", body.trim_end()));
    };
    let posts = |row: &Value| match &row["posts"] {
        Value::Null => text(&row["post"]),
        all => format!("{}/{all}", text(&row["post"])),
    };
    part(
        say!("Collecting now"),
        show::table(
            &[
                (say!("Profile"), &|row| text(&row["username"])),
                (say!("Computer"), &|row| text(&row["computer"])),
                (say!("Began"), &|row| text(&row["started_at"])),
                (say!("Posts"), &posts),
                (say!("Saved"), &|row| text(&row["photos_saved"])),
                (say!("There already"), &|row| text(&row["photos_there"])),
                (say!("Left"), &|row| text(&row["photos_left"])),
                (say!("Nobody on it"), &|row| {
                    text(&row["photos_without_person"])
                }),
                (say!("Failed"), &|row| text(&row["photos_failed"])),
            ],
            &rows("running"),
        ),
    );
    part(
        &say!("Waiting {count}", count = progress["waiting_total"]),
        show::table(
            &[
                (say!("Profile"), &|row| text(&row["username"])),
                (say!("Reason"), &|row| show::waits(&row["reason"])),
                (say!("Until"), &|row| text(&row["until"])),
                (say!("Computer"), &|row| text(&row["computer"])),
            ],
            &rows("waiting"),
        ),
    );
    part(say!("State"), show::health(&rows("health")));
    part(
        say!("Problems"),
        show::table(
            &[
                (say!("Kind"), &show::problem_label),
                (say!("Profile"), &|row| text(&row["username"])),
                (say!("Count"), &|row| text(&row["count"])),
                (say!("When"), &|row| text(&row["at"])),
            ],
            &rows("problems"),
        ),
    );
    part(
        say!("Computers"),
        show::table(
            &[
                (say!("Name"), &|row| text(&row["name"])),
                (say!("Connection"), &|row| text(&row["online"])),
                (say!("Client"), &|row| text(&row["version"])),
                (say!("Last"), &|row| text(&row["last_seen"])),
                (say!("Why it rests"), &rests),
                (say!("Until"), &|row| text(&row["waiting"]["until"])),
            ],
            &rows("computers"),
        ),
    );
    let today = &progress["today"];
    part(
        say!("Today"),
        show::named(
            today,
            &[
                (say!("Photos saved"), "photos_saved"),
                (say!("Profiles done"), "profiles_finished"),
                (say!("Photos without a person"), "photos_without_person"),
                (say!("Photos that failed"), "photos_failed"),
            ],
        ),
    );
    lines
}

fn idle(progress: &Value) -> bool {
    progress["running"].as_array().is_some_and(Vec::is_empty) && progress["waiting_total"] == 0
}

pub(super) async fn run(server: &Server, options: Watch, out: &Out) -> Done {
    let end = Instant::now() + Duration::from_secs(options.timeout);
    let mut told = Value::Null;
    loop {
        match look(server, &options, out, end, &mut told).await {
            Ok(true) => return Ok(()),
            // The server ends a stream when it stops or was renewed.
            Ok(false) => {}
            // It is starting again. Without a first answer nobody knows that it ever was there.
            Err(failure) if failure.exit == Exit::Away && !told.is_null() => {
                if options.until_idle && Instant::now() >= end {
                    return Err(failure);
                }
            }
            Err(failure) => return Err(failure),
        }
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_secs(2)) => {}
            _ = crate::interrupted() => return Ok(()),
        }
    }
}

/// Tells the progress until it is over, or until the server ends the stream.
async fn look(
    server: &Server,
    options: &Watch,
    out: &Out,
    end: Instant,
    told: &mut Value,
) -> Result<bool, Failure> {
    // The stream is opened first, so no change is missed while the page is read.
    let more = options.watch || options.until_idle;
    let mut events = if more {
        let response = server.to(routes::EVENTS).open().await?;
        if !response.status().is_success() {
            return Err(Failure::away(say!(
                "The server does not tell the progress any more."
            )));
        }
        Some(response.bytes_stream())
    } else {
        None
    };
    loop {
        let progress = server.to(routes::PROGRESS).done().await?;
        let finished = options.until_idle && idle(&progress);
        if progress != *told && (options.watch || !more || finished) {
            out.tell(&progress, || words(&progress));
        }
        *told = progress;
        if finished {
            return Ok(true);
        }
        let Some(events) = &mut events else {
            return Ok(true);
        };
        // Anything new is a reason to look again. Signs of life carry nothing.
        let news = async {
            while let Some(Ok(bytes)) = events.next().await {
                if bytes.starts_with(b"data:") || bytes.windows(6).any(|w| w == b"\ndata:") {
                    return true;
                }
            }
            false
        };
        tokio::select! {
            more = news => if !more { return Ok(false) },
            _ = crate::interrupted() => return Ok(true),
            _ = tokio::time::sleep_until(end), if options.until_idle => {
                return Err(Failure::new(
                    Exit::Late,
                    "still_working",
                    say!("Collecting did not end while waiting."),
                ));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    #[test]
    fn a_reason_is_said_in_words_and_a_new_one_is_not_hidden() {
        let said = super::words(&json!({
            "waiting_total": 2,
            "waiting": [
                {"username": "one", "reason": "archive_unavailable"},
                {"username": "two", "reason": "reason_of_a_newer_server"},
            ],
            "problems": [
                {"kind": "database_certificate", "count": 5},
                {"kind": "database_certificate_ended", "count": 0},
                {"kind": "duplicates_wait", "count": 7,
                 "said": {"label": "겹친 사진 {count}장", "title": "겹친 사진이 있습니다", "text": "살펴봐 주세요."}},
            ],
            "computers": [{"name": "mac", "waiting": {"reason": "rest"}}],
        }));
        assert!(said.contains("NAS 기다림"), "{said}");
        assert!(said.contains("reason_of_a_newer_server"), "{said}");
        assert!(said.contains("DB 인증서 5일 남음"), "{said}");
        assert!(said.contains("DB 인증서 만료"), "{said}");
        assert!(said.contains("겹친 사진 7장"), "{said}");
        assert!(said.contains("쉬었다가 이어서 받습니다"), "{said}");
        // Which limit it is, as the screens say it.
        for (limit, words) in [
            ("hours", "지금은 쉬는 시간입니다"),
            ("day", "하루에 받을 양을 다 받아 앱이 쉬는 중입니다"),
        ] {
            let row = json!({"waiting": {"reason": "limit", "limit": limit}});
            assert_eq!(super::rests(&row), words);
        }
    }
}
