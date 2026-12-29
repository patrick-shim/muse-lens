//! Immutable browser-only projection of a validated claimed policy.
use crate::{
    base::error::{Error, Kind, Result},
    pace::permits::Pace,
    records::journal::Journal,
    server::api::Mutation,
};
use muselens_core::contracts::jobs::ClaimResponse;
use serde_json::Value;
use std::sync::Arc;
#[derive(Clone)]
pub struct Settings {
    pub profile: String,
    pub scan_limit: usize,
    pub rescan: bool,
    pub speed: f64,
    pub action_pacing: crate::pace::pacing::ActionPacing,
    pub variation: f64,
    pub rhythm: String,
    pub navigation_delay: f64,
    pub scroll_delay: f64,
    pub post_delay: f64,
    pub carousel_delay: f64,
    pub automation: f64,
    pub navigation: f64,
    pub media: f64,
    pub download: f64,
    pub poll: f64,
    pub navigation_retries: u32,
    pub media_retries: u32,
    pub download_retries: u32,
    pub consecutive_failures: u32,
    pub backoff: f64,
    pub max_backoff: f64,
    pub max_scrolls: usize,
    pub max_slides: usize,
    pub idle_checks: usize,
    pub max_bytes: usize,
    pub content_types: Vec<String>,
}
impl Settings {
    pub fn from_job(job: &ClaimResponse, pace: Arc<Pace>) -> Result<Self> {
        let d = &job.configuration.document;
        let n = |s: &str, k: &str| {
            d[s][k]
                .as_f64()
                .filter(|n| n.is_finite() && *n >= 0.0)
                .ok_or_else(|| Error::new(Kind::Protocol))
        };
        let i = |s: &str, k: &str| d[s][k].as_u64().ok_or_else(|| Error::new(Kind::Protocol));
        let t = |s: &str, k: &str| {
            d[s][k]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| Error::new(Kind::Protocol))
        };
        let speed = n("browsing", "speed")?;
        Ok(Self {
            profile: job.profile.username.clone(),
            scan_limit: i("run", "scan_post_limit")? as usize,
            rescan: d["run"]["rescan"]
                .as_bool()
                .ok_or_else(|| Error::new(Kind::Protocol))?,
            speed,
            // Slower than normal is asked of the server, so all waits grow once. Nothing
            // is faster than the shared pace.
            action_pacing: crate::pace::pacing::ActionPacing::shared(pace, speed < 1.0),
            variation: n("browsing", "variation_fraction")?,
            rhythm: t("browsing", "rhythm")?,
            navigation_delay: n("browsing", "navigation_delay_seconds")?,
            scroll_delay: n("browsing", "scroll_delay_seconds")?,
            post_delay: n("browsing", "post_delay_seconds")?,
            carousel_delay: n("browsing", "carousel_delay_seconds")?,
            automation: n("timeouts", "automation_seconds")?,
            navigation: n("timeouts", "navigation_seconds")?,
            media: n("timeouts", "media_seconds")?,
            download: n("timeouts", "download_seconds")?,
            poll: n("timeouts", "poll_seconds")?,
            navigation_retries: i("retries", "navigation")? as u32,
            media_retries: i("retries", "media")? as u32,
            download_retries: i("retries", "download")? as u32,
            consecutive_failures: i("retries", "max_consecutive_post_failures")? as u32,
            backoff: n("retries", "backoff_seconds")?,
            max_backoff: n("retries", "max_backoff_seconds")?,
            max_scrolls: i("limits", "max_scrolls")? as usize,
            max_slides: i("limits", "max_carousel_slides")? as usize,
            idle_checks: i("limits", "scan_idle_checks")? as usize,
            max_bytes: i("upload", "max_bytes")? as usize,
            content_types: d["upload"]["accepted_content_types"]
                .as_array()
                .ok_or_else(|| Error::new(Kind::Protocol))?
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| Error::new(Kind::Protocol))
                })
                .collect::<Result<Vec<_>>>()?,
        })
    }
    pub fn fixture() -> Self {
        Self {
            profile: "fixture_profile".into(),
            scan_limit: 0,
            rescan: false,
            speed: 1.0,
            action_pacing: crate::pace::pacing::ActionPacing::disabled(),
            variation: 0.0,
            rhythm: "steady".into(),
            navigation_delay: 0.0,
            scroll_delay: 0.0,
            post_delay: 0.0,
            carousel_delay: 0.0,
            automation: 5.0,
            navigation: 5.0,
            media: 5.0,
            download: 5.0,
            poll: 0.1,
            navigation_retries: 0,
            media_retries: 0,
            download_retries: 0,
            consecutive_failures: 3,
            backoff: 0.0,
            max_backoff: 1.0,
            max_scrolls: 100,
            max_slides: 100,
            idle_checks: 3,
            max_bytes: 50 * 1024 * 1024,
            content_types: vec!["image/jpeg".into()],
        }
    }
}

/// A change that is asked for as often, and with such rests, as the policy of the job says.
pub fn mutation<'a>(
    journal: &'a Journal,
    job: &ClaimResponse,
    s: &Settings,
    operation: &'a str,
    receipt: &'a Value,
) -> Mutation<'a> {
    Mutation {
        journal,
        run: job.run_id,
        operation,
        receipt,
        attempts: s.download_retries + 1,
        backoff: s.backoff,
        max_backoff: s.max_backoff,
        guard: None,
        response_binding: None,
    }
}
