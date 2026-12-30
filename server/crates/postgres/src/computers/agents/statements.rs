pub(super) const LIST: &str = "SELECT to_jsonb(r) FROM (SELECT id,name,os_name,app_version,protocol_version,capabilities,enabled,
 created_at AS enrolled_at,last_seen_at,revoked_at AS disabled_at FROM library.clients
 WHERE kind='desktop' ORDER BY enabled DESC,name) r";
pub(super) const ENROLL: &str =
    "INSERT INTO library.clients(kind,id,token_sha256,name,created_by,created_at,expires_at)
 VALUES('enrollment',$1,$2,$3,$4,clock_timestamp(),clock_timestamp()+make_interval(mins=>$5))";
pub(super) const DISABLE: &str =
    "UPDATE library.clients SET enabled=false,revoked_at=coalesce(revoked_at,clock_timestamp())
 WHERE kind='desktop' AND id=$1 RETURNING name";
pub(super) const REVOKE: &str = "UPDATE library.clients SET revoked_at=coalesce(revoked_at,clock_timestamp()) WHERE kind='credential' AND client_id=$1";
/// Whoever collects the same profile next does not wait for a computer that cannot answer.
pub(super) const LET_GO: &str = "UPDATE library.job_runs SET lease_expires_at=clock_timestamp()
 WHERE agent_id=$1 AND state IN('leased','running') AND lease_expires_at>clock_timestamp()";
pub(super) const CODE: &str =
    "SELECT id,last_seen_at AS used_at,client_id AS used_by_agent_id,request_id,request_sha256,
 expires_at>clock_timestamp() AND revoked_at IS NULL AS valid FROM library.clients
 WHERE kind='enrollment' AND protocol_version IS NULL AND token_sha256=$1 FOR UPDATE";
// A name in use gets a number, also that of a computer which the owner took out: it keeps its
// history. The same rule is in accept_connection for a computer that comes without a code.
pub(super) const DESKTOP: &str = "INSERT INTO library.clients(kind,id,name,os_name,app_version,protocol_version,capabilities,enabled,created_at)
 SELECT 'desktop',$1,label,$3,$4,$5,$6,true,clock_timestamp()
 FROM(SELECT n,CASE n WHEN 1 THEN $2 ELSE rtrim(left($2,63-char_length(n::text)))||' '||n END AS label
  FROM generate_series(1,(SELECT count(*)::int+1 FROM library.clients WHERE kind='desktop'))n)names
 WHERE NOT EXISTS(SELECT FROM library.clients WHERE kind='desktop' AND library.portable_key(name)=library.portable_key(label))
 ORDER BY n LIMIT 1";
/// The computer goes on under the name that it has.
pub(super) const DESKTOP_AGAIN: &str =
    "UPDATE library.clients SET enabled=true,revoked_at=NULL,os_name=$3,app_version=$4,
  protocol_version=$5,capabilities=$6 WHERE id=$1 AND kind='desktop' AND $2::text IS NOT NULL";
/// The one that was heard of last, connected or not. Not one that was heard of since $2.
pub(super) const SAME_MACHINE: &str = "SELECT computer.id FROM library.clients computer
 CROSS JOIN LATERAL (SELECT greatest(computer.last_seen_at,max(key.last_seen_at)) AS at FROM library.clients key
  WHERE key.kind='credential' AND key.client_id=computer.id) seen
 WHERE computer.kind='desktop' AND computer.capabilities->>'machine'=$1 AND (seen.at IS NULL OR seen.at<=$2)
 ORDER BY seen.at DESC NULLS LAST,computer.id LIMIT 1";
pub(super) const CREDENTIAL: &str = "INSERT INTO library.clients(kind,id,client_id,token_sha256,created_at) VALUES('credential',$1,$2,$3,clock_timestamp())";
pub(super) const CONSUME: &str = "UPDATE library.clients SET last_seen_at=clock_timestamp(),client_id=$1,request_id=$2,request_sha256=$3
 WHERE kind='enrollment' AND id=$4 AND last_seen_at IS NULL";
pub(super) const LOOKUP: &str = "SELECT agents.id,agents.name,agents.os_name,agents.protocol_version::bigint AS protocol_version,agents.capabilities FROM library.clients credentials JOIN library.clients agents ON agents.id=credentials.client_id WHERE agents.kind='desktop' AND agents.revoked_at IS NULL
 AND credentials.kind='credential' AND credentials.client_id=$1 AND credentials.token_sha256=$2 AND credentials.revoked_at IS NULL AND(credentials.expires_at IS NULL OR credentials.expires_at>clock_timestamp())AND agents.enabled";
pub(super) const TOUCH: &str = "UPDATE library.clients credentials SET last_seen_at=clock_timestamp()FROM library.clients agents WHERE agents.kind='desktop' AND agents.revoked_at IS NULL
 AND credentials.kind='credential' AND credentials.client_id=agents.id AND credentials.client_id=$1 AND credentials.token_sha256=$2 AND credentials.revoked_at IS NULL AND(credentials.expires_at IS NULL OR credentials.expires_at>clock_timestamp())AND agents.enabled RETURNING agents.id,agents.name,agents.os_name,agents.protocol_version::bigint AS protocol_version,agents.capabilities";
pub(super) const RUNS: &str = "UPDATE library.clients SET app_version=$2 WHERE kind='desktop' AND id=$1 AND revoked_at IS NULL AND app_version IS DISTINCT FROM $2";
pub(super) const HEARTBEAT: &str = "UPDATE library.clients SET app_version=$1,protocol_version=$2,capabilities=$3,last_seen_at=clock_timestamp()WHERE kind='desktop' AND revoked_at IS NULL AND id=$4 AND enabled RETURNING clock_timestamp() AS now,old.capabilities AS before,name";
/// Unless another one has that name.
pub(crate) const RENAME: &str = "UPDATE library.clients SET name=$2 WHERE id=$1 AND kind='desktop'
 AND NOT EXISTS(SELECT FROM library.clients other WHERE other.kind='desktop' AND other.id<>$1
  AND library.portable_key(other.name)=library.portable_key($2))";
pub(super) const NAME: &str = "SELECT name FROM library.clients WHERE kind='desktop' AND id=$1";
/// Numbered like the name of a new computer when another one has it.
pub(super) const GIVE_NAME: &str = "UPDATE library.clients SET name=(SELECT label
 FROM(SELECT n,CASE n WHEN 1 THEN $2 ELSE rtrim(left($2,63-char_length(n::text)))||' '||n END AS label
  FROM generate_series(1,(SELECT count(*)::int+1 FROM library.clients WHERE kind='desktop'))n)names
 WHERE NOT EXISTS(SELECT FROM library.clients other WHERE other.kind='desktop' AND library.portable_key(other.name)=library.portable_key(label))
 ORDER BY n LIMIT 1) WHERE kind='desktop' AND id=$1";
pub(super) const RECEIPT: &str = "SELECT request_sha256,response_status,response_body FROM library.receipts WHERE kind='replay' AND agent_id=$1 AND request_id=$2 AND expires_at>clock_timestamp()";
