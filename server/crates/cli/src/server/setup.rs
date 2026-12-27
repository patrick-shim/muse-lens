//! Configuration, computers, storage, updates and the records of the server.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    show::{self, text},
};
use serde_json::{Value, json};
use std::{io::Read, path::PathBuf};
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
        #[arg(long, default_value = "")]
        note: String,
    },
    /// 이 판을 쓰기. 이미 받은 작업은 그대로입니다
    Activate { revision: i64 },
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
            read.map_err(|error| Failure::usage(format!("문서를 읽지 못했습니다: {error}")))?;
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
pub(super) enum Computers {
    /// 연결된 컴퓨터
    List,
    /// 새 컴퓨터를 연결할 일회용 코드 만들기
    Code {
        #[arg(long, default_value = "")]
        label: String,
        #[arg(long, default_value_t = 15, value_parser = clap::value_parser!(u32).range(1..=1440))]
        minutes: u32,
    },
    /// 연결 끊기. 다시 쓰려면 새 코드로 연결합니다
    Revoke {
        /// 이름이나 번호
        computer: String,
        #[arg(long)]
        yes: bool,
    },
}

pub(super) async fn computers(server: &Server, command: Computers, out: &Out) -> Done {
    if let Computers::Code { label, minutes } = command {
        let facts = server
            .to(routes::COMPUTER_CODE)
            .form([("label", label), ("lifetime_minutes", minutes.to_string())])
            .done()
            .await?;
        out.tell(&json!({"code": facts["code"], "minutes": minutes}), || {
            text(&facts["code"])
        });
        return Ok(());
    }
    let mut facts = server.to(routes::COMPUTERS).done().await?;
    let computers = rows(&mut facts, "agents");
    match command {
        Computers::Revoke { computer, yes } => {
            let known: Vec<_> = computers
                .iter()
                .filter(|row| row["enabled"] == true)
                .filter(|row| row["name"] == computer.as_str() || row["id"] == computer.as_str())
                .collect();
            let [known] = known[..] else {
                return Err(Failure::new(
                    Exit::Refused,
                    "unknown_computer",
                    format!("연결된 컴퓨터 가운데 {computer}이(가) 없거나 여럿입니다."),
                ));
            };
            agreed(
                yes,
                format!("{}의 연결을 끊습니다.", text(&known["name"])),
                json!({"computer": known}),
            )?;
            server
                .to(routes::COMPUTER_REVOKE)
                .id(known["id"].as_str().unwrap_or_default())
                .form(NOTHING)
                .done()
                .await?;
            out.tell(&json!({"revoked": known["id"]}), || {
                format!("{}의 연결을 끊었습니다.", text(&known["name"]))
            });
        }
        _ => out.tell(&json!({"computers": computers}), || {
            show::table(
                &[
                    ("이름", &|row| text(&row["name"])),
                    ("번호", &|row| text(&row["id"])),
                    ("시스템", &|row| text(&row["os_name"])),
                    ("앱", &|row| text(&row["app_version"])),
                    ("연결됨", &|row| text(&row["enabled"])),
                    ("마지막", &|row| text(&row["last_seen_at"])),
                ],
                &computers,
            )
        }),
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
        #[arg(long)]
        uuid: Uuid,
        /// 등록만 하고 쓰지 않기
        #[arg(long)]
        disabled: bool,
        #[arg(long)]
        scanner_source: Option<Uuid>,
        #[arg(long, default_value = "")]
        scanner_prefix: String,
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
pub(super) enum Update {
    /// 지금 버전과 다음 버전
    Show,
    /// 다음 버전으로 바꾸는 데 동의하거나, 안 된 것을 다시 하기
    Agree {
        #[arg(long)]
        yes: bool,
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
    pages: u32,
    out: &Out,
) -> Done {
    for _ in 0..pages {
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
