pub(super) const LOAD: &str = "SELECT request_sha256,response_status,response_body FROM library.receipts WHERE kind='replay' AND agent_id=$1 AND request_id=$2";
pub(super) const STORE: &str = "INSERT INTO library.receipts(kind,agent_id,request_id,request_sha256,response_status,response_body,created_at,expires_at)
 VALUES('replay',$1,$2,$3,$4,$5,clock_timestamp(),clock_timestamp()+interval '30 days')";
