-- Post $2 of job $1 was published at $3, on day $4, which is outside of the dates that apply.
-- Its page is not opened for that once more.
UPDATE library.job_posts
SET job_state = 'outside_window', date_action = 'outside_window', published_at_utc = $3,
    publication_calendar_date = $4, updated_at = clock_timestamp()
WHERE job_id = $1 AND post_id = $2
