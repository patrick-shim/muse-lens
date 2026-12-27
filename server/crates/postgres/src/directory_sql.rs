//! Statements for the consolidated profile, session and audit repositories.
//! Bind positions follow the existing domain transactions.
pub const LOGIN: &str =
    "INSERT INTO library.clients(kind,token_sha256,name,created_at,last_seen_at,expires_at)
 VALUES('admin_session',$1,$2,clock_timestamp(),clock_timestamp(),$3)";
pub const SESSION: &str = "UPDATE library.clients SET last_seen_at=clock_timestamp()
 WHERE kind='admin_session' AND token_sha256=$1 AND revoked_at IS NULL
 AND expires_at>clock_timestamp() RETURNING name AS username,expires_at";
pub const LOGOUT: &str =
    "UPDATE library.clients SET revoked_at=coalesce(revoked_at,clock_timestamp())
 WHERE kind='admin_session' AND token_sha256=$1 RETURNING name AS username";
pub const RECENT_JOBS: &str = "SELECT to_jsonb(r) FROM (
 SELECT j.id,j.job_type,j.state,j.created_at,p.username FROM library.jobs j
 JOIN library.profiles p ON p.id=j.profile_id ORDER BY j.created_at DESC,j.id LIMIT 15) r";
pub const AUDITS: &str = "SELECT to_jsonb(r) FROM (
 SELECT id,detail->>'actor_type' AS actor_type,actor AS actor_id,detail->>'action' AS action,
 detail->>'target_type' AS target_type,detail->>'target_id' AS target_id,detail->'detail' AS detail,
 occurred_at AS created_at FROM library.events WHERE event_type='audit'
 ORDER BY occurred_at DESC,id DESC LIMIT $1) r";
pub const AUDIT: &str = "INSERT INTO library.events(event_type,source_key,actor,occurred_at,detail)
 SELECT 'audit',jsonb_build_array(n)::text,$2,clock_timestamp(),jsonb_build_object('id',n,'actor_type',$1::text,
 'action',$3::text,'target_type',$4::text,'target_id',$5::text,'detail',$6::jsonb)
 FROM library.next_history_id('instagram_control.audit_events_id_seq') n";
pub const LOCK: &str = "LOCK TABLE library.profiles IN SHARE ROW EXCLUSIVE MODE";
pub const RETAINED: &str = "SELECT id,download_folder_name AS folder,
 CASE WHEN settings_updated_at IS NOT NULL THEN deleted_at END AS deleted_at,row_version
 FROM library.profiles WHERE username=$1 FOR UPDATE";
pub const RESTORE: &str = "UPDATE library.profiles SET enabled=$1,archived_at=NULL,deleted_at=NULL,
 display_order=(SELECT coalesce(max(display_order),0)+1 FROM library.profiles WHERE archived_at IS NULL AND deleted_at IS NULL),
 selection_weight=$2,row_version=row_version+1,updated_by=$3,settings_updated_at=clock_timestamp()
 WHERE id=$4 AND deleted_at IS NOT NULL AND settings_updated_at IS NOT NULL";
pub const CREATE: &str = "INSERT INTO library.profiles(username,download_folder_name,created_at,updated_at) VALUES($1,$2,$3,$3) RETURNING id";
pub const INITIALIZE: &str =
    "UPDATE library.profiles SET enabled=$2,selection_weight=$3,updated_by=$4,
 settings_updated_at=clock_timestamp(),display_order=(SELECT coalesce(max(display_order),0)+1
 FROM library.profiles WHERE archived_at IS NULL AND deleted_at IS NULL)
 WHERE id=$1 AND settings_updated_at IS NULL";
pub const CURRENT: &str =
    "SELECT username,download_folder_name AS folder,row_version,archived_at,deleted_at,overrides
 FROM library.profiles WHERE id=$1 AND settings_updated_at IS NOT NULL FOR UPDATE";
pub const RENAME: &str =
    "UPDATE library.profiles SET username=$1,download_folder_name=$2,updated_at=$3 WHERE id=$4";
pub const UPDATE: &str = "UPDATE library.profiles SET enabled=$1,display_order=$2,selection_weight=$3,
 overrides=$4,row_version=row_version+1,updated_by=$5,settings_updated_at=clock_timestamp()
 WHERE id=$6 AND row_version=$7 AND archived_at IS NULL AND deleted_at IS NULL AND settings_updated_at IS NOT NULL";
pub const DELETE: &str = "UPDATE library.profiles SET enabled=false,deleted_at=clock_timestamp(),
 row_version=row_version+1,updated_by=$1,settings_updated_at=clock_timestamp()
 WHERE id=ANY($2) AND settings_updated_at IS NOT NULL AND deleted_at IS NULL";
pub const LOCKED_PLAN: &str = "SELECT id,username,row_version,deleted_at FROM library.profiles
 WHERE id=ANY($1) AND settings_updated_at IS NOT NULL ORDER BY id FOR UPDATE";
pub const PLAN: &str = "SELECT id,username,row_version,deleted_at FROM library.profiles
 WHERE id=ANY($1) AND settings_updated_at IS NOT NULL ORDER BY id";
pub const UNFINISHED: &str = "SELECT j.profile_id,count(*) AS unfinished_jobs FROM library.jobs j
 WHERE j.profile_id=ANY($1) AND (j.state IN ('queued','paused','leased','running','processing')
 OR EXISTS(SELECT FROM library.job_runs r WHERE r.job_id=j.id AND r.state IN ('leased','running')))
 GROUP BY j.profile_id";
pub const MOVING: &str = "SELECT EXISTS(SELECT FROM library.jobs j WHERE j.profile_id=$1
 AND (j.state IN ('leased','running','processing')
 OR EXISTS(SELECT FROM library.job_runs r WHERE r.job_id=j.id AND r.state IN ('leased','running'))))";
pub const UNARCHIVE: &str = "UPDATE library.profiles SET enabled=true,archived_at=NULL,
 display_order=(SELECT coalesce(max(display_order),0)+1 FROM library.profiles WHERE archived_at IS NULL AND deleted_at IS NULL),
 row_version=row_version+1,updated_by=$2,settings_updated_at=clock_timestamp()
 WHERE id=$1 AND archived_at IS NOT NULL AND deleted_at IS NULL";
pub const PRIORITIZE: &str =
    "UPDATE library.profiles SET selection_weight=$2,row_version=row_version+1,
 updated_by=$3,settings_updated_at=clock_timestamp() WHERE id=$1";
pub const FOLDERS: &str = "SELECT download_folder_name FROM library.profiles
 WHERE download_folder_name IS NOT NULL AND ($1::bigint IS NULL OR id<>$1)";
pub const ELIGIBLE: &str = "SELECT id,username,download_folder_name AS folder FROM library.profiles
 WHERE settings_updated_at IS NOT NULL AND enabled AND archived_at IS NULL AND deleted_at IS NULL
 AND length(btrim(download_folder_name))>0 AND id>$1 AND left(username,char_length($2))=$2 ORDER BY id LIMIT $3";
pub const LIST: &str = "SELECT to_jsonb(r) FROM (SELECT id,username,download_folder_name AS folder,
 enabled AND settings_updated_at IS NOT NULL AS enabled,archived_at,display_order,selection_weight,
 CASE WHEN settings_updated_at IS NOT NULL THEN overrides END AS overrides,
 CASE WHEN settings_updated_at IS NOT NULL THEN row_version END AS row_version,created_at
 FROM library.profiles WHERE deleted_at IS NULL ORDER BY archived_at NULLS FIRST,display_order NULLS LAST,id) r";
pub const DASHBOARD: &str = "SELECT
 (SELECT count(*) FROM library.profiles WHERE settings_updated_at IS NOT NULL AND enabled AND deleted_at IS NULL AND archived_at IS NULL) AS enabled_profiles,
 (SELECT count(*) FROM library.clients WHERE kind='desktop' AND enabled) AS enabled_agents,
 (SELECT count(*) FROM library.clients WHERE kind='desktop' AND enabled AND last_seen_at>clock_timestamp()-interval '2 minutes') AS online_agents,
 (SELECT count(*) FROM library.jobs WHERE state IN ('queued','leased','running','paused')) AS active_jobs,
 (SELECT count(*) FROM library.job_runs WHERE state IN ('leased','running') AND lease_expires_at<=clock_timestamp()) AS expired_leases";

pub const ARCHIVE: &str = "UPDATE library.profiles SET enabled=false,archived_at=clock_timestamp(),row_version=row_version+1,updated_by=$1,settings_updated_at=clock_timestamp() WHERE id=$2 AND settings_updated_at IS NOT NULL AND deleted_at IS NULL AND archived_at IS NULL";
