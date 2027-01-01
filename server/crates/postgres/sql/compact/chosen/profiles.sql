-- What was last done for these profiles, by whichever computer, and when the computer in $2 that has
-- it last worked on it. Another one that helps out does not make up for it. Seconds of the
-- database's clock: what lies ahead of it was written before the clock was set back. A visit that
-- left posts to the next one has not done the profile: its turn goes on until none is left.
SELECT profiles.id::bigint AS id, profiles.username,
    profiles.enabled AND profiles.archived_at IS NULL AND profiles.deleted_at IS NULL AS on,
    floor(extract(epoch FROM (SELECT done.finished_at FROM library.jobs done
        WHERE done.profile_id = profiles.id AND done.state = 'succeeded' AND done.finished_at <= clock_timestamp()
          AND NOT EXISTS (SELECT FROM left_to_next WHERE left_to_next.job_id = done.id)
        ORDER BY done.finished_at DESC LIMIT 1)))::bigint AS done,
    floor(extract(epoch FROM max(runs.last_heartbeat_at) FILTER (WHERE runs.last_heartbeat_at <= clock_timestamp())))::bigint AS worked
FROM unnest($1::bigint[], $2::uuid[]) AS chosen(id, computer)
JOIN library.profiles ON profiles.id = chosen.id
LEFT JOIN library.jobs ON jobs.profile_id = profiles.id
LEFT JOIN library.job_runs runs ON runs.job_id = jobs.id AND runs.id = jobs.current_run_id AND runs.agent_id = chosen.computer
GROUP BY profiles.id
