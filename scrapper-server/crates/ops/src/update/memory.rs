//! What the updater remembers between passes, so that a pass that was cut off at any
//! point can be put right by the next one.
use chrono::{DateTime, Utc};
use scrapper_core::{Error, Result, contracts::updates::UpdateProblem};
use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

const FILE: &str = "memory.json";
/// Refused releases that are remembered. A newer release makes the older ones irrelevant.
const REFUSALS: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Installed {
    pub version: String,
    pub build: i64,
}

/// A replacement that has begun.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Step {
    pub(super) from: Installed,
    pub(super) to: Installed,
    pub(super) database_before: String,
    pub(super) database_after: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Prepared {
    pub(super) build: i64,
    pub(super) backed_up: bool,
    pub(super) at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Noted {
    pub(super) problem: UpdateProblem,
    pub(super) build: Option<i64>,
}

/// New fields need a default: a new updater reads the memory of the one before it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Memory {
    pub installed: Installed,
    #[serde(default)]
    pub previous: Option<Installed>,
    #[serde(default)]
    pub(super) step: Option<Step>,
    #[serde(default)]
    pub(super) refused: Vec<i64>,
    #[serde(default)]
    pub(super) interrupted: Option<i64>,
    #[serde(default)]
    pub(super) prepared: Option<Prepared>,
    #[serde(default)]
    pub(super) problem: Option<Noted>,
    #[serde(default)]
    pub(super) apps: Option<i64>,
    #[serde(default)]
    pub(super) checked_at: Option<DateTime<Utc>>,
    /// The server was taken over and does not know this updater yet.
    #[serde(default)]
    pub(super) unannounced: bool,
    /// A build whose files were not the published ones, and when they were fetched.
    #[serde(default)]
    pub(super) mismatch: Option<(i64, DateTime<Utc>)>,
    /// Since when new work is held back for a build.
    #[serde(default)]
    pub(super) held: Option<(i64, DateTime<Utc>)>,
}

impl Memory {
    pub fn new(installed: Installed) -> Self {
        Self {
            installed,
            previous: None,
            step: None,
            refused: Vec::new(),
            interrupted: None,
            prepared: None,
            problem: None,
            apps: None,
            checked_at: None,
            unannounced: false,
            mismatch: None,
            held: None,
        }
    }
    /// For a server that was started without this updater.
    pub(super) fn adopting(installed: Installed) -> Self {
        Self {
            unannounced: true,
            ..Self::new(installed)
        }
    }
    pub fn load(folder: &Path) -> Result<Self> {
        let text = fs::read(folder.join(FILE)).map_err(|_| {
            Error::invalid("Updates are not set up here. Run `scrapper-ops update-adopt` first.")
        })?;
        serde_json::from_slice(&text)
            .map_err(|_| Error::invalid("The memory of the updater cannot be read."))
    }
    pub fn save(&self, folder: &Path) -> Result<()> {
        let text = serde_json::to_vec_pretty(self)
            .map_err(|_| Error::internal("The memory of the updater cannot be written."))?;
        scrapper_release::shelf::replace(folder, FILE, &text)
            .map_err(|_| Error::unavailable("The memory of the updater cannot be written."))
    }

    pub(super) fn report(&mut self, problem: UpdateProblem, build: Option<i64>) {
        self.problem = Some(Noted { problem, build });
    }
    /// Problems of the way to GitHub end when it answers. The others stay until a release
    /// was installed or refused for another reason.
    pub(super) fn forget_passing_problem(&mut self) {
        let passing = |noted: &Noted| {
            matches!(
                noted.problem,
                UpdateProblem::AccessRefused
                    | UpdateProblem::Unreachable
                    | UpdateProblem::NotGenuine
            )
        };
        self.problem.take_if(|noted| passing(noted));
    }
    pub(super) fn needs_help(&self) -> bool {
        self.problem
            .as_ref()
            .is_some_and(|noted| noted.problem == UpdateProblem::NeedsHelp)
    }
    pub(super) fn refuses(&self, build: i64) -> bool {
        self.refused.contains(&build)
    }
    pub(super) fn refuse(&mut self, build: i64, problem: UpdateProblem) {
        if !self.refuses(build) {
            self.refused.push(build);
        }
        let extra = self.refused.len().saturating_sub(REFUSALS);
        self.refused.drain(..extra);
        self.report(problem, Some(build));
    }
    pub(super) fn allow_again(&mut self, build: i64) {
        self.refused.retain(|refused| *refused != build);
        self.interrupted = None;
        self.problem = None;
    }
    pub(super) fn interrupted_before(&mut self, build: i64) -> bool {
        self.interrupted.replace(build) == Some(build)
    }
    pub(super) fn went_back(&mut self, step: &Step, problem: Option<UpdateProblem>) {
        self.step = None;
        match problem {
            Some(problem) => self.refuse(step.to.build, problem),
            None => self.problem = None,
        }
    }
    pub(super) fn finished(&mut self, step: &Step, stocked: bool) {
        self.previous = Some(step.from.clone());
        self.installed = step.to.clone();
        self.step = None;
        self.refused.clear();
        self.interrupted = None;
        self.prepared = None;
        self.mismatch = None;
        self.held = None;
        self.problem = None;
        if stocked {
            self.apps = Some(step.to.build);
        }
    }
    pub(super) fn kept(&self) -> Vec<i64> {
        [Some(&self.installed), self.previous.as_ref()]
            .into_iter()
            .flatten()
            .map(|installed| installed.build)
            .chain(self.apps)
            .collect()
    }
}
