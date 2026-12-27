UPDATE library.post_photos SET kind='video',status='skipped_video',response_metadata=response_metadata||jsonb_build_object('filename',NULL),completed_at=$1,updated_at=$1 WHERE id=$2
