//! The rows of a profile. Bind positions follow the transactions that use them.
pub(crate) const LOCK: &str = "LOCK TABLE library.profiles IN SHARE ROW EXCLUSIVE MODE";
pub(crate) const RETAINED: &str = "SELECT id,download_folder_name AS folder,
 CASE WHEN settings_updated_at IS NOT NULL THEN deleted_at END AS deleted_at,row_version
 FROM library.profiles WHERE username=$1 FOR UPDATE";
pub(crate) const RESTORE: &str = "UPDATE library.profiles SET enabled=$1,archived_at=NULL,deleted_at=NULL,
 display_order=(SELECT coalesce(max(display_order),0)+1 FROM library.profiles WHERE archived_at IS NULL AND deleted_at IS NULL),
 selection_weight=$2,row_version=row_version+1,updated_by=$3,settings_updated_at=clock_timestamp()
 WHERE id=$4 AND deleted_at IS NOT NULL AND settings_updated_at IS NOT NULL";
pub(crate) const CREATE: &str = "INSERT INTO library.profiles(username,download_folder_name,created_at,updated_at) VALUES($1,$2,$3,$3) RETURNING id";
pub(crate) const INITIALIZE: &str =
    "UPDATE library.profiles SET enabled=$2,selection_weight=$3,updated_by=$4,
 settings_updated_at=clock_timestamp(),display_order=(SELECT coalesce(max(display_order),0)+1
 FROM library.profiles WHERE archived_at IS NULL AND deleted_at IS NULL)
 WHERE id=$1 AND settings_updated_at IS NULL";
pub(crate) const CURRENT: &str =
    "SELECT username,download_folder_name AS folder,row_version,archived_at,deleted_at,overrides
 FROM library.profiles WHERE id=$1 AND settings_updated_at IS NOT NULL FOR UPDATE";
pub(crate) const RENAME: &str =
    "UPDATE library.profiles SET username=$1,download_folder_name=$2,updated_at=$3 WHERE id=$4";
pub(crate) const UPDATE: &str = "UPDATE library.profiles SET enabled=$1,display_order=$2,selection_weight=$3,
 overrides=$4,row_version=row_version+1,updated_by=$5,settings_updated_at=clock_timestamp()
 WHERE id=$6 AND row_version=$7 AND archived_at IS NULL AND deleted_at IS NULL AND settings_updated_at IS NOT NULL";
pub(crate) const DELETE: &str =
    "UPDATE library.profiles SET enabled=false,deleted_at=clock_timestamp(),
 row_version=row_version+1,updated_by=$1,settings_updated_at=clock_timestamp()
 WHERE id=ANY($2) AND settings_updated_at IS NOT NULL AND deleted_at IS NULL";
pub(crate) const LOCKED_PLAN: &str =
    "SELECT id,username,row_version,deleted_at FROM library.profiles
 WHERE id=ANY($1) AND settings_updated_at IS NOT NULL ORDER BY id FOR UPDATE";
pub(crate) const PLAN: &str = "SELECT id,username,row_version,deleted_at FROM library.profiles
 WHERE id=ANY($1) AND settings_updated_at IS NOT NULL ORDER BY id";
pub(crate) const UNFINISHED: &str =
    "SELECT j.profile_id,count(*) AS unfinished_jobs FROM library.jobs j
 WHERE j.profile_id=ANY($1) AND (j.state IN ('queued','paused','leased','running','processing')
 OR EXISTS(SELECT FROM library.job_runs r WHERE r.job_id=j.id AND r.state IN ('leased','running')))
 GROUP BY j.profile_id";
pub(crate) const MOVING: &str = "SELECT EXISTS(SELECT FROM library.jobs j WHERE j.profile_id=$1
 AND (j.state IN ('leased','running','processing')
 OR EXISTS(SELECT FROM library.job_runs r WHERE r.job_id=j.id AND r.state IN ('leased','running'))))";
pub(crate) const UNARCHIVE: &str = "UPDATE library.profiles SET enabled=true,archived_at=NULL,
 display_order=(SELECT coalesce(max(display_order),0)+1 FROM library.profiles WHERE archived_at IS NULL AND deleted_at IS NULL),
 row_version=row_version+1,updated_by=$2,settings_updated_at=clock_timestamp()
 WHERE id=$1 AND archived_at IS NOT NULL AND deleted_at IS NULL";
pub(crate) const PRIORITIZE: &str =
    "UPDATE library.profiles SET selection_weight=$2,row_version=row_version+1,
 updated_by=$3,settings_updated_at=clock_timestamp() WHERE id=$1";
pub(crate) const FOLDERS: &str = "SELECT download_folder_name FROM library.profiles
 WHERE download_folder_name IS NOT NULL AND ($1::bigint IS NULL OR id<>$1)";
pub(crate) const ELIGIBLE: &str = "SELECT id,username,download_folder_name AS folder FROM library.profiles
 WHERE settings_updated_at IS NOT NULL AND enabled AND archived_at IS NULL AND deleted_at IS NULL
 AND length(btrim(download_folder_name))>0 AND id>$1 AND left(username,char_length($2))=$2 ORDER BY id LIMIT $3";
pub(crate) const LIST: &str = "SELECT to_jsonb(r) FROM (SELECT id,username,download_folder_name AS folder,
 enabled AND settings_updated_at IS NOT NULL AS enabled,archived_at,display_order,selection_weight,
 CASE WHEN settings_updated_at IS NOT NULL THEN overrides END AS overrides,
 CASE WHEN settings_updated_at IS NOT NULL THEN row_version END AS row_version,created_at
 FROM library.profiles WHERE deleted_at IS NULL ORDER BY archived_at NULLS FIRST,display_order NULLS LAST,id) r";
pub(crate) const ARCHIVE: &str = "UPDATE library.profiles SET enabled=false,archived_at=clock_timestamp(),row_version=row_version+1,updated_by=$1,settings_updated_at=clock_timestamp() WHERE id=$2 AND settings_updated_at IS NOT NULL AND deleted_at IS NULL AND archived_at IS NULL";
