pub(super) const DIAGNOSTICS: &str = "SELECT current_database()='instagram_scrapper_db' AS standalone,
 EXISTS(SELECT FROM pg_catalog.pg_stat_ssl WHERE pid=pg_backend_pid() AND ssl) AS encrypted,
 (SELECT revision_no::integer FROM library.settings WHERE id=-3 AND category='deployment' AND name='schema' AND active) AS revision,
 (SELECT max(last_seen_at) FROM library.clients WHERE kind='worker' AND enabled) AS last_seen";
pub(super) const LIST: &str = "SELECT to_jsonb(r) FROM (SELECT location_key AS storage_location_key,archive_uuid,enabled,scanner_source_id,
 scanner_relative_prefix,verification_status,last_verified_at,updated_by,updated_at,display_name AS location_name,location_kind
 FROM library.storage_roots WHERE archive_uuid IS NOT NULL ORDER BY location_key) r";
pub(super) const LOCATIONS: &str = "SELECT to_jsonb(record)FROM(SELECT location_key,display_name,location_kind FROM library.storage_roots ORDER BY location_key)record";
pub(super) const STANDALONE: &str = "SELECT true";
pub(super) const LOCK: &str =
    "SELECT EXISTS(SELECT FROM library.storage_roots WHERE location_key=$1 FOR UPDATE)";
pub(super) const CURRENT: &str = "SELECT archive_uuid,scanner_source_id,scanner_relative_prefix FROM library.storage_roots WHERE location_key=$1 AND archive_uuid IS NOT NULL FOR UPDATE";
pub(super) const REGISTER: &str = "UPDATE library.storage_roots SET archive_uuid=$2,enabled=$3,scanner_source_id=$4,scanner_relative_prefix=$5,
 verification_status='unverified',updated_by=$6,updated_at=clock_timestamp() WHERE location_key=$1 AND archive_uuid IS NULL";
pub(super) const UPDATE: &str = "UPDATE library.storage_roots SET enabled=$1,scanner_source_id=$2,scanner_relative_prefix=$3,updated_by=$4,updated_at=clock_timestamp()WHERE location_key=$5 AND archive_uuid IS NOT NULL";
