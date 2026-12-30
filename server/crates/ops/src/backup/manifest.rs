//! What a backup says about itself: which database it holds and which schema.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SchemaIdentity {
    pub epoch: String,
    pub baseline_version: i32,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LedgerRecord {
    pub version: i32,
    pub name: String,
    pub sha256: String,
}
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DatabaseState {
    pub database: String,
    pub server_address: String,
    pub server_port: u16,
    pub backup_role: String,
    pub schema_identity: Option<SchemaIdentity>,
    pub migration_ledger: Vec<LedgerRecord>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupManifest {
    pub format_version: u32,
    pub created_at: DateTime<Utc>,
    pub backup_file: String,
    pub backup_sha256: String,
    pub expected_baseline: LedgerRecord,
    pub database_state: DatabaseState,
    /// The key that the dump is locked to. It opens nothing. [`super::sealing`] has the format.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locked_to: Option<String>,
    /// The settings of the server, locked to the same key. [`super::kept_settings`] has them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub settings: Option<String>,
}
impl BackupManifest {
    /// A program from before the locked ones must not take one for damaged content.
    pub(super) fn version(locked_to: Option<&String>) -> u32 {
        if locked_to.is_some() {
            LOCKED_VERSION
        } else {
            MANIFEST_VERSION
        }
    }
    pub(super) fn known_version(&self) -> bool {
        self.format_version == Self::version(self.locked_to.as_ref())
    }
}
pub(super) const COMPACT_EPOCH: &str = "instagram-compact-1";
pub(super) fn compact_baseline() -> LedgerRecord {
    LedgerRecord {
        version: 1,
        name: "compact-library".into(),
        sha256: probes::compact_digest().into(),
    }
}
pub(super) const MANIFEST_VERSION: u32 = 2;
const LOCKED_VERSION: u32 = 3;
pub(super) fn validate_schema(state: &DatabaseState) -> Result<()> {
    if state
        .schema_identity
        .as_ref()
        .is_some_and(|identity| identity.epoch == COMPACT_EPOCH)
    {
        if state.backup_role == DatabaseRole::Backup.name()
            && state
                .schema_identity
                .as_ref()
                .is_some_and(|identity| identity.baseline_version == 1)
            && state.migration_ledger == vec![compact_baseline()]
        {
            return Ok(());
        }
        return Err(Error::conflict("The compact backup identity is invalid."));
    }
    Err(Error::conflict(
        "The compact backup requires its explicit family identity.",
    ))
}
pub(super) fn manifest_payload(manifest: &BackupManifest) -> Result<Vec<u8>> {
    let mut payload = serde_json::to_vec(manifest)
        .map_err(|_| Error::internal("The backup manifest could not be serialized."))?;
    payload.push(b'\n');
    Ok(payload)
}
