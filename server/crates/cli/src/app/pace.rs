//! How fast and at which hours photos are collected.
use super::*;
use crate::shared::hours::{HoursChange, in_order};
use muselens_language::say;

#[derive(clap::Args)]
pub(super) struct SpeedChange {
    /// Level of the daily limit: slow is careful, normal is medium, fast is aggressive
    #[arg(value_parser = crate::shared::speed::NAMES)]
    speed: Option<String>,
    /// Do not limit the posts of 24 hours until then, 24 hours at most. The limit of an hour
    /// and the waiting after a refusal stay as they are. In the time of this computer, for
    /// example "2026-01-31 13:00"
    #[arg(long, value_parser = crate::shared::time::written)]
    no_day_limit_until: Option<i64>,
    /// Keep the limit of 24 hours again
    #[arg(long, conflicts_with = "no_day_limit_until")]
    day_limit: bool,
    /// Count the posts and lists of today anew. The limit of an hour, and the waiting and
    /// slowing down after a refusal, stay as they are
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
                say!(
                    "The app does not know the daily limit yet. Try again once it is connected to the server."
                ),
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
                say!(
                    "The collecting hours are not known yet. Check that it is connected to the server and that the server has version 0.00.16 or later."
                ),
            ));
        }
        self.out
            .tell(hours, || crate::shared::hours::told(hours, &view["run"]));
        Ok(())
    }
}
