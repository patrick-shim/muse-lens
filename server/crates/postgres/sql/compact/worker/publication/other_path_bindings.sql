SELECT byte_size,sha256,sha512,blake3
                 FROM (SELECT (current_fact.body->>'id')::uuid AS id,(current_fact.body->>'upload_id')::uuid AS upload_id,t.task_id AS task_id,(current_fact.body->>'storage_location_key')::text AS storage_location_key,(current_fact.body->>'state')::text AS state,(current_fact.body->>'relative_directory')::text AS relative_directory,(current_fact.body->>'filename')::text AS filename,(current_fact.body->>'byte_size')::bigint AS byte_size,(current_fact.body->>'sha256')::text AS sha256,(current_fact.body->>'sha512')::text AS sha512,(current_fact.body->>'blake3')::text AS blake3,t.occurred_at AS started_at,(current_fact.body->>'committed_at')::timestamptz AS committed_at,(current_fact.body->>'error_type')::text AS error_type,(current_fact.body->>'error_message')::text AS error_message FROM library.events t CROSS JOIN LATERAL (SELECT library.fact_detail('archive_publication',t.source_key) AS body) current_fact WHERE t.event_type='archive_publication') AS archive_publications
                WHERE task_id<>$1 AND storage_location_key=$2
                  AND library.portable_key(coalesce(relative_directory,''))=library.portable_key($3)
                  AND library.portable_key(filename)=library.portable_key($4)
                  AND state='publishing'
                FOR UPDATE
