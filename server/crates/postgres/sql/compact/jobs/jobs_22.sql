UPDATE library.clients SET last_seen_at=clock_timestamp()WHERE id=$1 AND kind='desktop' AND enabled AND revoked_at IS NULL
