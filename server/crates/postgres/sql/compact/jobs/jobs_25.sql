WITH receipts AS (
    SELECT r.state,
           -- The run that brought this photo is over and its bytes never came whole. Nothing works
           -- on it any more: the next run asks for the photo again. While it counted, a run that
           -- ended could not be started again, because it waited for a photo that only the next
           -- run could bring.
           r.state IN ('awaiting_analysis','awaiting_upload','publishing')
           AND j.state IN ('queued','paused','failed','cancelled')
           AND NOT EXISTS (
               SELECT 1 FROM library.processing_tasks u
               WHERE u.kind='upload' AND u.id=r.upload_id AND u.details->>'staged_at' IS NOT NULL
           ) AS left_behind
    FROM library.receipts r JOIN library.jobs j ON j.id=r.job_id
    WHERE r.kind='asset' AND r.job_id=$1
      AND (r.state IN ('retained','filtered') OR NOT EXISTS (
          SELECT 1 FROM library.job_posts p JOIN library.post_photos s ON s.post_id=p.post_id
          WHERE p.job_id=r.job_id AND s.id=r.asset_id AND p.job_state IN ('ownership_skipped','acquisition_skipped')
      ))
)
SELECT count(*) FILTER (WHERE state NOT IN ('retained','filtered','deferred_error','quarantined')) AS pending,
       count(*) FILTER (WHERE state='retained') AS succeeded,
       count(*) FILTER (WHERE state='filtered') AS filtered,
       count(*) FILTER (WHERE state IN ('deferred_error','quarantined')) AS failed,
       count(*) AS total
FROM receipts WHERE NOT left_behind
