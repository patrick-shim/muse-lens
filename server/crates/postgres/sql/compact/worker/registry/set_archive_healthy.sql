UPDATE library.storage_roots AS t SET verification_status='healthy',
    last_verified_at=clock_timestamp(),
    last_error=NULL,
    updated_at=clock_timestamp() WHERE (t.location_key=$1) AND (t.archive_uuid IS NOT NULL)
