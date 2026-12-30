//! The connected computers, and those that ask to be connected.
use super::{client::Server, files, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    shared::{
        computer_name,
        orders::{self, Order},
        show::{self, text},
    },
};
use muselens_terminal::Consent;
use serde_json::{Value, json};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(clap::Subcommand)]
pub(super) enum Computers {
    /// 연결된 컴퓨터
    List,
    /// 연결을 기다리는 컴퓨터와 그 화면의 여섯 자리 번호
    Waiting,
    /// 기다리는 컴퓨터를 연결하기. 그 컴퓨터의 화면에 보이는 번호와 같은지 먼저 확인합니다
    Accept {
        /// 그 컴퓨터의 화면에 보이는 여섯 자리 번호
        digits: String,
        /// 전에 연결했던 이 컴퓨터로 잇거나 이 컴퓨터를 대신하기: 이름이나 번호. 묶음과 설정이
        /// 이어지고, 옛 컴퓨터는 더 연결되지 않습니다
        #[arg(long, value_name = "컴퓨터", conflicts_with = "new")]
        same: Option<String>,
        /// 같은 이름이 있어도 새 컴퓨터로 더하기
        #[arg(long)]
        new: bool,
    },
    /// 기다리는 컴퓨터를 거절하기
    Decline {
        /// 여섯 자리 번호
        digits: String,
    },
    /// 새 컴퓨터에 설치할 앱을 파일로 저장
    Installer {
        /// 어느 시스템의 앱인지
        #[arg(value_parser = ["macos", "windows"])]
        system: String,
        /// 저장할 파일
        file: PathBuf,
        /// 이미 있는 파일을 바꾸기
        #[arg(long)]
        replace: bool,
    },
    /// 주소 대신 쓸 일회용 연결 코드 만들기
    Code {
        /// 어느 컴퓨터에 쓸 것인지 적어 두는 말
        #[arg(long, default_value = "")]
        label: String,
        /// 몇 분 동안 쓸 수 있는지
        #[arg(long, value_name = "분", default_value_t = 15, value_parser = clap::value_parser!(u32).range(1..=1440))]
        minutes: u32,
    },
    /// 이름 바꾸기. 서버 화면과 모든 앱에 이 이름으로 보입니다
    Edit {
        /// 지금 이름이나 번호
        computer: String,
        /// 새 이름, 64자까지. 다른 컴퓨터가 쓰는 이름은 쓸 수 없습니다
        #[arg(long, value_name = "이름", value_parser = computer_name)]
        rename: String,
    },
    #[command(flatten)]
    Order(Order),
    /// 연결 끊기. 다시 쓰려면 그 컴퓨터의 앱에서 다시 연결합니다
    Revoke {
        /// 이름이나 번호
        computer: String,
        /// 그 컴퓨터의 묶음을 이 컴퓨터로 옮기기: 이름이나 번호
        #[arg(long, value_name = "컴퓨터", conflicts_with = "sets_end")]
        sets_to: Option<String>,
        /// 그 컴퓨터의 묶음을 없애기. 어느 컴퓨터나 그 프로필을 고를 수 있습니다. 둘 다 적지
        /// 않으면 묶음은 남고, 나중에 다시 이 명령으로 정할 수 있습니다
        #[arg(long)]
        sets_end: bool,
        #[command(flatten)]
        yes: Consent,
    },
}

fn rows(facts: &Value) -> &[Value] {
    facts.as_array().map_or(&[], Vec::as_slice)
}
/// The one computer that `wanted` names.
fn known<'a>(
    computers: impl Iterator<Item = &'a Value>,
    wanted: &str,
) -> Result<&'a Value, Failure> {
    let known: Vec<_> = computers
        .filter(|row| row["name"] == wanted || row["id"] == wanted)
        .collect();
    let [known] = known[..] else {
        return Err(Failure::new(
            Exit::Refused,
            "unknown_computer",
            format!("컴퓨터 가운데 {wanted}이(가) 없거나 여럿입니다."),
        ));
    };
    Ok(known)
}
/// The one computer whose screen shows this number.
fn asking<'a>(facts: &'a Value, digits: &str) -> Result<&'a Value, Failure> {
    let digits: String = digits.chars().filter(|c| !c.is_whitespace()).collect();
    let waiting: Vec<_> = rows(&facts["waiting"])
        .iter()
        .filter(|row| row["digits"] == digits.as_str())
        .collect();
    let [waiting] = waiting[..] else {
        return Err(Failure::new(
            Exit::Refused,
            "unknown_request",
            "이 번호로 기다리는 컴퓨터가 없습니다. 번호가 다르면 수락하지 마세요.",
        ));
    };
    Ok(waiting)
}
fn listed(facts: &Value) -> String {
    show::table(
        &[
            ("이름", &|row| text(&row["name"])),
            ("번호", &|row| text(&row["id"])),
            ("시스템", &|row| text(&row["os_name"])),
            ("앱", &|row| text(&row["app_version"])),
            ("연결됨", &|row| text(&row["connected"])),
            ("지금", &|row| text(&row["said"]["words"])),
            ("묶음", &|row| text(&row["sets"])),
            ("마지막", &|row| match &row["last_seen"] {
                // It was accepted and never came, as one that gave up while the server was away.
                Value::Null => "아직 온 적 없음".into(),
                seen => text(seen),
            }),
        ],
        rows(&facts["computers"]),
    )
}
fn waiting(facts: &Value) -> String {
    let address = format!("앱에 넣을 주소: {}", text(&facts["address"]));
    if rows(&facts["waiting"]).is_empty() {
        return format!("{address}\n기다리는 컴퓨터가 없습니다.");
    }
    let table = show::table(
        &[
            ("번호", &|row| text(&row["digits"])),
            ("이름", &|row| text(&row["name"])),
            ("시스템", &|row| text(&row["os_name"])),
            ("전에 연결한 이름", &|row| {
                text(&row["known"]["name"])
            }),
            ("언제까지", &|row| text(&row["until"])),
        ],
        rows(&facts["waiting"]),
    );
    format!("{address}\n{table}")
}

/// Asks a connected computer for something, and tells what became of it.
async fn order(server: &Server, facts: &Value, wish: Order, out: &Out) -> Done {
    let (computer, order) = wish.parts();
    let connected = rows(&facts["computers"])
        .iter()
        .filter(|row| row["connected"] == true);
    let id = known(connected, &computer)?["id"].clone();
    let body = json!({"request_id": Uuid::new_v4(), "order": order});
    server
        .to(routes::COMPUTER_ORDER)
        .id(id.as_str().unwrap_or_default())
        .json(body)
        .done()
        .await?;
    orders::answered(order, out, async || {
        let facts = server.to(routes::COMPUTERS).done().await?;
        let row = rows(&facts["computers"]).iter().find(|row| row["id"] == id);
        Ok(row.cloned().unwrap_or_default())
    })
    .await
}

pub(super) async fn run(server: &Server, command: Computers, out: &Out) -> Done {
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
    let facts = server.to(routes::COMPUTERS).done().await?;
    let once = || json!({"request_id": Uuid::new_v4()});
    let id = |row: &Value, name: &str| row[name].as_str().unwrap_or_default().to_owned();
    match command {
        Computers::List => out.tell(&facts, || listed(&facts)),
        Computers::Waiting => out.tell(&facts, || waiting(&facts)),
        Computers::Installer {
            system,
            file,
            replace,
        } => {
            let offered = rows(&facts["installers"])
                .iter()
                .find(|row| row["os_name"] == system.as_str());
            let Some(offered) = offered else {
                return Err(Failure::new(
                    Exit::Refused,
                    "no_installer",
                    "서버에 이 시스템의 설치 파일이 없습니다. 게시한 버전을 서버가 받은 뒤에 생깁니다.",
                ));
            };
            let asked = server
                .to(routes::COMPUTER_INSTALLER)
                .id(&id(offered, "file"));
            let bytes = files::keep(asked, &file, replace).await?;
            let (shown, version) = (file.display().to_string(), &offered["version"]);
            out.tell(
                &json!({"system": system, "version": version, "file": shown, "bytes": bytes}),
                || format!("앱 {}을(를) 저장했습니다: {shown}", text(version)),
            );
        }
        Computers::Accept { digits, same, new } => {
            let asked = asking(&facts, &digits)?;
            let mut body = once();
            if let Some(same) = same {
                body["same"] = known(rows(&facts["computers"]).iter(), &same)?["id"].clone();
            } else if !new && !asked["known"].is_null() && asked["known"]["same_machine"] != true {
                let name = text(&asked["known"]["name"]);
                return Err(Failure::new(
                    Exit::Owner,
                    "same_or_new",
                    format!(
                        "전에 {name}(으)로 연결한 컴퓨터가 있습니다. 같은 컴퓨터면 --same '{name}', 다른 컴퓨터면 --new를 붙여 주세요."
                    ),
                ));
            }
            let again = asked["known"]["same_machine"] == true && body["same"].is_null();
            let facts = server
                .to(routes::COMPUTER_ACCEPT)
                .id(&id(asked, "request"))
                .json(body)
                .done()
                .await?;
            out.tell(&facts, || {
                let name = text(&asked["name"]);
                if again {
                    return format!(
                        "{name}은(는) 전에 연결한 그 컴퓨터입니다. 묶음과 설정을 이어서 연결했습니다."
                    );
                }
                format!("{name}을(를) 연결했습니다.")
            });
        }
        Computers::Decline { digits } => {
            let asked = asking(&facts, &digits)?;
            let facts = server
                .to(routes::COMPUTER_DECLINE)
                .id(&id(asked, "request"))
                .json(once())
                .done()
                .await?;
            out.tell(&facts, || {
                format!("{}을(를) 거절했습니다.", text(&asked["name"]))
            });
        }
        Computers::Edit { computer, rename } => {
            let connected = rows(&facts["computers"])
                .iter()
                .filter(|row| row["connected"] == true);
            let known = known(connected, &computer)?;
            let mut body = once();
            body["name"] = json!(rename);
            let facts = server
                .to(routes::COMPUTER_NAME)
                .id(&id(known, "id"))
                .json(body)
                .done()
                .await?;
            out.tell(&facts, || {
                format!(
                    "{}의 이름을 {}(으)로 바꿨습니다.",
                    text(&known["name"]),
                    show::clean(&rename)
                )
            });
        }
        Computers::Order(wish) => order(server, &facts, wish, out).await?,
        Computers::Revoke {
            computer,
            sets_to,
            sets_end,
            yes,
        } => {
            let all = || rows(&facts["computers"]).iter();
            let connected = || all().filter(|row| row["connected"] == true);
            let mut body = once();
            if let Some(to) = &sets_to {
                body["sets_to"] = known(connected(), to)?["id"].clone();
            } else if sets_end {
                body["sets_end"] = json!(true);
            }
            // The sets of one that was disconnected before can still be given away.
            let known = if sets_end || sets_to.is_some() {
                known(all(), &computer)?
            } else {
                known(connected(), &computer)?
            };
            agreed(
                yes,
                format!("{}의 연결을 끊습니다.", text(&known["name"])),
                json!({"computer": known}),
            )?;
            server
                .to(routes::COMPUTER_DISCONNECT)
                .id(&id(known, "id"))
                .json(body)
                .done()
                .await?;
            out.tell(&json!({"revoked": known["id"]}), || {
                format!("{}의 연결을 끊었습니다.", text(&known["name"]))
            });
        }
        Computers::Code { .. } => {}
    }
    Ok(())
}
