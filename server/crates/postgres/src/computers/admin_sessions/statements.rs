//! The rows of a sign-in.
pub(super) const LOGIN: &str =
    "INSERT INTO library.clients(kind,token_sha256,name,created_at,last_seen_at,expires_at)
 VALUES('admin_session',$1,$2,clock_timestamp(),clock_timestamp(),$3)";
pub(super) const SESSION: &str = "UPDATE library.clients SET last_seen_at=clock_timestamp()
 WHERE kind='admin_session' AND token_sha256=$1 AND revoked_at IS NULL
 AND expires_at>clock_timestamp() RETURNING name AS username,expires_at";
pub(super) const LOGOUT: &str =
    "UPDATE library.clients SET revoked_at=coalesce(revoked_at,clock_timestamp())
 WHERE kind='admin_session' AND token_sha256=$1 RETURNING name AS username";
