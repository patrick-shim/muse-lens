-- Of these staged files, those whose photo is in the archive.
SELECT upload.details->>'staging_object_key' AS staging_object_key
  FROM library.processing_tasks upload
 WHERE upload.kind='upload' AND upload.state='retained'
   AND upload.details->>'staging_object_key'=ANY($1::text[])
   AND EXISTS(SELECT FROM library.processing_tasks task
               JOIN library.events e ON e.event_type='archive_publication' AND e.task_id=task.id
              WHERE task.kind='publish' AND task.upload_id=upload.id
                AND library.fact_detail('archive_publication',e.source_key)->>'state'='committed')
 ORDER BY 1
