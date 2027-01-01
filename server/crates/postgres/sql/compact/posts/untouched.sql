-- The posts of job $1 of which it has nothing yet: no run of it read their pages, or one did in
-- vain. A post that is opened again for a missing photo has its date from before.
SELECT t.post_id, p.shortcode
FROM library.job_posts t
JOIN library.posts p ON p.id = t.post_id
WHERE t.job_id = $1 AND t.membership_state = 'verified'
  AND CASE WHEN t.discovery_disposition = 'missing_photo'
      THEN t.job_state IN ('discovered', 'actionable') AND NOT EXISTS (SELECT FROM library.receipts r
          JOIN library.post_photos a ON a.id = r.asset_id
          WHERE r.job_id = t.job_id AND a.post_id = t.post_id)
      ELSE t.job_state = 'discovered' AND t.date_action IS NULL END
FOR UPDATE OF t
