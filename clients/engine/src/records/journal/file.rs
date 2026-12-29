//! The file of a run: read, checked and kept aside when a new run takes its place.
use super::*;

pub(super) fn hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}
pub(super) fn load(path: &Path) -> Result<State> {
    if let Err(e) = fs::symlink_metadata(path)
        && e.kind() == std::io::ErrorKind::NotFound
    {
        return Ok(State::default());
    }
    // Damaged, or of a newer version. Nothing on Instagram is wrong, and it stays as it is.
    parse_state(&bootstrap::read_regular(path, 1_048_576, true)?)
        .map_err(|_| Error::new(Kind::Bootstrap))
}
pub(crate) fn parse_state(bytes: &[u8]) -> Result<State> {
    let value = strict_json::parse(bytes, 1_048_576)?;
    let s: State = serde_json::from_value(value.clone()).map_err(|_| Error::new(Kind::Protocol))?;
    if s.version != 3 || s.records.len() > 1000 || (!s.records.is_empty() && s.campaign.is_none()) {
        return Err(Error::new(Kind::Protocol));
    }
    if let Some(c) = &s.campaign {
        if value["campaign"]["campaign_id"] != c.campaign_id.to_string()
            || !hash(&c.processing_model_manifest)
            || (c.exhausted && c.job.is_some())
            || c.profile_username.as_ref().is_some_and(|p| {
                muselens_core::names::profiles::normalize_username(p)
                    .ok()
                    .as_ref()
                    != Some(p)
            })
        {
            return Err(Error::new(Kind::Protocol));
        }
        if let Some(upgrade) = &c.processing_upgrade {
            upgrade.validate()?;
            upgrade.policy.validate()?;
            if upgrade.campaign_id != c.campaign_id
                || upgrade.model_manifest_sha256 != c.processing_model_manifest
                || upgrade.policy.model_manifest_sha256 != upgrade.model_manifest_sha256
            {
                return Err(Error::new(Kind::Protocol));
            }
        }
        if let Some(j) = &c.job
            && (value["campaign"]["job"]["job_id"] != j.job_id.to_string()
                || value["campaign"]["job"]["run_id"] != j.run_id.to_string()
                || !j.lease_expires_at.ends_with('Z')
                || DateTime::parse_from_rfc3339(&j.lease_expires_at).is_err()
                || j.resolution_intent
                    .as_deref()
                    .is_some_and(|i| i != "park_profile"))
        {
            return Err(Error::new(Kind::Protocol));
        }
    }
    let mut ids = BTreeSet::new();
    let mut digests = BTreeSet::new();
    for (index, r) in s.records.iter().enumerate() {
        ReceiptBinding::validate_operation(&r.operation, r.response_binding.as_ref())?;
        if !matches!(
            r.operation.as_str(),
            "post.seal" | "post.defer" | "post.skip" | "job.processing_upgrade"
        ) && value["records"][index].get("response_binding").is_some()
        {
            return Err(Error::new(Kind::Protocol));
        }
        if let Some(ReceiptBinding::ProcessingUpgrade(expected)) = &r.response_binding {
            let campaign = s
                .campaign
                .as_ref()
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            let job = campaign
                .job
                .as_ref()
                .ok_or_else(|| Error::new(Kind::Protocol))?;
            if s.records.len() != 1
                || expected.request.campaign_id != campaign.campaign_id
                || expected.request.previous_model_manifest_sha256
                    != campaign.processing_model_manifest
                || expected.job_id != job.job_id
                || expected.request.previous_run_id != job.run_id
                || r.run_identity != job.run_id
                || r.request_sha256 != digest("job.processing_upgrade", &expected.receipt()?)?
            {
                return Err(Error::new(Kind::Protocol));
            }
        }
        if value["records"][index]["request_id"] != r.request_id.to_string()
            || value["records"][index]["run_identity"] != r.run_identity.to_string()
            || !operation_valid(&r.operation)
            || !hash(&r.request_sha256)
            || r.created_at.len() > 64
            || DateTime::parse_from_rfc3339(&r.created_at).is_err()
            || !ids.insert(r.request_id)
            || !digests.insert((
                r.run_identity,
                r.operation.clone(),
                r.request_sha256.clone(),
            ))
        {
            return Err(Error::new(Kind::Protocol));
        }
    }
    Ok(s)
}
/// A partial archive is retained as evidence and never reused or overwritten.
pub(super) fn publish_archive(root: &Path, bytes: &[u8], identity: Uuid) -> Result<PathBuf> {
    let parent = Directory::open(
        root.parent().ok_or_else(|| Error::new(Kind::Bootstrap))?,
        false,
    )?;
    parent.private()?;
    let directory = Directory::open(root, true)?;
    directory.private()?;
    parent.sync()?;
    let name = format!("failed-{identity}.json");
    let name = std::ffi::OsStr::new(&name);
    let mut file = directory.create_file(name)?;
    file.write_all(bytes)
        .map_err(crate::base::error::filesystem)?;
    file.sync_all().map_err(crate::base::error::filesystem)?;
    file.seek(SeekFrom::Start(0))
        .map_err(crate::base::error::filesystem)?;
    let mut observed = Vec::new();
    Read::by_ref(&mut file)
        .take(1_048_577)
        .read_to_end(&mut observed)
        .map_err(crate::base::error::filesystem)?;
    if observed != bytes || FileStamp::of(&file)?.length() != bytes.len() as u64 {
        return Err(Error::new(Kind::Bootstrap));
    }
    directory.verify_file(name, &file, true)?;
    directory.sync()?;
    parent.verify()?;
    Ok(root.join(name))
}
pub(super) fn operation_valid(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 128
        && s.as_bytes()[0].is_ascii_lowercase()
        && s.bytes()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || b"._-".contains(&c))
}
