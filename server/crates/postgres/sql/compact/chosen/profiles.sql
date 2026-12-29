-- What was last done for these profiles, by whichever computer, and when the computer in $2 that has
-- it last worked on it. Another one that helps out does not make up for it. Seconds of the
-- database's clock: what lies ahead of it was written before the clock was set back.
SELECT profiles.id::bigint AS id, profiles.username,
    profiles.enabled AND profiles.archived_at IS NULL AND profiles.deleted_at IS NULL AS on,
    floor(extract(epoch FROM max(jobs.finished_at) FILTER (WHERE jobs.state = 'succeeded' AND jobs.finished_at <= clock_timestamp())))::bigint AS done,
    floor(extract(epoch FROM max(runs.last_heartbeat_at) FILTER (WHERE runs.last_heartbeat_at <= clock_timestamp())))::bigint AS worked
FROM unnest($1::bigint[], $2::uuid[]) AS chosen(id, computer)
JOIN library.profiles ON profiles.id = chosen.id
LEFT JOIN library.jobs ON jobs.profile_id = profiles.id
LEFT JOIN library.job_runs runs ON runs.job_id = jobs.id AND runs.id = jobs.current_run_id AND runs.agent_id = chosen.computer
GROUP BY profiles.id
