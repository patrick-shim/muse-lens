-- The posts that each job left to the next one of its profile. This is the only place that says
-- which those are. The statement that asks for them stands behind this.
WITH left_to_next AS (SELECT job_id, post_id FROM library.job_posts WHERE job_state = 'deferred_limit')
