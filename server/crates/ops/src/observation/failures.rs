//! What this observation refuses, as closed labels that never hold a stored value.
use super::*;

pub(super) fn database_failure(_: sqlx::Error) -> Error {
    Error::unavailable("The bounded read-only observation could not be completed.")
}
pub(super) fn metadata_failure() -> Error {
    Error::conflict("Stored observation facts do not satisfy their contract.")
}
#[derive(Clone, Copy)]
pub(super) enum ObservationStage {
    ConfigurationDigest,
    ProfileCounts,
    RetainedByteBinding,
    RetainedMediaObjectIdentity,
    RetainedByteSizeMismatch,
    RetainedSha256,
    RetainedSha512,
    RetainedBlake3,
    RetainedVersionCompleteness,
    RetainedObjectCompleteness,
    RetainedByteSize,
    RetainedInstanceConflict,
    RetainedInstanceCount,
}
pub(super) fn stage_failure(stage: ObservationStage) -> Error {
    let message = match stage {
        ObservationStage::ConfigurationDigest => "Observation refused: configuration_digest.",
        ObservationStage::ProfileCounts => "Observation refused: profile_counts.",
        ObservationStage::RetainedByteBinding => "Observation refused: retained_byte_binding.",
        ObservationStage::RetainedMediaObjectIdentity => {
            "Observation refused: retained_media_object_identity."
        }
        ObservationStage::RetainedByteSizeMismatch => {
            "Observation refused: retained_byte_size_mismatch."
        }
        ObservationStage::RetainedSha256 => "Observation refused: retained_sha256.",
        ObservationStage::RetainedSha512 => "Observation refused: retained_sha512.",
        ObservationStage::RetainedBlake3 => "Observation refused: retained_blake3.",
        ObservationStage::RetainedVersionCompleteness => {
            "Observation refused: retained_version_completeness."
        }
        ObservationStage::RetainedObjectCompleteness => {
            "Observation refused: retained_object_completeness."
        }
        ObservationStage::RetainedByteSize => "Observation refused: retained_byte_size.",
        ObservationStage::RetainedInstanceConflict => {
            "Observation refused: retained_instance_conflict."
        }
        ObservationStage::RetainedInstanceCount => "Observation refused: retained_instance_count.",
    };
    Error::conflict(message)
}
pub(super) fn retained_failure(predicate: &str) -> Error {
    stage_failure(match predicate {
        "media_object_identity" => ObservationStage::RetainedMediaObjectIdentity,
        "byte_size" => ObservationStage::RetainedByteSizeMismatch,
        "sha256" => ObservationStage::RetainedSha256,
        "sha512" => ObservationStage::RetainedSha512,
        "blake3" => ObservationStage::RetainedBlake3,
        "version_completeness" => ObservationStage::RetainedVersionCompleteness,
        "object_completeness" => ObservationStage::RetainedObjectCompleteness,
        _ => ObservationStage::RetainedByteBinding,
    })
}
