//! The phones that are notified. Only a phone itself can allow it, so none is added here.
use super::{client::Server, routes};
use crate::{
    outcome::{Done, Exit, Failure, Out, agreed},
    shared::show::{self, text},
};
use muselens_terminal::Consent;
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(clap::Subcommand)]
pub(super) enum Phones {
    /// 알림을 받는 기기
    List,
    /// 시험 알림 보내기
    Try {
        /// 이름이나 번호
        phone: String,
    },
    /// 이 기기로 더 알리지 않기
    Remove {
        /// 이름이나 번호
        phone: String,
        #[command(flatten)]
        yes: Consent,
    },
}

pub(super) async fn run(server: &Server, command: Phones, out: &Out) -> Done {
    let facts = server.to(routes::PHONES).done().await?;
    let phones = facts["phones"].as_array().map_or(&[][..], Vec::as_slice);
    let change = async |route, phone: &Value| {
        server
            .to(route)
            .id(phone["id"].as_str().unwrap_or_default())
            .json(json!({"request_id": Uuid::new_v4()}))
            .done()
            .await
    };
    match command {
        Phones::List => out.tell(&json!({"phones": phones}), || {
            show::table(
                &[
                    ("이름", &|row| text(&row["name"])),
                    ("켠 때", &|row| text(&row["added_at"])),
                    ("마지막 알림", &|row| text(&row["reached_at"])),
                    ("상태", &|row| {
                        let failed = row["failed"] == true;
                        if failed {
                            "마지막 알림이 가지 않음"
                        } else {
                            "정상"
                        }
                        .to_owned()
                    }),
                    ("번호", &|row| text(&row["id"])),
                ],
                phones,
            )
        }),
        Phones::Try { phone } => {
            let phone = known(phones, &phone)?;
            change(routes::PHONE_TRY, phone).await?;
            out.tell(&json!({"tried": phone["id"]}), || {
                format!("{}(으)로 시험 알림을 보냈습니다.", text(&phone["name"]))
            });
        }
        Phones::Remove { phone, yes } => {
            let phone = known(phones, &phone)?;
            let name = text(&phone["name"]);
            agreed(
                yes,
                format!("{name}(으)로 더 알리지 않습니다."),
                json!({"phone": phone}),
            )?;
            change(routes::PHONE_REMOVE, phone).await?;
            out.tell(&json!({"removed": phone["id"]}), || {
                format!("{name}(으)로 더 알리지 않습니다.")
            });
        }
    }
    Ok(())
}

fn known<'a>(phones: &'a [Value], wanted: &str) -> Result<&'a Value, Failure> {
    let found: Vec<_> = phones
        .iter()
        .filter(|row| row["name"] == wanted || row["id"] == wanted)
        .collect();
    match found[..] {
        [one] => Ok(one),
        _ => Err(Failure::new(
            Exit::Refused,
            "unknown_phone",
            format!(
                "알림을 받는 기기 가운데 {wanted}이(가) 없거나 여럿입니다. 여럿이면 번호로 고르세요."
            ),
        )),
    }
}
