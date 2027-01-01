-- The posts that job $1 took over from earlier jobs with scan $2, whose dates an earlier job
-- read from their pages.
SELECT t.post_id, p.published_at_utc
FROM library.job_posts t
JOIN library.posts p ON p.id = t.post_id
WHERE t.job_id = $1 AND t.scan_id = $2 AND t.discovery_disposition = 'known_pending'
  AND t.job_state = 'discovered' AND t.date_action IS NULL AND p.published_at_utc IS NOT NULL
  AND p.status <> 'complete'
