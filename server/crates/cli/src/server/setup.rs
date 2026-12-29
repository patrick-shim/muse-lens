//! Configuration, storage, updates and the records of the server.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    shared::show::{self, text},
};
use muselens_terminal::{Consent, Pages, Wait};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::PathBuf,
    time::{Duration, Instant},
};
use uuid::Uuid;

const NOTHING: [(&str, &str); 0] = [];

fn rows(facts: &mut Value, name: &str) -> Vec<Value> {
    match facts[name].take() {
        Value::Array(rows) => rows,
        _ => Vec::new(),
    }
}

#[derive(clap::Subcommand)]
pub(super) enum Config {
    /// 지금 쓰는 기준 문서
    Show {
        /// 다른 판
        #[arg(long)]
        revision: Option<i64>,
    },
    /// 모든 판
    List,
    /// 새 판 만들기. 쓰려면 activate
    Create {
        /// JSON 문서. -이면 표준 입력
        file: PathBuf,
        /// 무엇을 왜 바꾸었는지
        #[arg(long, default_value = "")]
        note: String,
    },
    /// 이 판을 쓰기. 이미 받은 작업은 그대로입니다
    Activate {
        /// 판의 번호
        revision: i64,
    },
}

fn revisions_table(revisions: &[Value]) -> String {
    show::table(
        &[
            ("판", &|row| text(&row["revision_no"])),
            ("씀", &|row| text(&row["active"])),
            ("만든 때", &|row| text(&row["created_at"])),
            ("만든 이", &|row| text(&row["created_by"])),
            ("메모", &|row| text(&row["note"])),
        ],
        revisions,
    )
}

pub(super) async fn config(server: &Server, command: Config, out: &Out) -> Done {
    let mut facts = server.to(routes::CONFIGURATION).done().await?;
    let revisions = rows(&mut facts, "revisions");
    let numbered = |number: i64| {
        revisions
            .iter()
            .find(|row| row["revision_no"] == number)
            .ok_or_else(|| {
                Failure::new(
                    Exit::Refused,
                    "unknown_revision",
                    format!("{number}판이 없습니다."),
                )
            })
    };
    match command {
        Config::Show { revision } => {
            let document = match revision {
                Some(number) => numbered(number)?["document"].clone(),
                // Without a revision in use this is what the server begins with.
                None => facts["document"]
                    .as_str()
                    .and_then(|text| serde_json::from_str(text).ok())
                    .unwrap_or_default(),
            };
            out.tell(&document, || {
                serde_json::to_string_pretty(&document).unwrap_or_default()
            });
        }
        Config::List => out.tell(&json!({"revisions": revisions}), || {
            revisions_table(&revisions)
        }),
        Config::Create { file, note } => {
            let mut document = String::new();
            let read = if file.as_os_str() == "-" {
                std::io::stdin().read_to_string(&mut document).map(drop)
            } else {
                std::fs::read_to_string(&file).map(|text| document = text)
            };
            read.map_err(|error| {
                Failure::usage(format!(
                    "문서를 읽지 못했습니다: {}",
                    crate::shared::show::why(&error)
                ))
            })?;
            server
                .to(routes::CONFIGURATION_CREATE)
                .form([("document", document), ("note", note)])
                .done()
                .await?;
            let mut facts = server.to(routes::CONFIGURATION).done().await?;
            let newest = rows(&mut facts, "revisions")
                .into_iter()
                .max_by_key(|row| row["revision_no"].as_i64())
                .unwrap_or_default();
            out.tell(&newest, || revisions_table(std::slice::from_ref(&newest)));
        }
        Config::Activate { revision } => {
            let id = numbered(revision)?["id"].to_string();
            server
                .to(routes::CONFIGURATION_ACTIVATE)
                .id(&id)
                .form(NOTHING)
                .done()
                .await?;
            out.tell(&json!({"active_revision": revision}), || {
                format!("이제 {revision}판을 씁니다.")
            });
        }
    }
    Ok(())
}

#[derive(clap::Subcommand)]
pub(super) enum Storage {
    /// 저장소와 확인 상태
    Show,
    /// 저장소를 등록하거나 고치기
    Register {
        /// storage show의 locations에 있는 location_key
        #[arg(long)]
        location: String,
        /// 저장소의 고유 번호
        #[arg(long)]
        uuid: Uuid,
        /// 등록만 하고 쓰지 않기
        #[arg(long)]
        disabled: bool,
        /// 이 저장소를 읽는 스캐너의 고유 번호
        #[arg(long)]
        scanner_source: Option<Uuid>,
        /// 그 스캐너에서 이 저장소가 시작하는 폴더
        #[arg(long, default_value = "")]
        scanner_prefix: String,
        /// 스캐너와의 연결 지우기
        #[arg(long)]
        clear_scanner: bool,
    },
}

pub(super) async fn storage(server: &Server, command: Storage, out: &Out) -> Done {
    if let Storage::Register {
        location,
        uuid,
        disabled,
        scanner_source,
        scanner_prefix,
        clear_scanner,
    } = command
    {
        server
            .to(routes::STORAGE_REGISTER)
            .form([
                ("location_key", location),
                ("archive_uuid", uuid.to_string()),
                ("enabled", (!disabled).to_string()),
                (
                    "scanner_source_id",
                    scanner_source.map_or_else(String::new, |id| id.to_string()),
                ),
                ("scanner_relative_prefix", scanner_prefix),
                ("clear_scanner_binding", clear_scanner.to_string()),
            ])
            .done()
            .await?;
    }
    let facts = server.to(routes::STORAGE).done().await?;
    let facts = json!({"archives": facts["archives"], "locations": facts["locations"],
        "diagnostics": facts["diagnostics"]});
    out.tell(&facts, || show::facts(&facts));
    Ok(())
}

#[derive(clap::Subcommand)]
pub(super) enum Maintenance {
    /// 지금 멈춰 있는지와 남은 일
    Show,
    /// 새 일을 시작하지 않고, 하던 저장을 마칩니다. 백업과 업데이트도 기다립니다
    Stop(Wait),
    /// NAS에 쓸 수 있는지 확인한 뒤 모든 일을 이어서 합니다
    Start(Wait),
}

pub(super) async fn maintenance(server: &Server, command: Maintenance, out: &Out) -> Done {
    let (wait, stop) = match command {
        Maintenance::Show => {
            let facts = server.to(routes::MAINTENANCE).done().await?;
            out.tell(&facts, || standing(&facts));
            return Ok(());
        }
        Maintenance::Stop(wait) => (wait, true),
        Maintenance::Start(wait) => (wait, false),
    };
    let mut facts = server
        .to(routes::MAINTENANCE_CHANGE)
        .json(json!({"request_id": Uuid::new_v4(), "stop": stop}))
        .done()
        .await?;
    let wanted = if stop { "stopped" } else { "working" };
    let until = Instant::now() + wait.time();
    while facts["state"] != wanted && Instant::now() < until {
        tokio::time::sleep(Duration::from_secs(2)).await;
        facts = server.to(routes::MAINTENANCE).done().await?;
    }
    out.tell(&facts, || standing(&facts));
    if wait.wait && facts["state"] != wanted {
        return Err(Failure::new(
            Exit::Late,
            "not_yet",
            "아직 끝나지 않았습니다. 하던 일은 저절로 이어집니다.",
        ));
    }
    Ok(())
}

/// Whether the server works or is stopped for some care, in a sentence.
pub(super) fn state(facts: &Value) -> &'static str {
    match facts["state"].as_str() {
        Some("working") => "일하고 있습니다.",
        Some("stopping") => "멈추는 중입니다. 하던 저장을 마치고 있습니다.",
        Some("stopped") => "모두 멈췄습니다. 이제 NAS나 컴퓨터를 꺼도 됩니다.",
        _ => "다시 시작하는 중입니다. NAS에 쓸 수 있으면 일을 이어서 합니다.",
    }
}

fn standing(facts: &Value) -> String {
    let left = show::table(
        &[
            ("수집하는 컴퓨터", &|row| text(&row["computers"])),
            ("저장할 사진", &|row| text(&row["photos"])),
            ("쓰는 캡션", &|row| text(&row["captions"])),
        ],
        &[facts["left"].clone()],
    );
    format!("{}\n{left}", state(facts))
}

#[derive(clap::Subcommand)]
pub(super) enum Update {
    /// 지금 버전과 다음 버전
    Show,
    /// 다음 버전으로 바꾸는 데 동의하거나, 안 된 것을 다시 하기
    Agree {
        #[command(flatten)]
        yes: Consent,
    },
}

pub(super) async fn update(server: &Server, command: Update, out: &Out) -> Done {
    let mut facts = server.to(routes::UPDATE).done().await?;
    if let Update::Agree { yes } = command {
        if facts["next"].is_null() {
            return Err(Failure::new(
                Exit::Refused,
                "no_update",
                "기다리는 새 버전이 없습니다.",
            ));
        }
        agreed(
            yes,
            format!(
                "서버를 {} 버전으로 바꿉니다.",
                text(&facts["next"]["version"])
            ),
            facts["next"].clone(),
        )?;
        let build = &facts["next"]["build"];
        facts = server
            .to(routes::UPDATE_AGREE)
            .json(json!({"request_id": Uuid::new_v4(), "build": build}))
            .done()
            .await?;
    }
    out.tell(&facts, || show::facts(&facts));
    Ok(())
}

pub(super) async fn photos(
    server: &Server,
    mut before: Option<u64>,
    pages: Pages,
    out: &Out,
) -> Done {
    for _ in pages.each() {
        let query = before.map(|id| format!("?before={id}")).unwrap_or_default();
        let mut facts = server.to(routes::PHOTOS).query(&query).done().await?;
        let mut page = facts["page"].take();
        out.tell(&page, || {
            show::table(
                &[
                    ("번호", &|row| text(&row["file_id"])),
                    ("파일", &|row| text(&row["filename"])),
                    ("크기", &|row| text(&row["byte_size"])),
                    ("프로필", &|row| text(&row["sources"][0]["username"])),
                    ("인물", &|row| text(&row["person_result"])),
                    ("캡션", &|row| {
                        text(&row["caption"]).chars().take(60).collect()
                    }),
                ],
                &rows(&mut page.clone(), "photos"),
            )
        });
        before = page["before"].take().as_u64();
        if before.is_none() {
            break;
        }
    }
    Ok(())
}

pub(super) async fn audit(server: &Server, out: &Out) -> Done {
    let mut facts = server.to(routes::AUDIT).done().await?;
    let events = rows(&mut facts, "events");
    out.tell(&json!({"events": events}), || {
        show::table(
            &[
                ("언제", &|row| text(&row["created_at"])),
                ("누가", &|row| text(&row["actor_id"])),
                ("무엇을", &|row| text(&row["action"])),
                ("대상", &|row| {
                    format!("{} {}", text(&row["target_type"]), text(&row["target_id"]))
                }),
                ("자세히", &|row| text(&row["detail"])),
            ],
            &events,
        )
    });
    Ok(())
}
