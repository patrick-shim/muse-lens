//! Browser observations and narrow exact-route mutation algorithms.
pub mod discovery;
mod entry;
mod grid;
mod links;
mod media;
mod navigation;
mod ownership;
mod pauses;
mod publication;
mod reasons;
pub mod scripts;
mod scrolling;
mod signature;
mod slides;
mod way_down;
pub mod workflow;
use crate::waiting::wake::Instant;
use crate::{
    app::pipe::NativePipe,
    base::{
        address,
        error::{Error, GridRouteRefusal, Kind, LocalOperation, RateLimitSource, Result},
        strict_json,
    },
    pace::{
        pacing::{Action, FREE_SCROLLS, FREE_WAY, LIST_POLL, LOADING_SIGN, Permit},
        settings::{self, Settings},
    },
    waiting::cancellation::Cancellation,
};
use address::canonical_url;
use entry::*;
pub use grid::validate_grid;
use grid::*;
use links::*;
use media::*;
use muselens_core::base::situations::News;
use muselens_core::contracts::discovery::MembershipState;
use navigation::*;
use ownership::*;
use pauses::*;
use publication::*;
use reasons::*;
use scrolling::*;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

pub struct Browser {
    pub pipe: Arc<NativePipe>,
    pub settings: Settings,
    generation: u64,
    closed: bool,
    provenance: Option<PostProvenance>,
    grid_position: Option<GridPositionHint>,
    post_grid_positions: BTreeMap<String, GridPositionHint>,
    post_grid_position_order: VecDeque<String>,
    observed_profile_count: Option<ObservedProfileCount>,
    grid_membership_diagnostics: BTreeMap<&'static str, u64>,
    /// An address was opened, so the page is no longer one that the owner left there.
    asked: AtomicBool,
    pacing_nanoseconds: AtomicU64,
    /// Scrolls down the list since its last rest.
    list_scrolls: u32,
    /// The height of the list and the place in it at its last counted scroll, and the scrolls
    /// since then.
    list_counted: (f64, f64, u32),
    permit: Mutex<Option<(Action, Permit)>>,
    load: Mutex<Option<Load>>,
    retained_document_available: AtomicBool,
    /// The app gave a page that has opened nothing yet, so there is nothing to read in it.
    begun_blank: bool,
    unhealthy: bool,
    cancellation: Cancellation,
}

impl Browser {
    pub async fn begin(
        pipe: Arc<NativePipe>,
        settings: Settings,
        cancellation: Cancellation,
    ) -> Result<Self> {
        let generation = pipe.next_generation();
        let mut b = Self {
            pipe,
            settings,
            generation,
            closed: false,
            provenance: None,
            grid_position: None,
            post_grid_positions: BTreeMap::new(),
            post_grid_position_order: VecDeque::new(),
            observed_profile_count: None,
            grid_membership_diagnostics: BTreeMap::new(),
            asked: AtomicBool::new(false),
            pacing_nanoseconds: AtomicU64::new(0),
            list_scrolls: 0,
            list_counted: (0.0, 0.0, 0),
            permit: Mutex::new(None),
            load: Mutex::new(None),
            retained_document_available: AtomicBool::new(true),
            begun_blank: false,
            unhealthy: false,
            cancellation,
        };
        let begun = b
            .command("begin", json!({"profile":b.settings.profile}))
            .await?;
        b.begun_blank = match begun.as_str() {
            "blank" => true,
            "ready" => false,
            _ => return Err(Error::new(Kind::Pipe)),
        };
        Ok(b)
    }
    pub async fn command(&self, op: &str, args: Value) -> Result<String> {
        self.cancellation.check()?;
        if self.closed {
            return Err(Error::new(Kind::Pipe));
        }
        if self.unhealthy && !matches!(op, "close" | "replace") {
            return Err(Error::new(Kind::EmptyDocument));
        }
        if !matches!(op, "begin" | "close")
            && (op != "evaluate" || args["script"] != *scripts::STATUS)
        {
            // A retained document belongs only to the invocation's initial
            // status reads, never to an already attempted browser operation.
            self.retained_document_available
                .store(false, Ordering::Relaxed);
        }
        if matches!(op, "navigate" | "reload") {
            // Everything but a post is the profile, whose list has limits of its own.
            let post = args["url"].as_str().is_none_or(|url| url.contains("/p/"));
            let action = if post {
                Action::Navigation
            } else {
                Action::Profile
            };
            self.action_pause(action).await?;
            self.admit(action).await?;
            self.begin_load(true);
        }
        let reply = self
            .pipe
            .request(
                self.generation,
                op,
                args,
                self.settings.automation.clamp(0.1, 600.0),
            )
            .await;
        if op == "navigate"
            && (reply.is_ok() || matches!(&reply, Err(error) if error.is_post_route_refused()))
        {
            // Both mean that the document of this address is there.
            self.asked.store(true, Ordering::Relaxed);
        }
        reply
    }
    async fn expect(&self, op: &str, args: Value, expected: &str) -> Result<()> {
        if self.command(op, args).await? != expected {
            return Err(Error::new(Kind::Pipe));
        }
        Ok(())
    }
    pub async fn evaluate(&self, script: &str) -> Result<String> {
        if script.trim().is_empty() {
            return Err(Error::new(Kind::Protocol));
        }
        self.command("evaluate", json!({"script":script})).await
    }
    pub fn is_unhealthy(&self) -> bool {
        self.unhealthy
    }
    /// Every script that opens a page, scrolls or changes a slide.
    async fn act(&self, action: Action, script: &str) -> Result<String> {
        self.admit(action).await?;
        if action == Action::Navigation {
            self.begin_load(false);
        }
        let reply = self.evaluate(script).await;
        if matches!(&reply, Ok(reply) if !matches!(reply.as_str(), "clicked" | "back_started")) {
            self.take_load();
        }
        reply
    }
    pub async fn json(&self, script: &str) -> Result<Value> {
        strict_json::parse(self.evaluate(script).await?.as_bytes(), 1_048_576)
    }
    pub async fn close(&mut self) -> Result<()> {
        if self.closed {
            return Ok(());
        }
        // Cleanup retains its acknowledgement even when ordinary browser work was cancelled.
        let result = self
            .pipe
            .request(
                self.generation,
                "close",
                json!({}),
                self.settings.automation.clamp(0.1, 600.0),
            )
            .await
            .and_then(|reply| {
                if reply == "closed" {
                    Ok(())
                } else {
                    Err(Error::new(Kind::Pipe))
                }
            });
        self.closed = true;
        self.provenance = None;
        self.grid_position = None;
        self.post_grid_positions.clear();
        self.post_grid_position_order.clear();
        self.observed_profile_count = None;
        result
    }
    pub async fn replace(&mut self) -> Result<()> {
        let previous = self.generation;
        self.generation = self.pipe.next_generation();
        self.provenance = None;
        self.grid_position = None;
        self.post_grid_positions.clear();
        self.post_grid_position_order.clear();
        self.expect(
            "replace",
            json!({"previous_generation":previous}),
            "replaced",
        )
        .await?;
        self.unhealthy = false;
        Ok(())
    }
    /// Campaign continuation has no post-entry capability yet. Restore only its
    /// selected profile, loading the new view before any evaluation is requested.
    pub async fn replace_and_load_profile(&mut self) -> Result<()> {
        let result = async {
            let expected = canonical_url(&address::profile(&self.settings.profile), false)?;
            if expected.contains("/p/") {
                return Err(Error::new(Kind::Validation));
            }
            self.replace().await?;
            let dwell_end = self.dwell_deadline(self.settings.navigation_delay);
            match self
                .expect("navigate", json!({"url":expected}), "started")
                .await
            {
                Ok(()) => {}
                Err(error) if error.kind == Kind::PipeTimeout => {
                    self.reconcile_navigation(&expected, error.clone()).await?;
                    return Err(error);
                }
                Err(error) => return Err(error),
            }
            // This continuation owns one replacement, with no nested retry or
            // replacement budget. The next member retains its own entry guards.
            self.ready(&expected).await?;
            self.remaining_dwell(dwell_end).await
        };
        result
            .await
            .map_err(|error: Error| error.at_local_operation(LocalOperation::PostNavigation))
    }
}
fn number(v: &Value, key: &str) -> Result<f64> {
    v[key]
        .as_f64()
        .filter(|v| v.is_finite() && *v >= 0.0 && *v <= 1e12)
        .ok_or_else(|| Error::new(Kind::Protocol))
}
#[cfg(all(test, unix))]
mod tests;
