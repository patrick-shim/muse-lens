SELECT storage_location_key,archive_uuid,verification_status
                     FROM (SELECT t.location_key AS storage_location_key,t.archive_uuid AS archive_uuid,t.enabled AS enabled,t.verification_status AS verification_status,t.last_verified_at AS last_verified_at,t.last_error AS last_error,t.updated_by AS updated_by,t.updated_at AS updated_at,t.scanner_source_id AS scanner_source_id,t.scanner_relative_prefix AS scanner_relative_prefix FROM library.storage_roots t WHERE t.archive_uuid IS NOT NULL) AS server_archives
                    WHERE archive_uuid=$1 AND enabled
                    ORDER BY storage_location_key
