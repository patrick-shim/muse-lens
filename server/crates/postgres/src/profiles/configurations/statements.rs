pub(super) const INTERN: &str = "WITH inserted AS (INSERT INTO library.settings(category,name,revision_no,schema_version,document,document_sha256,created_by,note,created_at)
 VALUES ('policy','download',library.next_history_id('instagram_control.config_revisions_revision_no_seq'),($1::jsonb->>'config_version')::integer,$1,$2,$3,$4,clock_timestamp())
 ON CONFLICT(document_sha256) WHERE category='policy' AND name='download' DO NOTHING
 RETURNING *) SELECT to_jsonb(inserted) FROM inserted";
pub(super) const FIND: &str = "SELECT to_jsonb(r) FROM library.settings r WHERE category='policy' AND name='download' AND document_sha256=$1";
pub(super) const CURRENT: &str = "SELECT id AS revision_id,document FROM library.settings WHERE category='policy' AND name='download' AND active FOR UPDATE";
pub(crate) const LOCK_PROFILES: &str = "LOCK TABLE library.profiles IN SHARE ROW EXCLUSIVE MODE";
pub(super) const ACTIVATE: &str = "SELECT library.activate_policy($1,$2)";
pub(super) const LIST: &str = "SELECT to_jsonb(r) FROM library.settings r WHERE category='policy' AND name='download' ORDER BY revision_no DESC";
pub(super) const ACTIVE_DOCUMENT: &str =
    "SELECT document FROM library.settings WHERE category='policy' AND name='download' AND active";
pub(super) const DOCUMENT: &str = "SELECT document FROM library.settings WHERE category='policy' AND name='download' AND id=$1 AND schema_version IN (4,5)";
pub(super) const OWN_VALUES: &str = "SELECT username::text,overrides FROM library.profiles WHERE settings_updated_at IS NOT NULL AND archived_at IS NULL AND deleted_at IS NULL ORDER BY id";
