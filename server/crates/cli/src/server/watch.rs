//! `status`: what the server knows of the collections, once, continuously or until they end.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out},
    shared::show::{self, text},
};
use futures_util::StreamExt;
use muselens_core::base::situations;
use serde_json::Value;
use std::time::Duration;
use tokio::time::Instant;

#[derive(clap::Args)]
pub(super) struct Watch {
    /// 바뀔 때마다 계속 보여 줍니다
    #[arg(long)]
    watch: bool,
    /// 수집 중이거나 기다리는 일이 없을 때까지 기다립니다
    #[arg(long)]
    until_idle: bool,
    /// --until-idle로 기다릴 가장 긴 시간(초)
    #[arg(
        long,
        value_name = "초",
        default_value_t = 3600,
        requires = "until_idle"
    )]
    timeout: u64,
}

fn problem_label(problem: &Value) -> String {
    let kind = &problem["kind"];
    serde_json::from_value(kind.clone()).map_or_else(
        |_| text(kind),
        |kind| {
            let label = situations::problem(kind).label;
            label.replace("{count}", &text(&problem["count"]))
        },
    )
}

pub(super) fn rests(row: &Value) -> String {
    let reason = &row["waiting"]["reason"];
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
        "수집 중",
        show::table(
            &[
                ("프로필", &|row| text(&row["username"])),
                ("컴퓨터", &|row| text(&row["computer"])),
                ("시작", &|row| text(&row["started_at"])),
                ("게시물", &posts),
                ("저장", &|row| text(&row["photos_saved"])),
                ("남음", &|row| text(&row["photos_left"])),
                ("사람 없음", &|row| text(&row["photos_without_person"])),
                ("실패", &|row| text(&row["photos_failed"])),
            ],
            &rows("running"),
        ),
    );
    part(
        &format!("기다림 {}", progress["waiting_total"]),
        show::table(
            &[
                ("프로필", &|row| text(&row["username"])),
                ("이유", &|row| show::waits(&row["reason"])),
                ("언제까지", &|row| text(&row["until"])),
                ("컴퓨터", &|row| text(&row["computer"])),
            ],
            &rows("waiting"),
        ),
    );
    // An earlier server does not tell it.
    if progress["health"].is_array() {
        part("상태", show::health(&rows("health")));
    }
    part(
        "문제",
        show::table(
            &[
                ("종류", &|row| problem_label(row)),
                ("프로필", &|row| text(&row["username"])),
                ("수", &|row| text(&row["count"])),
                ("언제", &|row| text(&row["at"])),
            ],
            &rows("problems"),
        ),
    );
    part(
        "컴퓨터",
        show::table(
            &[
                ("이름", &|row| text(&row["name"])),
                ("연결", &|row| text(&row["online"])),
                ("클라이언트", &|row| text(&row["version"])),
                ("마지막", &|row| text(&row["last_seen"])),
                ("쉬는 이유", &rests),
                ("언제까지", &|row| text(&row["waiting"]["until"])),
            ],
            &rows("computers"),
        ),
    );
    let today = &progress["today"];
    part(
        "오늘",
        show::named(
            today,
            &[
                ("저장한 사진", "photos_saved"),
                ("마친 프로필", "profiles_finished"),
                ("사람 없는 사진", "photos_without_person"),
                ("실패한 사진", "photos_failed"),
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
            return Err(Failure::away(
                "서버가 진행 상황을 이어서 알려 주지 않습니다.",
            ));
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
                    "기다리는 동안 수집이 끝나지 않았습니다.",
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
            ],
            "computers": [{"name": "mac", "waiting": {"reason": "rest"}}],
        }));
        assert!(said.contains("NAS 기다림"), "{said}");
        assert!(said.contains("reason_of_a_newer_server"), "{said}");
        assert!(said.contains("DB 인증서 5일 남음"), "{said}");
        assert!(said.contains("DB 인증서 만료"), "{said}");
        assert!(said.contains("잠깐 쉬는 시간입니다"), "{said}");
    }
}
