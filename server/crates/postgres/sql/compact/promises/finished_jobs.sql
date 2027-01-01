-- A job that succeeded left no post and no photo behind. A post that a later job finished is not
-- left any more: old servers called a job successful that had set a post aside.
SELECT 'job ' || j.id AS id FROM library.jobs j
WHERE j.state = 'succeeded' AND (
    EXISTS (SELECT FROM library.job_posts t JOIN library.posts p ON p.id = t.post_id
        WHERE t.job_id = j.id AND t.job_state IN ('discovered', 'deferred_error') AND p.status <> 'complete')
    OR EXISTS (SELECT FROM library.receipts r JOIN library.post_photos s ON s.id = r.asset_id
        JOIN library.job_posts t ON t.job_id = r.job_id AND t.post_id = s.post_id
        WHERE r.job_id = j.id AND r.kind = 'asset' AND r.state NOT IN ('retained', 'filtered')
          AND t.job_state NOT IN ('ownership_skipped', 'acquisition_skipped')))
