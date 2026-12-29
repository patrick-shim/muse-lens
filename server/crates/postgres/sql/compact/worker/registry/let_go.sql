-- What worker $1 still held when it ended is free at once, as if its time were over.
UPDATE library.processing_tasks SET lease_expires_at=clock_timestamp()
WHERE worker_id=$1 AND kind IN ('publish','verify') AND state IN ('leased','processing','publishing')
  AND lease_expires_at>clock_timestamp()
