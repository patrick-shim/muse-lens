//! What another computer is asked to do, and what became of it.
use super::show::text;
use crate::outcome::{Done, Exit, Failure, Out};
use serde_json::{Value, json};
use std::time::Duration;

/// A computer looks three times a minute, and the server gives an order up after a minute and a half.
const LOOKS: u32 = 60;
const EVERY: Duration = Duration::from_secs(2);

#[derive(clap::Subcommand)]
pub(crate) enum Order {
    /// 그 컴퓨터의 수집을 일시정지하기. 그 컴퓨터의 앱에서 누른 것과 같습니다
    Pause {
        /// 이름이나 번호. 앱이 켜져 있어야 합니다
        computer: String,
    },
    /// 일시정지한 컴퓨터가 이어서 하기. 받는 시간과 하루 한도는 그대로 지킵니다
    Resume {
        /// 이름이나 번호. 앱이 켜져 있어야 합니다
        computer: String,
    },
    /// 그 컴퓨터의 앱이 받아 둔 새 버전으로 지금 바꾸기. 하던 일은 멈췄다가 이어서 합니다
    Update {
        /// 이름이나 번호. 앱이 켜져 있어야 합니다
        computer: String,
    },
}
impl Order {
    /// The computer, and the order as the contract names it.
    pub(crate) fn parts(self) -> (String, &'static str) {
        match self {
            Self::Pause { computer } => (computer, "pause"),
            Self::Resume { computer } => (computer, "resume"),
            Self::Update { computer } => (computer, "update"),
        }
    }
}

/// Waits until the computer answered. `look` gives its row as it is now.
pub(crate) async fn answered(
    order: &str,
    out: &Out,
    look: impl AsyncFn() -> Result<Value, Failure>,
) -> Done {
    let mut row = look().await?;
    for _ in 0..LOOKS {
        if row["ordered"]["state"] != "waiting" {
            break;
        }
        tokio::time::sleep(EVERY).await;
        row = look().await?;
    }
    let (name, ordered) = (text(&row["name"]), &row["ordered"]);
    match ordered["state"].as_str() {
        Some("done") => {
            out.tell(
                &json!({"computer": row["id"], "ordered": ordered}),
                || match order {
                    "pause" => format!("{name}의 수집을 일시정지했습니다."),
                    "resume" => format!("{name}이(가) 이어서 합니다."),
                    _ => format!("{name}이(가) 새 버전으로 바꾸기 시작했습니다."),
                },
            );
            Ok(())
        }
        Some("refused") => Err(Failure::new(
            Exit::Refused,
            "order_refused",
            match ordered["words"].as_str() {
                Some(_) => format!("{name}이(가) 하지 못했습니다. {}", text(&ordered["words"])),
                None => format!("{name}이(가) 하지 못했습니다."),
            },
        )),
        _ => Err(Failure::new(
            Exit::Late,
            "order_unheard",
            format!(
                "{name}이(가) 제때 답하지 않았습니다. 시킨 일은 없어졌습니다. 앱이 켜져 있는지 보고 다시 해 주세요."
            ),
        )),
    }
}
