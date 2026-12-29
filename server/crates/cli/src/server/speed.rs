//! What holds for all computers: how fast and at which hours they collect, and which photos
//! they save.
use super::{client::Server, routes};
use crate::{
    app::photos,
    outcome::{Done, Failure, Out},
    shared::{
        hours::{self, HoursChange, in_order},
        speed,
    },
};
use muselens_terminal::Consent;
use serde_json::{Map, Value, json};
use uuid::Uuid;

#[derive(clap::Args)]
pub(super) struct Speed {
    /// 하루 한도의 단계. slow는 보수, normal은 중간, fast는 공격적
    #[arg(value_parser = speed::NAMES)]
    speed: Option<String>,
    /// 오늘 센 포스트와 목록의 수를 처음부터 다시 세기. 한 시간 한도와, 요청이 막힌 뒤의 대기와
    /// 느려짐은 그대로입니다
    #[arg(long)]
    count_anew: bool,
    /// 잠시 풀어 둔 하루 한도를 다시 지키기
    #[arg(long)]
    day_limit: bool,
    #[command(flatten)]
    yes: Consent,
}

pub(super) async fn run(server: &Server, asked: Speed, out: &Out) -> Done {
    let mut facts = server.to(routes::SPEED).done().await?;
    let mut change = Map::new();
    if asked.count_anew {
        speed::agreed_anew(asked.yes, &facts)?;
        change.insert("count".into(), json!("anew"));
    }
    if asked.day_limit {
        change.insert("day".into(), json!("end"));
    }
    if let Some(speed) = asked.speed {
        change.insert("speed".into(), json!(speed));
    }
    if !change.is_empty() {
        facts = changed(server, routes::SPEED_CHANGE, json!(change)).await?;
    }
    out.tell(&facts, || speed::told(&facts));
    Ok(())
}

async fn changed(server: &Server, to: routes::Route, change: Value) -> Result<Value, Failure> {
    let body = json!({"request_id": Uuid::new_v4(), "change": change});
    server.to(to).json(body).done().await
}

pub(super) async fn hours(server: &Server, asked: HoursChange, out: &Out) -> Done {
    let HoursChange {
        windows,
        on,
        off,
        free_until,
        once,
        keep,
    } = asked;
    let mut change = Map::new();
    if on || off || !windows.is_empty() {
        let mut hours = json!({"on": !off});
        if !windows.is_empty() {
            hours["windows"] = in_order(windows);
        }
        change.insert("hours".into(), hours);
    }
    if let Some(until) = free_until.and_then(chrono::DateTime::from_timestamp_millis) {
        change.insert("free".into(), json!({"until": until.to_rfc3339()}));
    } else if once || keep {
        change.insert("free".into(), json!(if once { "once" } else { "end" }));
    }
    let facts = if change.is_empty() {
        server.to(routes::SPEED).done().await?
    } else {
        changed(server, routes::SPEED_CHANGE, json!(change)).await?
    };
    let hours = &facts["hours"];
    out.tell(hours, || hours::told(hours, &Value::Null));
    Ok(())
}

#[derive(clap::Args)]
pub(super) struct PhotoChoice {
    /// 저장할 사진
    #[arg(value_parser = ["any_trace", "person"])]
    choice: Option<String>,
    /// any_trace일 때 이 점수부터 저장하기. 0.01부터 확실한 사람의 점수 아래까지, 소수 셋째 자리까지
    #[arg(long, requires = "choice")]
    from: Option<f64>,
}

pub(super) async fn photo_choice(server: &Server, asked: PhotoChoice, out: &Out) -> Done {
    let line = photos::line(asked.choice.as_deref(), asked.from)?;
    let facts = match asked.choice {
        None => server.to(routes::PHOTO_CHOICE).done().await?,
        Some(choice) => {
            let mut change = json!({"choice": choice});
            if let Some(from) = line {
                change["any_trace_from"] = json!(from);
            }
            changed(server, routes::PHOTO_CHOICE_CHANGE, change).await?
        }
    };
    out.tell(&facts, || {
        format!(
            "{}\nany_trace는 {}점부터, person은 {}점부터 저장. 다음 수집부터 적용됩니다.",
            photos::chosen(&facts["choice"]),
            facts["any_trace_from"],
            facts["person_from"]
        )
    });
    Ok(())
}
