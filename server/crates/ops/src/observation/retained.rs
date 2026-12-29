//! The files that are kept for a profile, and which of them the archive can be asked about.
use super::*;

#[derive(PartialEq, Eq, Serialize)]
pub(super) enum HashCompleteness {
    #[serde(rename = "complete_triple_hash")]
    Complete,
    #[serde(rename = "legacy_dual_hash")]
    HistoricalDual,
}
#[derive(PartialEq, Eq, Serialize)]
pub(super) struct StoredByteIdentity {
    pub(super) byte_size: u64,
    pub(super) sha256: String,
    pub(super) sha512: Option<String>,
    pub(super) blake3: String,
    pub(super) hash_completeness: HashCompleteness,
}
impl StoredByteIdentity {
    pub(super) fn new(
        byte_size: i64,
        sha256: String,
        sha512: Option<String>,
        blake3: String,
        completeness: &str,
    ) -> Result<Self> {
        let digest = |value: &str, length: usize| {
            value.len() == length
                && value
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        };
        let hash_completeness = match (completeness, sha512.as_deref()) {
            ("complete_triple_hash", Some(hash)) if digest(hash, 128) => HashCompleteness::Complete,
            ("legacy_dual_hash", None) => HashCompleteness::HistoricalDual,
            _ => return Err(stage_failure(ObservationStage::RetainedObjectCompleteness)),
        };
        if !digest(&sha256, 64) || !digest(&blake3, 64) {
            return Err(metadata_failure());
        }
        Ok(Self {
            byte_size: u64::try_from(byte_size)
                .map_err(|_| stage_failure(ObservationStage::RetainedByteSize))?,
            sha256,
            sha512,
            blake3,
            hash_completeness,
        })
    }
    pub(super) fn image_identity(&self) -> Result<ByteIdentity> {
        let identity = ByteIdentity {
            byte_size: self.byte_size,
            sha256: self.sha256.clone(),
            sha512: self.sha512.clone().ok_or_else(metadata_failure)?,
            blake3: self.blake3.clone(),
        };
        identity.validate()?;
        Ok(identity)
    }
}
pub(super) struct RetainedInstance {
    pub(super) identity: StoredByteIdentity,
    pub(super) directory: Option<String>,
    pub(super) filename: String,
    pub(super) has_photo: bool,
    pub(super) location: String,
}
pub(super) fn supported_archive_path(directory: Option<&str>, filename: &str) -> bool {
    directory.is_some_and(|directory| archive::relative_components(directory).is_ok())
        && validate_folder_component(filename).is_ok()
}

/// Every kept file once, and every link from a photo to its file.
pub(super) async fn retained_instances(
    tx: &mut Transaction<'_, Postgres>,
    profile_id: i64,
    counts: &mut BTreeMap<String, u64>,
) -> Result<(BTreeMap<i64, RetainedInstance>, Vec<Value>)> {
    let retained = sqlx::query(include_str!(
        "../../../../operations/sql/observation/compact/retained.sql"
    ))
    .bind(profile_id)
    .bind(i64::try_from(MAX_ROWS + 1).map_err(|_| metadata_failure())?)
    .fetch_all(&mut **tx)
    .await
    .map_err(database_failure)?;
    bounded(retained.len(), MAX_ROWS)?;
    let mut instances: BTreeMap<i64, RetainedInstance> = BTreeMap::new();
    let mut links = Vec::with_capacity(retained.len());
    counts.insert("retained_complete_version_links".into(), 0);
    counts.insert("retained_historical_dual_hash_links".into(), 0);
    for row in retained {
        let valid: Option<bool> = row.try_get("binding_valid").map_err(database_failure)?;
        let location: String = row
            .try_get("storage_location_key")
            .map_err(database_failure)?;
        if valid != Some(true) {
            return Err(retained_failure(
                &row.try_get::<String, _>("binding_failure")
                    .map_err(database_failure)?,
            ));
        }
        let instance: i64 = row.try_get("file_instance_id").map_err(database_failure)?;
        let byte_size: i64 = row.try_get("byte_size").map_err(database_failure)?;
        let object_completeness: String = row
            .try_get("object_completeness")
            .map_err(database_failure)?;
        let identity = StoredByteIdentity::new(
            byte_size,
            row.try_get("sha256").map_err(database_failure)?,
            row.try_get("sha512").map_err(database_failure)?,
            row.try_get("blake3").map_err(database_failure)?,
            &object_completeness,
        )?;
        let has_photo = match row
            .try_get::<String, _>("asset_kind")
            .map_err(database_failure)?
            .as_str()
        {
            "photo" => true,
            "video" | "unknown" => false,
            _ => return Err(metadata_failure()),
        };
        let completeness: String = row
            .try_get("version_completeness")
            .map_err(database_failure)?;
        match completeness.as_str() {
            "complete_triple_hash" => increment(counts, "retained_complete_version_links")?,
            "legacy_dual_hash" => increment(counts, "retained_historical_dual_hash_links")?,
            _ => return Err(stage_failure(ObservationStage::RetainedVersionCompleteness)),
        }
        let declared_version: Value = row
            .try_get("declared_version_identity")
            .map_err(database_failure)?;
        let directory: Option<String> = row
            .try_get("relative_directory")
            .map_err(database_failure)?;
        let filename: String = row.try_get("filename").map_err(database_failure)?;
        let path_sha = canonical::sha256(&json!([directory, filename]))?;
        links.push(json!([
            row.try_get::<i64, _>("version_id")
                .map_err(database_failure)?,
            row.try_get::<i64, _>("asset_id")
                .map_err(database_failure)?,
            row.try_get::<i64, _>("post_id").map_err(database_failure)?,
            row.try_get::<i32, _>("slide_index")
                .map_err(database_failure)?,
            instance,
            row.try_get::<i64, _>("media_object_id")
                .map_err(database_failure)?,
            canonical::sha256(&identity)?,
            canonical::sha256(&declared_version)?,
            canonical::sha256(&location)?,
            path_sha
        ]));
        if let Some(previous) = instances.get_mut(&instance) {
            if previous.identity != identity
                || previous.directory != directory
                || previous.filename != filename
                || previous.location != location
            {
                return Err(stage_failure(ObservationStage::RetainedInstanceConflict));
            }
            previous.has_photo |= has_photo;
        } else {
            instances.insert(
                instance,
                RetainedInstance {
                    directory,
                    filename,
                    identity,
                    has_photo,
                    location,
                },
            );
        }
    }
    if counts.get("retained_instances")
        != Some(&u64::try_from(instances.len()).map_err(|_| metadata_failure())?)
    {
        return Err(stage_failure(ObservationStage::RetainedInstanceCount));
    }
    Ok((instances, links))
}

/// Leaves out, and counts, what the archive reader cannot prove.
pub(super) fn archive_candidates(
    instances: BTreeMap<i64, RetainedInstance>,
    location: &str,
    counts: &mut BTreeMap<String, u64>,
) -> Result<Vec<archive::ArchiveCandidate>> {
    for key in [
        "retained_complete_catalog_instances",
        "retained_incomplete_catalog_instances",
        "retained_foreign_location_instances",
        "archive_excluded_incomplete_instances",
        "archive_excluded_non_photo_instances",
        "archive_excluded_out_of_bound_instances",
        "archive_excluded_unsupported_path_instances",
        "archive_candidate_instances",
    ] {
        counts.insert(key.into(), 0);
    }
    let mut candidates = Vec::new();
    for (instance, stored) in instances {
        let incomplete = stored.identity.hash_completeness == HashCompleteness::HistoricalDual;
        increment(
            counts,
            if incomplete {
                "retained_incomplete_catalog_instances"
            } else {
                "retained_complete_catalog_instances"
            },
        )?;
        if stored.location != location {
            increment(counts, "retained_foreign_location_instances")?;
            continue;
        }
        if incomplete {
            increment(counts, "archive_excluded_incomplete_instances")?;
            continue;
        }
        if !stored.has_photo {
            increment(counts, "archive_excluded_non_photo_instances")?;
            continue;
        }
        if !(1..=muselens_core::photos::media::MAX_IMAGE_BYTES).contains(&stored.identity.byte_size)
        {
            increment(counts, "archive_excluded_out_of_bound_instances")?;
            continue;
        }
        if !supported_archive_path(stored.directory.as_deref(), &stored.filename) {
            increment(counts, "archive_excluded_unsupported_path_instances")?;
            continue;
        }
        candidates.push(archive::ArchiveCandidate {
            file_instance_id: instance,
            relative_directory: stored.directory.ok_or_else(metadata_failure)?,
            filename: stored.filename,
            identity: stored.identity.image_identity()?,
        });
        increment(counts, "archive_candidate_instances")?;
    }
    Ok(candidates)
}
