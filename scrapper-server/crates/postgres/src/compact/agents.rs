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
pub(super) const CODE: &str =
    "SELECT id,last_seen_at AS used_at,client_id AS used_by_agent_id,request_id,request_sha256,
 expires_at>clock_timestamp() AND revoked_at IS NULL AS valid FROM library.clients
 WHERE kind='enrollment' AND protocol_version IS NULL AND token_sha256=$1 FOR UPDATE";
pub(super) const DESKTOP: &str = "INSERT INTO library.clients(kind,id,name,os_name,app_version,protocol_version,capabilities,enabled,created_at)
 VALUES('desktop',$1,$2,$3,$4,$5,$6,true,clock_timestamp())";
pub(super) const CREDENTIAL: &str = "INSERT INTO library.clients(kind,id,client_id,token_sha256,created_at) VALUES('credential',$1,$2,$3,clock_timestamp())";
pub(super) const CONSUME: &str = "UPDATE library.clients SET last_seen_at=clock_timestamp(),client_id=$1,request_id=$2,request_sha256=$3
 WHERE kind='enrollment' AND id=$4 AND last_seen_at IS NULL";
pub(super) const LOOKUP: &str = "SELECT agents.id,agents.name,agents.os_name,agents.protocol_version::bigint AS protocol_version,agents.capabilities FROM library.clients credentials JOIN library.clients agents ON agents.id=credentials.client_id WHERE agents.kind='desktop' AND agents.revoked_at IS NULL
 AND credentials.kind='credential' AND credentials.client_id=$1 AND credentials.token_sha256=$2 AND credentials.revoked_at IS NULL AND(credentials.expires_at IS NULL OR credentials.expires_at>clock_timestamp())AND agents.enabled";
pub(super) const TOUCH: &str = "UPDATE library.clients credentials SET last_seen_at=clock_timestamp()FROM library.clients agents WHERE agents.kind='desktop' AND agents.revoked_at IS NULL
 AND credentials.kind='credential' AND credentials.client_id=agents.id AND credentials.client_id=$1 AND credentials.token_sha256=$2 AND credentials.revoked_at IS NULL AND(credentials.expires_at IS NULL OR credentials.expires_at>clock_timestamp())AND agents.enabled RETURNING agents.id,agents.name,agents.os_name,agents.protocol_version::bigint AS protocol_version,agents.capabilities";
pub(super) const HEARTBEAT: &str = "UPDATE library.clients SET app_version=$1,protocol_version=$2,capabilities=$3,last_seen_at=clock_timestamp()WHERE kind='desktop' AND revoked_at IS NULL AND id=$4 AND enabled RETURNING clock_timestamp()";
pub(super) const RECEIPT: &str = "SELECT request_sha256,response_status,response_body FROM library.receipts WHERE kind='replay' AND agent_id=$1 AND request_id=$2 AND expires_at>clock_timestamp()";
