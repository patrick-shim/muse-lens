//! The settings of the apps, for all computers and for one of them.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out},
    shared::show::{self, text},
};
use muselens_core::computers::app_settings::{APP_SETTINGS, AppSetting, Kind};
use serde_json::{Map, Value, json};
use uuid::Uuid;

/// Leaves a setting to the value for all computers, or to the default.
const DEFAULT: &str = "default";

#[derive(clap::Args)]
pub(super) struct Where {
    /// 이 컴퓨터만. 이름이나 번호. 없으면 모든 컴퓨터
    #[arg(long)]
    computer: Option<String>,
}

#[derive(clap::Subcommand)]
pub(super) enum AppSettings {
    /// 컴퓨터마다 지금 쓰는 값과, 그 값이 어디서 왔는지
    List,
    /// 바꾸기. 값은 on, off, 숫자, 낱말. default면 따로 정한 값을 지웁니다
    Set {
        /// 설정의 이름. list에 있습니다
        name: String,
        /// 새 값
        value: String,
        #[command(flatten)]
        place: Where,
    },
    /// 누가 언제 무엇으로 바꾸었는지
    History {
        /// 설정의 이름. list에 있습니다
        name: String,
        #[command(flatten)]
        place: Where,
    },
    /// history에 있는 번호의 값으로 되돌리기. 최근 100개까지
    Revert {
        /// 설정의 이름. list에 있습니다
        name: String,
        /// history에 있는 번호
        number: i64,
        #[command(flatten)]
        place: Where,
    },
    /// 한 컴퓨터의 설정을 다른 컴퓨터로 옮겨 적기
    Copy {
        /// 옮겨 적을 설정이 있는 컴퓨터. 이름이나 번호
        from: String,
        /// 그 설정을 받을 컴퓨터. 이름이나 번호
        to: String,
    },
}

fn refused(code: &'static str, why: String) -> Failure {
    Failure::new(Exit::Refused, code, why)
}

fn known(name: &str) -> Result<&'static AppSetting, Failure> {
    // As the app's own commands write it.
    AppSetting::named(&name.replace('-', "_")).ok_or_else(|| {
        let names: Vec<_> = APP_SETTINGS.iter().map(|setting| setting.name).collect();
        refused(
            "unknown_setting",
            format!(
                "{name}이라는 설정이 없습니다. 있는 것: {}",
                names.join(", ")
            ),
        )
    })
}

fn parsed(setting: &AppSetting, value: &str) -> Result<Value, Failure> {
    let (value, offers) = match setting.kind {
        _ if value == DEFAULT => return Ok(Value::Null),
        Kind::Switch => {
            let on = match value {
                "on" => json!(true),
                "off" => json!(false),
                _ => Value::Null,
            };
            (on, "on, off".to_owned())
        }
        Kind::Words(words) => (json!(value), words.join(", ")),
        Kind::Minutes(numbers) | Kind::Megabytes(numbers) | Kind::Hours(numbers) => {
            let offers: Vec<_> = numbers.iter().map(i64::to_string).collect();
            (json!(value.parse::<i64>().ok()), offers.join(", "))
        }
        Kind::OwnAddress => (
            json!(value),
            "그 컴퓨터 자신의 주소 (127.0.0.1과 포트)".to_owned(),
        ),
        Kind::Model => (json!(value), "Ollama 모델의 이름".to_owned()),
        Kind::CaptionComputers => {
            let value = serde_json::from_str(value).unwrap_or_default();
            let like = "JSON (모양은 --json app-settings list에 있는 값과 같습니다)";
            (value, like.to_owned())
        }
    };
    if setting.accepts(&value) {
        return Ok(value);
    }
    Err(refused(
        "unknown_value",
        format!("{}에 쓸 수 있는 값: {offers}, {DEFAULT}", setting.name),
    ))
}

/// The caption computers in one line. `--json` has all of it.
fn computers(list: &Map<String, Value>) -> String {
    let named = |one: &Value| match one["name"].as_str() {
        Some(name) if !name.is_empty() => format!("{name} ({})", text(&one["address"])),
        _ => text(&one["address"]),
    };
    match list.get("computers").and_then(Value::as_array) {
        Some(all) if !all.is_empty() => all.iter().map(named).collect::<Vec<_>>().join(", "),
        _ => "없음".into(),
    }
}

fn said(value: &Value) -> String {
    match value {
        Value::Null => DEFAULT.into(),
        Value::Bool(true) => "on".into(),
        Value::Bool(false) => "off".into(),
        Value::Object(list) => computers(list),
        other => text(other),
    }
}

/// By its number, or by its name. A computer that was replaced often has the name of the new
/// one, so the connected one comes first.
fn chosen<'a>(facts: &'a Value, computer: &str) -> Result<&'a Value, Failure> {
    let rows = facts["computers"].as_array().map_or(&[][..], Vec::as_slice);
    if let Some(row) = rows.iter().find(|row| row["id"] == computer) {
        return Ok(row);
    }
    let named: Vec<_> = rows.iter().filter(|row| row["name"] == computer).collect();
    let connected: Vec<_> = named
        .iter()
        .copied()
        .filter(|row| row["connected"] == true)
        .collect();
    match (&connected[..], &named[..]) {
        ([one], _) | ([], [one]) => Ok(one),
        _ => Err(refused(
            "unknown_computer",
            format!("{computer}이(가) 없거나 여럿입니다. computers list의 번호를 쓰세요."),
        )),
    }
}

fn table(facts: &Value) -> String {
    let mut rows = Vec::new();
    let mut add = |name: &Value, connected: bool, settings: &Value| {
        for setting in APP_SETTINGS {
            let held = &settings[setting.name];
            let from = match held["from"].as_str() {
                Some("computer") => "이 컴퓨터",
                Some("all") => "모든 컴퓨터",
                Some("default") => "기본값",
                // A server of another version.
                _ => continue,
            };
            let name = text(name) + if connected { "" } else { " (연결 끊김)" };
            rows.push(
                json!({"computer": name, "name": setting.name, "words": setting.words(),
                "value": said(&held["value"]), "from": from}),
            );
        }
    };
    add(&json!("모든 컴퓨터"), true, &facts["all"]);
    for row in facts["computers"].as_array().into_iter().flatten() {
        add(&row["name"], row["connected"] == true, &row["settings"]);
    }
    show::table(
        &[
            ("컴퓨터", &|row| text(&row["computer"])),
            ("설정", &|row| text(&row["name"])),
            ("값", &|row| text(&row["value"])),
            ("정한 곳", &|row| text(&row["from"])),
            ("뜻", &|row| text(&row["words"])),
        ],
        &rows,
    )
}

async fn change(
    server: &Server,
    computer: Option<&str>,
    settings: Map<String, Value>,
    out: &Out,
) -> Done {
    let mut body = json!({"request_id": Uuid::new_v4(), "settings": settings});
    if let Some(id) = computer {
        body["computer"] = id.into();
    }
    let facts = server
        .to(routes::APP_SETTINGS_CHANGE)
        .json(body)
        .done()
        .await?;
    out.tell(&facts, || table(&facts));
    Ok(())
}

async fn changes(
    server: &Server,
    computer: Option<&str>,
    setting: &AppSetting,
) -> Result<Vec<Value>, Failure> {
    let place = computer
        .map(|id| format!("&computer={id}"))
        .unwrap_or_default();
    let mut facts = server
        .to(routes::APP_SETTINGS_HISTORY)
        .query(&format!("?name={}{place}", setting.name))
        .done()
        .await?;
    match facts["changes"].take() {
        Value::Array(changes) => Ok(changes),
        _ => Ok(Vec::new()),
    }
}

pub(super) async fn run(server: &Server, command: AppSettings, out: &Out) -> Done {
    let facts = server.to(routes::APP_SETTINGS).done().await?;
    let id = |place: &Where| match &place.computer {
        Some(computer) => chosen(&facts, computer).map(|row| row["id"].as_str()),
        None => Ok(None),
    };
    match command {
        AppSettings::List => {
            out.tell(&facts, || table(&facts));
            Ok(())
        }
        AppSettings::Set { name, value, place } => {
            let setting = known(&name)?;
            let value = parsed(setting, &value)?;
            let settings = Map::from_iter([(setting.name.to_owned(), value)]);
            change(server, id(&place)?, settings, out).await
        }
        AppSettings::History { name, place } => {
            let changes = changes(server, id(&place)?, known(&name)?).await?;
            // Computers have names, and the record has their numbers.
            let by = |row: &Value| {
                let by = text(&row["by"]);
                chosen(&facts, &by).map_or(by, |row| text(&row["name"]))
            };
            out.tell(&json!({"changes": changes}), || {
                show::table(
                    &[
                        ("번호", &|row| text(&row["number"])),
                        ("값", &|row| said(&row["value"])),
                        ("때", &|row| text(&row["at"])),
                        ("바꾼 이", &by),
                    ],
                    &changes,
                )
            });
            Ok(())
        }
        AppSettings::Revert {
            name,
            number,
            place,
        } => {
            let setting = known(&name)?;
            let id = id(&place)?;
            let changes = changes(server, id, setting).await?;
            let there = changes
                .iter()
                .find(|row| row["number"] == number)
                .ok_or_else(|| {
                    refused(
                        "unknown_change",
                        format!("{number}번 변경이 최근 100개 안에 없습니다. history로 보세요."),
                    )
                })?;
            let settings = Map::from_iter([(setting.name.to_owned(), there["value"].clone())]);
            change(server, id, settings, out).await
        }
        AppSettings::Copy { from, to } => {
            let (from, to) = (chosen(&facts, &from)?, chosen(&facts, &to)?);
            // What the first one has not of its own, the other one gives up too.
            let settings = APP_SETTINGS
                .iter()
                .map(|setting| {
                    let held = &from["settings"][setting.name];
                    let own = held["from"] == "computer";
                    let value = if own {
                        held["value"].clone()
                    } else {
                        Value::Null
                    };
                    (setting.name.to_owned(), value)
                })
                .collect();
            change(server, to["id"].as_str(), settings, out).await
        }
    }
}
