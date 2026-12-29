UPDATE library.post_photos SET
 status=d->>'status', detection_result=d->>'detection_result',detection_confidence=NULL,
 detector_name=d->>'detector_name',detector_version=d->>'detector_version',
 detection_config_version=d->>'detection_config_version',downloaded_at=d->>'downloaded_at',
 completed_at=d->>'completed_at',last_verified_at=d->>'last_verified_at',updated_at=d->>'updated_at',
 file_id=(d->>'catalog_media_object_id')::bigint,source_record_id=(d->>'catalog_source_record_id')::bigint,
 source_link_id=(d->>'catalog_media_source_link_id')::bigint,location_id=(d->>'catalog_file_instance_id')::bigint,
 last_error_type=NULL,last_error_message=NULL,
 response_metadata=response_metadata||(d-ARRAY['status','detection_result','detector_name','detector_version',
 'detection_config_version','downloaded_at','completed_at','last_verified_at','updated_at','catalog_media_object_id',
 'catalog_source_record_id','catalog_media_source_link_id','catalog_file_instance_id','asset_id','source_host','source_path','source_url_sha256'])
 ||jsonb_strip_nulls(jsonb_build_object('app_version',(SELECT c.app_version FROM library.receipts r
  JOIN library.clients c ON c.id=r.agent_id WHERE r.kind='asset' AND r.asset_id=$2 ORDER BY r.created_at DESC LIMIT 1)))
 FROM (SELECT $1::jsonb) AS src(d) WHERE id=$2
