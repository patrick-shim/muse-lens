//! What the updater on the server's host tells the server, and what the screens show of it.
use super::Timestamp;
use crate::base::contract::Contract;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

/// Where the update of the server stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    /// Nothing newer is published.
    UpToDate,
    /// A newer release is being fetched and checked.
    Fetching,
    /// The release changes the database, so the owner has to agree.
    WaitingForOwner,
    /// Ready. New work is held back until the running work ended.
    WaitingForWork,
    /// Backing up, replacing and checking.
    Installing,
}

/// What needs the owner's attention. Every one of them leaves a working server except
/// `needs_help`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum UpdateProblem {
    /// GitHub refuses the access key: it is missing, ended or lacks the repository.
    AccessRefused,
    /// GitHub did not answer. Tried again by itself.
    Unreachable,
    /// The release is not signed with the known key or a file differs from it.
    NotGenuine,
    /// The release cannot be installed over the present one.
    NotFitting,
    /// The backup before the change failed, so nothing was changed.
    BackupFailed,
    /// The new version did not work and the previous one runs again.
    WentBack,
    /// Neither version could be started.
    NeedsHelp,
}

/// A release that is not installed yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct NextRelease {
    pub version: String,
    pub build: i64,
    /// What changed, in Korean, one line each.
    pub notes: Vec<String>,
    /// The same in English, if the release has it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub notes_en: Vec<String>,
    /// It changes the database, which is installed only after the owner agreed.
    pub changes_database: bool,
}

/// A version of the app that the server is getting ready and cannot give out yet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ComingApp {
    pub version: String,
    pub build: i64,
}

/// Written by the updater, read by the server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    /// Changes with every sign of life of the updater.
    pub seen_at: Timestamp,
    /// The last time GitHub answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<Timestamp>,
    pub state: UpdateState,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<NextRelease>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<UpdateProblem>,
    /// The build that a problem is about.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem_build: Option<i64>,
    /// The build whose packages the apps may have.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apps: Option<i64>,
    /// What the apps get once the work of this pass is done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coming: Option<ComingApp>,
}

/// Seconds without a sign of life after which the updater counts as not running. New work
/// is never held back for an updater that stopped.
pub const UPDATER_SILENT: i64 = 15 * 60;

impl UpdateStatus {
    pub fn alive(&self, now: &Timestamp) -> bool {
        (now.0 - self.seen_at.0).num_seconds().abs() < UPDATER_SILENT
    }
    /// Whether new collection work waits so that the update can begin.
    pub fn holds_work(&self, now: &Timestamp) -> bool {
        self.alive(now)
            && matches!(
                self.state,
                UpdateState::WaitingForWork | UpdateState::Installing
            )
    }
}

/// `GET /web/v1/update`: the version of this server and its next one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct ServerUpdate {
    pub version: String,
    pub build: i64,
    /// When this server was made.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub made: Option<Timestamp>,
    /// The version of the database that this server works with.
    pub database: i64,
    /// Updates are set up and the updater gave a sign of life lately.
    pub automatic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub checked_at: Option<Timestamp>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state: Option<UpdateState>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next: Option<NextRelease>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub problem: Option<UpdateProblem>,
}

/// `POST /web/v1/update/agree`: the build that the page showed. It also asks for another
/// try of a release that did not work.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AgreeToUpdate {
    pub request_id: uuid::Uuid,
    pub build: i64,
}

/// A signed release as published. The app checks it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct OfferedUpdate {
    pub build: i64,
    pub manifest: String,
    pub signature: String,
}

/// `GET /api/v1/updates`: what an app has to know about new versions. Later servers may
/// add fields, so an app ignores what it does not know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, JsonSchema)]
pub struct AppUpdates {
    /// The server waits for a pause to replace itself. The app stops at the next post,
    /// gives its job back and claims again.
    pub make_way: bool,
    /// The release that this server belongs to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offered: Option<OfferedUpdate>,
    /// A newer one is on its way, so the present app is not the latest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coming: Option<ComingApp>,
    /// What the server speaks. Left out by a server from before the number.
    #[serde(default)]
    pub contract: Contract,
}

/// Apps that know [`AppUpdates`] and the refusal of a claim with `server_updating` say so
/// in their capabilities under this name. Others go on as if there was no update, which
/// then waits until they end by themselves.
pub const CAPABILITY: &str = "server_update_contracts";
pub use crate::base::situations::SERVER_UPDATING;
/// A claim of an app that has to be updated before it may work again.
pub const APP_TOO_OLD: &str = "client_update_required";
