//! The recorded form of the audited first-video kind corrections.
use crate::{
    Error, Result,
    names::profiles::normalize_username,
    photos::media::{ByteIdentity, MAX_CAROUSEL_ASSETS},
};
use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CarouselVideoKind {
    Video,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FailedCarouselBinding {
    pub campaign_id: Uuid,
    pub job_id: Uuid,
    pub agent_id: Uuid,
    pub run_id: Uuid,
    pub fence_generation: i64,
}

/// Operator-attested result of one independently fresh, owned traversal.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CarouselKindTraversal {
    pub traversal_id: Uuid,
    pub first_kind: CarouselVideoKind,
    pub stable_key: String,
    pub final_count: i32,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CorrectCarouselKindRequest {
    pub request_id: Uuid,
    pub profile_username: String,
    pub shortcode: String,
    pub actor: String,
    pub reason: String,
    pub failed_job: FailedCarouselBinding,
    pub first_photo_asset_id: i64,
    pub first_photo_version_id: i64,
    pub retained_file_instance_id: i64,
    pub retained_photo: ByteIdentity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub legacy_archive_location: Option<String>,
    pub traversals: [CarouselKindTraversal; 2],
}

impl CorrectCarouselKindRequest {
    pub fn validate(&self) -> Result<()> {
        let stable_key = format!("instagram:{}:0001", self.shortcode);
        let [first, second] = &self.traversals;
        let job = &self.failed_job;
        if self.request_id.is_nil()
            || normalize_username(&self.profile_username)? != self.profile_username
            || self.shortcode.is_empty()
            || self.shortcode.len() > 64
            || !self
                .shortcode
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"_-".contains(&byte))
            || self.actor.is_empty()
            || self.actor.len() > 128
            || self.actor.trim() != self.actor
            || self.actor.chars().any(char::is_control)
            || self.reason != "legacy_photo_live_video"
            || job.campaign_id.is_nil()
            || job.job_id.is_nil()
            || job.agent_id.is_nil()
            || job.run_id.is_nil()
            || job.fence_generation < 1
            || self.first_photo_asset_id < 1
            || self.first_photo_version_id < 1
            || self.retained_file_instance_id < 1
            || self
                .legacy_archive_location
                .as_deref()
                .is_some_and(|location| location != "instagram-legacy-unresolved")
            || first.traversal_id.is_nil()
            || second.traversal_id.is_nil()
            || first.traversal_id == second.traversal_id
            || first.stable_key != stable_key
            || second.stable_key != stable_key
            || first.final_count != second.final_count
            || !(2..=MAX_CAROUSEL_ASSETS as i32).contains(&first.final_count)
        {
            return Err(Error::invalid(
                "The carousel kind correction intent is invalid.",
            ));
        }
        self.retained_photo.validate()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn kind_correction_requires_two_independent_exact_video_traversals() {
        let mut document = json!({
            "request_id": Uuid::new_v4(),
            "profile_username": "owned.fixture",
            "shortcode": "KindFixture",
            "actor": "fixture-operator",
            "reason": "legacy_photo_live_video",
            "failed_job": {
                "campaign_id": Uuid::new_v4(), "job_id": Uuid::new_v4(),
                "agent_id": Uuid::new_v4(), "run_id": Uuid::new_v4(), "fence_generation": 4
            },
            "first_photo_asset_id": 1, "first_photo_version_id": 2, "retained_file_instance_id": 3,
            "retained_photo": {
                "byte_size": 20, "sha256": "a".repeat(64), "sha512": "b".repeat(128), "blake3": "c".repeat(64)
            },
            "legacy_archive_location": "instagram-legacy-unresolved",
            "traversals": [
                {"traversal_id": Uuid::new_v4(), "first_kind": "video", "stable_key": "instagram:KindFixture:0001", "final_count": 12},
                {"traversal_id": Uuid::new_v4(), "first_kind": "video", "stable_key": "instagram:KindFixture:0001", "final_count": 12}
            ]
        });
        let valid = |value| {
            serde_json::from_value::<CorrectCarouselKindRequest>(value)
                .is_ok_and(|request| request.validate().is_ok())
        };
        assert!(valid(document.clone()));
        for (pointer, rejected) in [
            (
                "/traversals/1/traversal_id",
                document["traversals"][0]["traversal_id"].clone(),
            ),
            ("/traversals/1/first_kind", json!("photo")),
            (
                "/traversals/1/stable_key",
                json!("instagram:KindFixture:0002"),
            ),
            ("/traversals/1/final_count", json!(13)),
            ("/failed_job/fence_generation", json!(0)),
            ("/retained_photo/sha512", json!(null)),
            ("/first_photo_version_id", json!(0)),
            ("/legacy_archive_location", json!("unrelated-archive")),
        ] {
            let mut candidate = document.clone();
            *candidate.pointer_mut(pointer).unwrap() = rejected;
            assert!(!valid(candidate), "{pointer}");
        }
        document["traversals"].as_array_mut().unwrap().pop();
        assert!(!valid(document));
    }
}
