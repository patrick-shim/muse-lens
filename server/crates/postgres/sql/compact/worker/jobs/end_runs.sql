-- A job that failed while a computer worked on it takes its run along. The next word of that
-- computer is refused, so it cannot bring the job back to life, and it is free for other work.
UPDATE library.job_runs runs SET state = 'failed', finished_at = clock_timestamp(),
    error_type = jobs.last_error_type, error_message = jobs.last_error_message
FROM library.jobs
WHERE runs.state IN ('leased', 'running') AND jobs.id = runs.job_id AND jobs.state = 'failed'
