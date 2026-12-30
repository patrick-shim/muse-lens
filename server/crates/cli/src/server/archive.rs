//! The check of the whole archive: the database follows the NAS, and no file on it changes.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    shared::show::{self, text},
};
use muselens_terminal::{Consent, Wait};
use serde_json::{Value, json};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(clap::Subcommand)]
pub(super) enum Archive {
    /// 지금 하는 일, 마지막 결과, 다음 시각과 답을 기다리는 질문
    Status,
    /// 지금 NAS를 확인하고 DB를 맞추기. NAS의 파일은 바꾸지 않습니다
    Check {
        /// 무엇이 바뀔지 보기만 하고 DB도 그대로 두기
        #[arg(long, conflicts_with = "full")]
        preview: bool,
        /// 바뀌지 않은 파일까지 모두 다시 읽어 깨진 사진 찾기. 오래 걸리면 나누어 합니다
        #[arg(long)]
        full: bool,
        #[command(flatten)]
        wait: Wait,
    },
    /// 사라진 사진을 직접 지웠는지 답하기
    Answer {
        /// 직접 지웠는지
        #[arg(value_enum)]
        answer: Answer,
        #[command(flatten)]
        yes: Consent,
    },
    /// 스스로 확인하는 시각을 보거나 바꾸기
    Schedule {
        /// 정한 시각마다 스스로 확인하기
        #[arg(long, conflicts_with = "off")]
        on: bool,
        /// 스스로 확인하지 않기
        #[arg(long)]
        off: bool,
        /// 몇 시간마다 빠르게 확인할지: 1, 2, 3, 4, 6, 8, 12, 24
        #[arg(long, value_name = "시간")]
        every: Option<u8>,
        /// 모든 파일을 다시 읽기 시작할 시각 (서버의 시간대), 예: 03:00
        #[arg(long, value_name = "HH:MM", value_parser = clock)]
        full_at: Option<u16>,
    },
}
#[derive(Clone, Copy, PartialEq, Eq, clap::ValueEnum)]
pub(super) enum Answer {
    /// 직접 지웠습니다. DB에서도 없는 사진으로 적습니다
    Removed,
    /// 지우지 않았습니다. DB를 그대로 둡니다
    Keep,
}
fn clock(text: &str) -> Result<u16, String> {
    let time = text.split_once(':').and_then(|(hours, minutes)| {
        let (hours, minutes) = (hours.parse::<u16>().ok()?, minutes.parse::<u16>().ok()?);
        (hours < 24 && minutes < 60).then_some(hours * 60 + minutes)
    });
    time.ok_or_else(|| "시각을 03:00처럼 적어 주세요.".into())
}

fn kind(value: &Value) -> &'static str {
    match value.as_str() {
        Some("full") => "모든 파일 확인",
        Some("preview") => "미리 보기",
        _ => "빠른 확인",
    }
}
fn change(value: &Value) -> &'static str {
    match value.as_str() {
        Some("added") => "추가",
        Some("moved") => "옮김",
        Some("edited") => "편집",
        Some("missing") => "없어짐",
        _ => "처음 안 보임",
    }
}
fn problem(value: &Value) -> &'static str {
    match value.as_str() {
        Some("damaged") => "내용이 저장한 때와 다름",
        Some("unusable") => "사진으로 열리지 않음",
        Some("name_collision") => "이름이 다른 파일과 겹침",
        Some("name_in_use") => "없어진 사진이 이 이름을 씀",
        _ => "폴더를 읽지 못함",
    }
}
fn rows(value: &Value) -> &[Value] {
    value.as_array().map_or(&[], Vec::as_slice)
}
fn ended(run: &Value) -> String {
    let title = format!("{} {}", kind(&run["kind"]), text(&run["ended_at"]));
    if !run["failed"].is_null() {
        return format!(
            "{title}\n확인하지 못했습니다({}). DB는 그대로입니다.",
            text(&run["failed"])
        );
    }
    let report = &run["report"];
    let numbers = show::table(
        &[
            ("파일", &|row| text(&row["files"])),
            ("추가", &|row| text(&row["added"])),
            ("옮김", &|row| text(&row["moved"])),
            ("편집", &|row| text(&row["edited"])),
            ("없어짐", &|row| text(&row["missing"])),
            ("처음 안 보임", &|row| text(&row["unseen"])),
            ("다음에", &|row| text(&row["later"])),
            ("살펴볼 것", &|row| text(&row["problem_count"])),
            ("수가 맞음", &|row| text(&row["agrees"])),
        ],
        std::slice::from_ref(report),
    );
    let mut told = format!("{title}\n{numbers}");
    if !rows(&report["changes"]).is_empty() {
        told += &show::table(
            &[
                ("바뀐 것", &|row| change(&row["kind"]).into()),
                ("파일", &|row| text(&row["path"])),
                ("전에", &|row| text(&row["from"])),
            ],
            rows(&report["changes"]),
        );
    }
    if !rows(&report["problems"]).is_empty() {
        told += &show::table(
            &[
                ("살펴볼 것", &|row| problem(&row["kind"]).into()),
                ("파일", &|row| text(&row["path"])),
            ],
            rows(&report["problems"]),
        );
    }
    told
}
fn planned(facts: &Value) -> String {
    let schedule = &facts["schedule"];
    let at = schedule["full_at"].as_u64().unwrap_or_default();
    let times = format!(
        "{}시간마다 빠르게, 날마다 {:02}:{:02}에 모든 파일을 ({})",
        text(&schedule["every_hours"]),
        at / 60,
        at % 60,
        crate::shared::time::zone_of(&facts["zone"])
    );
    if schedule["on"] == true {
        format!(
            "일정: {times}. 다음은 {}, {}",
            text(&facts["next_quick"]),
            text(&facts["next_full"])
        )
    } else {
        format!("일정: 꺼짐. 켜면 {times}")
    }
}
fn told(facts: &Value) -> String {
    let mut lines = Vec::new();
    let running = &facts["running"];
    if !running.is_null() {
        let step = match running["step"].as_str() {
            Some("listing") => "파일 목록을 읽는 중",
            Some("reading") => "새로 생기거나 바뀐 파일을 읽는 중",
            Some("writing") => "DB를 맞추는 중",
            Some("rereading") => "모든 파일을 다시 읽는 중",
            _ => "곧 시작합니다",
        };
        let of = running["of"].as_u64().unwrap_or_default();
        let numbers = if of > 0 {
            format!(" {}/{of}", text(&running["done"]))
        } else {
            String::new()
        };
        lines.push(format!("{}: {step}{numbers}", kind(&running["kind"])));
    }
    let question = &facts["question"];
    if !question.is_null() {
        let paths = rows(&question["paths"]).iter().map(text);
        lines.push(format!(
            "파일 {}개가 제자리에 없습니다. 직접 지웠으면 answer removed, 아니면 answer keep.{}\n  {}",
            text(&question["files"]),
            if question["declined"] == true { " 지금은 그대로 두고 있습니다." } else { "" },
            paths.collect::<Vec<_>>().join("\n  ")
        ));
    }
    lines.push(planned(facts));
    let full = &facts["full"];
    if full["of"].as_u64() > Some(0) {
        lines.push(format!(
            "모든 파일 확인: {}/{}까지 했습니다.",
            text(&full["done"]),
            text(&full["of"])
        ));
    }
    if !full["finished_at"].is_null() {
        lines.push(format!(
            "모든 파일을 끝까지 확인한 때: {}",
            text(&full["finished_at"])
        ));
    }
    for name in ["last", "preview"] {
        if !facts[name].is_null() {
            lines.push(ended(&facts[name]));
        }
    }
    lines.join("\n")
}

pub(super) async fn run(server: &Server, command: Archive, out: &Out) -> Done {
    let facts = server.to(routes::ARCHIVE_CHECK).done().await?;
    match command {
        Archive::Status => out.tell(&facts, || told(&facts)),
        Archive::Check {
            preview,
            full,
            wait,
        } => {
            let kind = match (preview, full) {
                (true, _) => "preview",
                (_, true) => "full",
                _ => "quick",
            };
            let body = json!({"request_id": Uuid::new_v4(), "kind": kind});
            let mut facts = server
                .to(routes::ARCHIVE_CHECK_RUN)
                .json(body)
                .done()
                .await?;
            let until = Instant::now() + wait.time();
            while !facts["running"].is_null() && Instant::now() < until {
                tokio::time::sleep(Duration::from_secs(2)).await;
                facts = server.to(routes::ARCHIVE_CHECK).done().await?;
            }
            out.tell(&facts, || told(&facts));
            if wait.wait && !facts["running"].is_null() {
                return Err(Failure::new(
                    Exit::Late,
                    "not_yet",
                    "아직 끝나지 않았습니다. 확인은 서버에서 계속됩니다.",
                ));
            }
        }
        Archive::Answer { answer, yes } => {
            let question = &facts["question"];
            if question.is_null() {
                return Err(Failure::new(
                    Exit::Refused,
                    "no_question",
                    "답을 기다리는 질문이 없습니다.",
                ));
            }
            let removed = answer == Answer::Removed;
            if removed {
                let what = format!(
                    "파일 {}개를 없어진 것으로 적습니다.",
                    text(&question["files"])
                );
                agreed(yes, what, json!({"question": question}))?;
            }
            let body =
                json!({"request_id": Uuid::new_v4(), "until": question["until"], "yes": removed});
            let facts = server
                .to(routes::ARCHIVE_CHECK_ANSWER)
                .json(body)
                .done()
                .await?;
            out.tell(&facts, || told(&facts));
        }
        Archive::Schedule {
            on,
            off,
            every,
            full_at,
        } => {
            let mut schedule = facts["schedule"].clone();
            if on || off {
                schedule["on"] = json!(on);
            }
            if let Some(every) = every {
                schedule["every_hours"] = json!(every);
            }
            if let Some(full_at) = full_at {
                schedule["full_at"] = json!(full_at);
            }
            let facts = if schedule == facts["schedule"] {
                facts
            } else {
                let body = json!({"request_id": Uuid::new_v4(), "schedule": schedule});
                let change = server.to(routes::ARCHIVE_CHECK_SCHEDULE).json(body);
                change.done().await?
            };
            out.tell(&facts, || planned(&facts));
        }
    }
    Ok(())
}
