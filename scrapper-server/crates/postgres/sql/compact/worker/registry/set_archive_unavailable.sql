UPDATE library.storage_roots AS t SET verification_status='unavailable',
    last_error=$1,
    updated_at=clock_timestamp() WHERE (t.archive_uuid=$2 AND t.enabled) AND (t.archive_uuid IS NOT NULL)
