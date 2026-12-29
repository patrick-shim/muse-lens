//! The profiles that are collected.
use crate::Result;
use crate::contracts::agents::{AgentProfilesQuery, AgentProfilesResponse};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileRecord {
    pub id: i64,
    pub username: String,
    pub folder: Option<String>,
    pub enabled: bool,
    pub archived_at: Option<DateTime<Utc>>,
    pub display_order: Option<i64>,
    pub selection_weight: Option<i64>,
    pub overrides: Option<Value>,
    pub row_version: Option<i64>,
    pub created_at: String,
}
pub struct NewProfile<'a> {
    pub username: &'a str,
    pub folder: &'a str,
    pub enabled: bool,
    pub selection_weight: i64,
}
pub struct ProfileSettings<'a> {
    pub username: &'a str,
    pub folder: &'a str,
    pub enabled: bool,
    pub display_order: i64,
    pub selection_weight: i64,
    pub overrides: &'a Value,
    pub row_version: i64,
}
/// Optimistic identity for an explicitly selected managed registration.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileSelection {
    pub id: i64,
    pub row_version: i64,
}
pub fn validate_profile_selection(selection: &[ProfileSelection]) -> Result<()> {
    if selection.is_empty() || selection.len() > 1000 {
        return Err(crate::Error::invalid(
            "Select between 1 and 1000 managed profiles.",
        ));
    }
    let mut ids = std::collections::BTreeSet::new();
    for profile in selection {
        if profile.id < 1 || profile.row_version < 1 || !ids.insert(profile.id) {
            return Err(crate::Error::invalid(
                "Profile selection identities must be positive and unique.",
            ));
        }
    }
    Ok(())
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileDeletionCandidate {
    pub id: i64,
    pub username: String,
    pub row_version: i64,
    pub unfinished_jobs: u64,
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProfileDeletionPlan {
    pub profiles: Vec<ProfileDeletionCandidate>,
}
impl ProfileDeletionPlan {
    pub fn can_delete(&self) -> bool {
        !self.profiles.is_empty()
            && self
                .profiles
                .iter()
                .all(|profile| profile.unfinished_jobs == 0)
    }
}
#[async_trait]
pub trait Profiles: Send + Sync {
    async fn list_agent_profiles(
        &self,
        agent_id: Uuid,
        query: &AgentProfilesQuery,
    ) -> Result<AgentProfilesResponse>;
    async fn list_profiles(&self) -> Result<Vec<ProfileRecord>>;
    async fn create_profile(&self, input: NewProfile<'_>, actor: &str) -> Result<i64>;
    async fn update_profile_settings(
        &self,
        profile_id: i64,
        input: ProfileSettings<'_>,
        actor: &str,
    ) -> Result<()>;
    async fn archive_profile(&self, profile_id: i64, actor: &str) -> Result<()>;
    async fn plan_profile_deletion(
        &self,
        selection: &[ProfileSelection],
    ) -> Result<ProfileDeletionPlan>;
    async fn delete_profiles(&self, selection: &[ProfileSelection], actor: &str) -> Result<u64>;
}

#[cfg(test)]
mod profile_selection_tests {
    use super::*;

    #[test]
    fn managed_profile_deletion_selection_is_bounded_strict_and_unique() {
        let selected = ProfileSelection {
            id: 1,
            row_version: 2,
        };
        validate_profile_selection(&[selected]).unwrap();
        assert!(validate_profile_selection(&[]).is_err());
        assert!(validate_profile_selection(&[selected, selected]).is_err());
        assert!(validate_profile_selection(&[ProfileSelection { id: 0, ..selected }]).is_err());
        assert!(
            validate_profile_selection(&[ProfileSelection {
                row_version: 0,
                ..selected
            }])
            .is_err()
        );
        let maximum: Vec<_> = (1..=1000)
            .map(|id| ProfileSelection { id, row_version: 1 })
            .collect();
        validate_profile_selection(&maximum).unwrap();
        let mut overflow = maximum;
        overflow.push(ProfileSelection {
            id: 1001,
            row_version: 1,
        });
        assert!(validate_profile_selection(&overflow).is_err());
        assert!(
            serde_json::from_value::<ProfileSelection>(
                serde_json::json!({"id":1,"row_version":1,"can_delete":true})
            )
            .is_err()
        );
        assert!(
            serde_json::from_value::<ProfileSelection>(
                serde_json::json!({"id":1.5,"row_version":1})
            )
            .is_err()
        );
        let mut plan = ProfileDeletionPlan {
            profiles: vec![ProfileDeletionCandidate {
                id: 1,
                username: "fixture".into(),
                row_version: 1,
                unfinished_jobs: 0,
            }],
        };
        assert!(plan.can_delete());
        plan.profiles[0].unfinished_jobs = 1;
        assert!(!plan.can_delete());
        assert!(!ProfileDeletionPlan { profiles: vec![] }.can_delete());
    }
}
