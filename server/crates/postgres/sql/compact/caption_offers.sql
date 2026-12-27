SELECT m.id,m.byte_size,m.sha256,m.sha512,m.blake3, array_agg(coalesce(i.relative_directory,'') ORDER BY i.id) AS folders, array_agg(i.filename::text ORDER BY i.id) AS names,
           -- An app judged these bytes before the server kept them, or the owner asks.
           (coalesce(m.person_result IN ('human','uncertain'),false) OR EXISTS(SELECT FROM library.post_photos p JOIN library.receipts r ON r.asset_id=p.id AND r.kind='asset'
             WHERE p.file_id=m.id AND r.state='retained' AND (r.byte_size,r.sha256,r.sha512,r.blake3)=(m.byte_size,m.sha256,m.sha512,m.blake3)
              AND r.analysis->'report'->'analysis'->>'decision' IN ('human','uncertain'))
            OR EXISTS(SELECT FROM library.processing_tasks t WHERE t.file_id=m.id AND t.kind='caption'
             AND t.state IN ('waiting','leased') AND t.requested_by IS NOT NULL)) AS person_checked,
           (SELECT t.id FROM library.processing_tasks t WHERE t.file_id=m.id AND t.kind='caption'
             AND t.state IN ('waiting','leased') AND t.requested_by IS NOT NULL) AS request
           FROM library.photos m
           JOIN library.photo_locations i ON i.file_id=m.id
           JOIN library.storage_roots a ON a.location_key=i.storage_location_key
           WHERE m.id<$1 AND a.archive_uuid=$2 AND a.enabled AND a.verification_status='healthy'
           AND i.state IN ('retained','conflicting') AND i.absent_at IS NULL AND i.deleted_at IS NULL AND i.verified_at IS NOT NULL
           AND i.observed_byte_size=m.byte_size AND m.hash_completeness='complete_triple_hash'
           AND ((m.current_caption_id IS NULL AND (m.person_result IS NULL OR m.person_result IN ('human','uncertain'))) OR EXISTS(SELECT FROM library.processing_tasks t WHERE t.file_id=m.id AND t.kind='caption'
             AND t.state IN ('waiting','leased') AND t.requested_by IS NOT NULL))
           AND EXISTS(SELECT FROM library.clients WHERE kind='desktop' AND id=$3 AND enabled AND revoked_at IS NULL)
           GROUP BY m.id,m.byte_size,m.sha256,m.sha512,m.blake3 ORDER BY m.id DESC LIMIT 32
