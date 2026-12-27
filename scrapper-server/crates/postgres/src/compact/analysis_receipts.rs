pub(super) const STANDALONE: &str = "SELECT current_database()='instagram_scrapper_db'";
pub(super) const PREVIOUS: &str = "SELECT current_database()='instagram_scrapper_db' AS dedicated,* FROM library.receipts WHERE kind='asset' AND job_id=$1 AND asset_id=$2 FOR UPDATE";
pub(super) const TOUCH: &str = "UPDATE library.receipts SET last_run_id=$1,updated_at=clock_timestamp()WHERE kind='asset' AND id=$2 RETURNING *";
pub(super) const CREATE: &str = "INSERT INTO library.receipts(kind,created_at,updated_at,id,job_id,asset_id,agent_id,created_run_id,last_run_id,descriptor,descriptor_sha256,byte_size,sha256,sha512,blake3,state)VALUES('asset',clock_timestamp(),clock_timestamp(),$1,$2,$3,$4,$5,$5,$6,$7,$8,$9,$10,$11,$12)RETURNING *";
pub(super) const EVIDENCE: &str = "INSERT INTO library.events(event_type,source_key,receipt_id,occurred_at,detail)
 VALUES('verification',jsonb_build_array($1::uuid)::text,$2,clock_timestamp(),jsonb_build_object('id',$1::uuid,'origin','client_reported',
 'byte_size',$3::bigint,'sha256',$4::text,'sha512',$5::text,'blake3',$6::text,'evidence','{}'::jsonb))";
pub(super) const LOCK: &str = "SELECT * FROM library.receipts WHERE kind='asset' AND id=$1 AND job_id=$2 AND asset_id=$3 AND agent_id=$4 FOR UPDATE";
pub(super) const SKIPPED: &str = "SELECT EXISTS(SELECT 1 FROM library.job_posts states
             JOIN library.post_photos assets ON assets.post_id=states.post_id
             WHERE states.job_id=$1 AND assets.id=$2 AND states.job_state='acquisition_skipped')";
pub(super) const REPORT: &str = "SELECT id AS receipt_id,analysis->>'report_sha256' AS report_sha256 FROM library.receipts WHERE kind='asset' AND report_id=$1";
pub(super) const SAVE_REPORT: &str = "UPDATE library.receipts SET report_id=$1,analysis=jsonb_build_object('agent_id',$3::uuid,'run_id',$4::uuid,
 'fence_generation',$5::bigint,'contract_version',1,'policy_sha256',$6::text,'model_manifest_sha256',$7::text,
 'report',$8::jsonb,'report_sha256',$9::text,'created_at',clock_timestamp())
 WHERE id=$2 AND agent_id=$3 AND kind='asset' AND report_id IS NULL AND analysis IS NULL";
pub(super) const LINK: &str = "UPDATE library.receipts SET last_run_id=$2,updated_at=clock_timestamp()WHERE kind='asset' AND id=$3 AND report_id=$1";
pub(super) const PENDING: &str =
    "UPDATE library.receipts SET state=$1,verification_origin=$2 WHERE kind='asset' AND id=$3";
pub(super) const ENQUEUE: &str = "INSERT INTO library.processing_tasks(id,kind,receipt_id,state,not_before,attempt_number,fence_generation)
 VALUES($1,'verify',$2,'queued',clock_timestamp(),0,0)
 ON CONFLICT(receipt_id) WHERE kind='verify' DO UPDATE SET state='queued',not_before=clock_timestamp(),
 worker_id=NULL,lease_token_sha256=NULL,lease_expires_at=NULL,finished_at=NULL,error_type=NULL,error_message=NULL";
pub(super) const INFO: &str = "SELECT jobs.profile_snapshot,jobs.storage_location_key,posts.shortcode,assets.stable_key,assets.source_host,assets.source_path,assets.source_url_sha256,assets.response_metadata->>'response_content_type' AS response_content_type FROM library.jobs jobs JOIN library.post_photos assets ON assets.id=$1 JOIN library.posts posts ON posts.id=assets.post_id WHERE jobs.id=$2";
pub(super) const TERMINAL: &str = "UPDATE library.receipts SET state=$1,verification_origin=$2,terminal_at=clock_timestamp()WHERE kind='asset' AND id=$3";
pub(super) const GET: &str = "SELECT * FROM library.receipts WHERE kind='asset' AND id=$1";
pub(super) const OWNED: &str =
    "SELECT * FROM library.receipts WHERE kind='asset' AND id=$1 AND job_id=$2 AND agent_id=$3";
pub(super) const PINNED: &str = "SELECT jobs.execution_contract,jobs.state,runs.resolved_config,jobs.browser_sealed_at FROM library.jobs jobs JOIN library.job_runs runs ON runs.id=$1 AND runs.job_id=jobs.id WHERE jobs.id=$2";
