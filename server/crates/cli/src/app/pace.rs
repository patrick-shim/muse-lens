//! How fast and at which hours photos are collected.
use super::*;
use crate::shared::hours::{HoursChange, in_order};

#[derive(clap::Args)]
pub(super) struct SpeedChange {
    /// 하루 한도의 단계. slow는 보수, normal은 중간, fast는 공격적
    #[arg(value_parser = crate::shared::speed::NAMES)]
    speed: Option<String>,
    /// 이때까지만 24시간의 포스트 수를 제한하지 않기, 최대 24시간. 한 시간 한도와 요청이 막힌 뒤의
    /// 대기는 그대로입니다. 이 컴퓨터의 시간으로 적습니다. 예: "2026-01-31 13:00"
    #[arg(long, value_parser = crate::shared::time::written)]
    no_day_limit_until: Option<i64>,
    /// 다시 24시간 한도를 지키기
    #[arg(long, conflicts_with = "no_day_limit_until")]
    day_limit: bool,
    /// 오늘 센 포스트와 목록의 수를 처음부터 다시 세기. 한 시간 한도와, 요청이 막힌 뒤의 대기와
    /// 느려짐은 그대로입니다
    #[arg(long)]
    count_anew: bool,
    #[command(flatten)]
    yes: Consent,
}
impl App<'_> {
    pub(super) async fn speed(&self, change: SpeedChange) -> Done {
        let SpeedChange {
            speed,
            no_day_limit_until,
            day_limit,
            count_anew,
            yes,
        } = change;
        if count_anew {
            // Before anything is changed.
            let view = self.view().await?;
            crate::shared::speed::agreed_anew(yes, &view["speed"])?;
        }
        if let Some(speed) = speed {
            self.command(json!({"type": "speed", "speed": speed}))
                .await?;
        }
        if no_day_limit_until.is_some() || day_limit {
            let until = no_day_limit_until.map_or(json!("end"), |until| json!(until));
            self.command(json!({"type": "day-limit", "until": until}))
                .await?;
        }
        if count_anew {
            self.command(json!({"type": "count-anew"})).await?;
        }
        let view = self.view().await?;
        let speed = &view["speed"];
        if speed.is_null() {
            return Err(Failure::new(
                Exit::Refused,
                "not_known",
                "앱이 하루 한도를 아직 알지 못합니다. 서버에 연결된 뒤 다시 하세요.",
            ));
        }
        self.out.tell(speed, || crate::shared::speed::told(speed));
        Ok(())
    }
    pub(super) async fn hours(&self, change: HoursChange) -> Done {
        let HoursChange {
            windows,
            on,
            off,
            free_until,
            once,
            keep,
        } = change;
        // First, so that new hours do not count for a moment.
        let free = match free_until {
            Some(until) => json!(until),
            None if once => json!("once"),
            None if keep => json!("end"),
            None => Value::Null,
        };
        if !free.is_null() && !once {
            self.command(json!({"type": "free", "until": free})).await?;
        }
        if on || off || !windows.is_empty() {
            let mut change = json!({"type": "hours", "on": !off});
            if !windows.is_empty() {
                change["windows"] = in_order(windows);
            }
            self.command(change).await?;
        }
        if once {
            self.command(json!({"type": "free", "until": "once"}))
                .await?;
        }
        let view = self.view().await?;
        let hours = &view["speed"]["hours"];
        if hours.is_null() {
            return Err(Failure::new(
                Exit::Refused,
                "not_known",
                "받는 시간을 아직 알지 못합니다. 서버에 연결되었는지, 서버가 0.00.16 이상인지 확인하세요.",
            ));
        }
        self.out
            .tell(hours, || crate::shared::hours::told(hours, &view["run"]));
        Ok(())
    }
}
