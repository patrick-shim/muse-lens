//! A batch keeps a stable scan cursor. Each photo gets a fresh destination
//! and its own pinned settings revision before any server claim.
use super::*;
use crate::caption_routing::{Target, discover};
use std::time::Instant;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct AutomaticRouting {
    enabled: bool,
    threshold: Option<u32>,
    targets: Vec<ApprovedTarget>,
}
#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct ApprovedTarget {
    id: usize,
    origin: String,
    model: String,
    digest: String,
    approved: bool,
}
pub(super) enum BatchRoutes {
    Manual(String),
    Automatic {
        targets: Vec<Target>,
        threshold: Option<u32>,
        deferred: [Option<Instant>; 3],
    },
}
impl BatchRoutes {
    pub(super) fn new(batch: &Batch) -> Result<Self> {
        match (&batch.settings, &batch.automatic) {
            (Some(s), None) => {
                if !s.endpoint()?.1 && batch.approved_endpoint.as_ref() != Some(&s.endpoint) {
                    return Err(Failure::ConsentRequired);
                }
                Ok(Self::Manual(s.key()?))
            }
            (None, Some(a))
                if Decoder::CHECKS_CAPTIONS
                    && a.enabled
                    && a.targets.len() == 3
                    && batch.approved_endpoint.is_none()
                    && batch.key.is_none()
                    && a.threshold.is_none_or(|s| (1..=300).contains(&s))
                    && a.targets.iter().enumerate().all(|(id, t)| id == t.id) =>
            {
                let targets: Vec<_> = a
                    .targets
                    .iter()
                    .filter(|t| t.approved)
                    .map(|t| Target {
                        id: t.id,
                        origin: t.origin.clone(),
                        model: t.model.clone(),
                        digest: t.digest.clone(),
                    })
                    .collect();
                if targets.is_empty() {
                    return Err(Failure::ConsentRequired);
                }
                Ok(Self::Automatic {
                    targets,
                    threshold: a.threshold,
                    deferred: [None; 3],
                })
            }
            _ => Err(Failure::InvalidSettings),
        }
    }
    pub(super) fn cursor(&self) -> Result<String> {
        match self {
            Self::Manual(revision) => Ok(revision.clone()),
            Self::Automatic { targets, .. } => Ok(hex::encode(Sha256::digest(
                serde_json::to_vec(&(scrapper_core::training::REVISION, targets))
                    .map_err(|_| Failure::InvalidSettings)?,
            ))),
        }
    }
    pub(super) async fn next(&self, root: &Path) -> Result<Option<Target>> {
        let Self::Automatic {
            targets,
            threshold,
            deferred,
        } = self
        else {
            return Ok(None);
        };
        let plan = discover(root, targets, *threshold).await;
        plan.order
            .into_iter()
            .filter(|&id| id < 3 && deferred[id].is_none_or(|at| at <= Instant::now()))
            .find_map(|id| targets.iter().find(|t| t.id == id).cloned())
            .map(Some)
            .ok_or(Failure::TemporarilyUnavailable)
    }
    pub(super) fn defer(&mut self, id: usize) {
        if let Self::Automatic { deferred, .. } = self
            && let Some(slot) = deferred.get_mut(id)
        {
            *slot = Some(Instant::now() + Duration::from_secs(30));
        }
    }
    pub(super) fn settings(target: &Target) -> Settings {
        let endpoint = format!("{}/api/chat", target.origin);
        Settings {
            provider: Provider::Ollama,
            model: target.model.clone(),
            approved_ollama: Some(endpoint.clone()),
            endpoint,
            prompt: LORA_PROMPT.into(),
            prompt_revision: scrapper_core::training::REVISION.into(),
            max_attempts: 3,
            timeout_seconds: 300,
        }
    }
}
