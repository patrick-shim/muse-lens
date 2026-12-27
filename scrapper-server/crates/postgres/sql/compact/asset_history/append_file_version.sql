INSERT INTO library.events(event_type,source_key,asset_id,file_id,location_id,occurred_at,detail)
 SELECT 'file_version',jsonb_build_array(n)::text,(data->>'asset_id')::bigint,
 (data->>'catalog_media_object_id')::bigint,(data->>'catalog_file_instance_id')::bigint,clock_timestamp(),
 (data-ARRAY['asset_id','catalog_media_object_id','catalog_file_instance_id'])||jsonb_build_object('id',n)
 FROM library.next_history_id('instagram_ingest.asset_file_versions_id_seq') n, (SELECT $1::jsonb) input(data)
 RETURNING (detail->>'id')::bigint
