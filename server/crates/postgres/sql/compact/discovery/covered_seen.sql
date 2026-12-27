-- What each closed scan saw. $1 and $2 are pairs of a job and one of its closed scans.
-- A post without a date is settled when it was skipped or is complete.
SELECT closed.number, posts.shortcode, posts.published_at_utc, posts.publication_calendar_date,
       posts.status = 'complete'
           OR members.job_state IN ('ownership_skipped','acquisition_skipped') AS settled
FROM unnest($1::uuid[], $2::bigint[]) WITH ORDINALITY closed(job_id, scan_id, number)
JOIN library.job_posts members ON members.job_id = closed.job_id
JOIN library.events seen ON seen.event_type = 'discovery'
    AND seen.source_key = jsonb_build_array(closed.scan_id, members.post_id)::text
JOIN library.posts posts ON posts.id = members.post_id
