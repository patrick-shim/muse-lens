pub(super) const INTERN: &str = "WITH inserted AS (INSERT INTO library.settings(category,name,revision_no,schema_version,document,document_sha256,created_by,note,created_at)
 VALUES ('policy','download',library.next_history_id('instagram_control.config_revisions_revision_no_seq'),($1::jsonb->>'config_version')::integer,$1,$2,$3,$4,clock_timestamp())
 ON CONFLICT(document_sha256) WHERE category='policy' AND name='download' DO NOTHING
 RETURNING *) SELECT to_jsonb(inserted) FROM inserted";
pub(super) const FIND: &str = "SELECT to_jsonb(r) FROM library.settings r WHERE category='policy' AND name='download' AND document_sha256=$1";
pub(super) const BUSY: &str = "SELECT EXISTS(SELECT FROM library.job_runs WHERE state IN ('leased','running') AND lease_expires_at>transaction_timestamp())
 OR EXISTS(SELECT FROM library.processing_tasks WHERE kind IN ('publish','verify') AND state IN ('queued','leased','processing','publishing','retry_wait'))
 OR EXISTS(SELECT FROM library.processing_tasks u JOIN library.job_runs r ON r.id=u.run_id WHERE u.kind='upload'
 AND u.state='uploading' AND r.state IN ('leased','running') AND r.lease_expires_at>transaction_timestamp())";
pub(super) const CURRENT: &str = "SELECT id AS revision_id,document FROM library.settings WHERE category='policy' AND name='download' AND active FOR UPDATE";
pub(super) const LOCK: &str = "LOCK TABLE library.profiles IN SHARE ROW EXCLUSIVE MODE";
pub(super) const PROFILES: &str = "SELECT id AS profile_id,overrides FROM library.profiles WHERE settings_updated_at IS NOT NULL ORDER BY id FOR UPDATE";
pub(super) const UPGRADE: &str = "UPDATE library.profiles SET overrides=$1,row_version=row_version+1,updated_by=$2,settings_updated_at=clock_timestamp() WHERE id=$3 AND settings_updated_at IS NOT NULL";
pub(super) const ACTIVATE: &str = "SELECT library.activate_policy($1,$2)";
pub(super) const LIST: &str = "SELECT to_jsonb(r) FROM library.settings r WHERE category='policy' AND name='download' ORDER BY revision_no DESC";
pub(super) const ACTIVE_DOCUMENT: &str =
    "SELECT document FROM library.settings WHERE category='policy' AND name='download' AND active";
pub(super) const DOCUMENT: &str = "SELECT document FROM library.settings WHERE category='policy' AND name='download' AND id=$1 AND schema_version IN (4,5)";
pub(super) const OWN_VALUES: &str = "SELECT username::text,overrides FROM library.profiles WHERE settings_updated_at IS NOT NULL AND archived_at IS NULL AND deleted_at IS NULL ORDER BY id";
