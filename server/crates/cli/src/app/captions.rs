//! `app captions`: the computers that write captions, and what they could not write.
use super::App;
use crate::{
    outcome::{Done, Exit, Failure},
    shared::show::{self, text},
};
use muselens_core::base::situations::Situation;
use serde_json::{Value, json};

#[derive(clap::Subcommand)]
pub(super) enum Captions {
    /// 컴퓨터와 상태
    Show,
    /// 이 컴퓨터에서 처음 시작하기: Ollama를 찾고 캡션 프로그램을 설치해 켭니다
    Setup {
        /// 쓸 모델. 적지 않으면 이 컴퓨터에 가장 맞는 것
        #[arg(long)]
        model: Option<String>,
    },
    /// 컴퓨터 넣기
    Save {
        /// 자리 0, 1, 2
        #[arg(value_parser = clap::value_parser!(u8).range(0..=2))]
        slot: u8,
        /// http://이름:포트
        #[arg(long)]
        address: String,
        /// 쓸 모델
        #[arg(long)]
        model: String,
    },
    /// 컴퓨터 빼기
    Remove {
        /// 자리 0, 1, 2
        #[arg(value_parser = clap::value_parser!(u8).range(0..=2))]
        slot: u8,
    },
    /// 서버의 설정에 있지만 아직 쓰지 않는 컴퓨터를 쓰고, 그 컴퓨터로 사진을 보내기
    Accept {
        /// show가 보여 주는 주소
        address: String,
    },
    /// 그 컴퓨터를 쓰지 않고 설정에서도 빼기
    Decline {
        /// show가 보여 주는 주소
        address: String,
    },
    /// 사진 한 장에 이 시간(초)보다 오래 걸리면 다른 컴퓨터 쓰기
    Limit {
        /// 초
        #[arg(value_parser = clap::value_parser!(u16).range(1..=300), required_unless_present = "none")]
        seconds: Option<u16>,
        /// 한계 없음
        #[arg(long, conflicts_with = "seconds")]
        none: bool,
    },
    /// 누가 쓸지: auto는 앱이 고르고, own은 이 컴퓨터만, chosen은 적은 자리만 그 순서로
    Choice {
        /// 누가 쓸지
        #[arg(value_parser = ["auto", "own", "chosen"])]
        mode: String,
        /// chosen일 때 쓸 자리. 예: 1,0
        #[arg(long, value_delimiter = ',', value_parser = clap::value_parser!(u8).range(0..=3),
            required_if_eq("mode", "chosen"))]
        order: Vec<u8>,
    },
    /// 컴퓨터에 이름 붙이기. 이름을 적지 않으면 붙인 이름을 지웁니다
    Name {
        /// 자리. show에 있습니다
        slot: u8,
        /// 붙일 이름
        name: Option<String>,
    },
    /// 컴퓨터를 지금 다시 재기
    Check,
    /// 상태 다시 읽기
    Refresh,
    /// 캡션을 쓰지 못한 사진을 다시 써 보기. 사진 번호를 적지 않으면 모두
    Retry {
        /// show의 "사진" 번호
        #[arg(value_parser = clap::value_parser!(i64).range(1..))]
        photos: Vec<i64>,
    },
}

impl App<'_> {
    pub(super) async fn captions(&self, command: Captions) -> Done {
        match command {
            Captions::Show => {}
            Captions::Setup { model } => {
                let mut command = json!({"type": "caption-setup"});
                if let Some(model) = model {
                    command["model"] = json!(model);
                }
                self.command(command).await?;
            }
            Captions::Save {
                slot,
                address,
                model,
            } => {
                self.command(
                    json!({"type": "caption-save", "slot": slot, "address": address,
                    "model": model}),
                )
                .await?;
            }
            Captions::Remove { slot } => {
                self.command(json!({"type": "caption-remove", "slot": slot}))
                    .await?;
            }
            Captions::Accept { address } => {
                let view = self.view().await?;
                // With the model that `show` tells, as another one may come any time.
                let model = view["engine"]["captionOffers"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .find(|offer| offer["address"] == address.as_str())
                    .map(|offer| &offer["model"])
                    .ok_or_else(|| {
                        let why = "그런 주소의 컴퓨터가 없습니다. captions show로 보세요.";
                        Failure::new(Exit::Refused, "not_found", why)
                    })?;
                self.command(json!({"type": "caption-accept", "address": address, "model": model}))
                    .await?;
            }
            Captions::Decline { address } => {
                self.command(json!({"type": "caption-decline", "address": address}))
                    .await?;
            }
            Captions::Limit { seconds, .. } => {
                self.command(json!({"type": "caption-limit", "seconds": seconds}))
                    .await?;
            }
            Captions::Choice { mode, order } => {
                self.command(json!({"type": "caption-choice", "mode": mode, "order": order}))
                    .await?;
            }
            Captions::Name { slot, name } => {
                let view = self.view().await?;
                let computers = view["engine"]["captions"]["computers"].as_array();
                let address = computers
                    .into_iter()
                    .flatten()
                    .find(|computer| computer["slot"] == slot && computer["address"] != "")
                    .map(|computer| &computer["address"])
                    .ok_or_else(|| {
                        Failure::new(Exit::Refused, "not_found", "그 자리에 컴퓨터가 없습니다.")
                    })?;
                let name = name.unwrap_or_default();
                self.command(json!({"type": "caption-name", "address": address, "name": name}))
                    .await?;
            }
            Captions::Check => self.command(json!({"type": "caption-check"})).await?,
            Captions::Refresh => self.command(json!({"type": "caption-refresh"})).await?,
            Captions::Retry { photos } => {
                let photos = (!photos.is_empty()).then_some(photos);
                self.command(json!({"type": "caption-retry", "photos": photos}))
                    .await?;
            }
        }
        let mut view = self.view().await?;
        let known = |view: &Value| {
            ["captions", "captionSetup"]
                .iter()
                .any(|part| view["engine"][part].is_object())
        };
        // Before the first setup the app looks for what is here only when it is asked, which the
        // screen does by itself.
        if !known(&view) {
            self.command(json!({"type": "caption-refresh"})).await?;
            view = self.view().await?;
        }
        let captions = &view["engine"]["captions"];
        let setup = &view["engine"]["captionSetup"];
        let offers = &view["engine"]["captionOffers"];
        let told = |mut facts: Value| {
            if offers.is_array() {
                facts["offers"] = offers.clone();
            }
            facts
        };
        if captions.is_null() && setup.is_object() {
            let facts = told(json!({"setup": setup}));
            self.out.tell(&facts, || first(setup) + &offered(offers));
            return Ok(());
        }
        if captions.is_null() {
            return Err(Failure::new(
                Exit::Refused,
                "not_known",
                "앱이 캡션 컴퓨터를 아직 알지 못합니다. 서버에 연결된 뒤 다시 하세요.",
            ));
        }
        self.out.tell(&told(captions.clone()), || {
            let rows = captions["computers"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            show::table(
                &[
                    ("자리", &|row| text(&row["slot"])),
                    ("이름", &|row| text(&row["name"])),
                    ("주소", &|row| text(&row["address"])),
                    ("모델", &|row| text(&row["model"])),
                    ("상태", &|row| text(&row["status"])),
                    ("순서", &|row| text(&row["place"])),
                ],
                &rows,
            ) + &using(captions)
                + &format!(
                    "누가: {}\n한계(초): {}\n기다리는 사진: {}\n캡션을 쓰지 못한 사진: {}\n",
                    text(&captions["mode"]),
                    text(&captions["limit"]),
                    text(&captions["waiting"]),
                    text(&captions["given_up_total"])
                )
                + &given_up(captions)
                + &no_server(captions)
                + &offered(offers)
        });
        Ok(())
    }
}

/// The computer that writes now, or is next, with its model.
fn using(captions: &Value) -> String {
    super::watch::caption_use(captions)
        .map(|words| format!("지금: {words}\n"))
        .unwrap_or_default()
}

/// The computers of the setting that this app does not use yet.
fn offered(offers: &Value) -> String {
    let Some(offers) = offers.as_array().filter(|offers| !offers.is_empty()) else {
        return String::new();
    };
    let lines: String = offers
        .iter()
        .map(|offer| {
            let [name, address, model] = ["name", "address", "model"].map(|key| text(&offer[key]));
            format!("  {address} (이름 {name}, 모델 {model})\n")
        })
        .collect();
    format!(
        "서버의 설정에 있지만 아직 쓰지 않는 컴퓨터나 모델:\n{lines}쓰려면 `muselens app captions accept 주소`, 쓰지 않으려면 `decline 주소`\n"
    )
}

/// What the first setup found, and how to begin.
fn first(setup: &Value) -> String {
    if let Some(missing) = setup["state"].as_str().and_then(Situation::named) {
        let words = missing.words();
        return format!("{}. {}\n", words.title, words.here().unwrap_or_default());
    }
    let models: Vec<_> = setup["models"].as_array().into_iter().flatten().collect();
    format!(
        "아직 시작하지 않았습니다. `muselens app captions setup`으로 시작하세요.\n쓸 수 있는 모델: {}\n",
        models.into_iter().map(text).collect::<Vec<_>>().join(", ")
    )
}

/// The program that writes captions cannot reach the server.
fn no_server(captions: &Value) -> String {
    if captions["no_server"] != true {
        return String::new();
    }
    let words = Situation::CaptionsNoServer.words();
    let you_can = words.here().unwrap_or_default();
    format!("{}. {} {you_can}\n", words.title, words.doing)
}

/// The photos that no computer could write a caption for, each with its reason.
fn given_up(captions: &Value) -> String {
    let rows = captions["given_up"].as_array().cloned().unwrap_or_default();
    if rows.is_empty() {
        return String::new();
    }
    show::table(
        &[
            ("사진", &|row| text(&row["id"])),
            ("이유", &|row| text(&row["reason"])),
            ("마지막 글", &|row| text(&row["text"])),
        ],
        &rows,
    )
}
