-- The posts of profile $1 without all of their photos on the NAS, and when each is opened
-- again. This is the only place that decides it. Two kinds:
-- * A finished post with a photo that is neither on the NAS nor replaced there by its edited
--   copy. A photo without a person is 'filtered' and not missing.
-- * A post that a run skipped and none finished since.
-- A try counts from the last loss, or from when the owner asked again. A job that takes over
-- a skip keeps the time of it, so that is no new try. $2: the reasons that may pass, $3: those
-- of a post that is not of this profile. $4 tries in $5 days are enough, and $6 in all.
-- A post outside the dates that apply now is not wanted.
WITH dates AS (
    SELECT CASE WHEN own ? 'date_from' THEN own->>'date_from' ELSE base->>'date_from' END AS first,
           CASE WHEN own ? 'date_to' THEN own->>'date_to' ELSE base->>'date_to' END AS last
    FROM library.profiles
    LEFT JOIN library.settings active ON active.category = 'policy' AND active.name = 'download' AND active.active
    CROSS JOIN LATERAL (SELECT coalesce(profiles.overrides->'selection', '{}') AS own,
                               active.document->'selection' AS base) selection
    WHERE profiles.id = $1
), skips AS (
    SELECT DISTINCT ON (t.post_id) t.post_id, t.defer_reason AS reason
    FROM library.jobs j
    JOIN library.job_posts t ON t.job_id = j.id
    WHERE j.profile_id = $1 AND t.job_state = 'acquisition_skipped'
    ORDER BY t.post_id, t.deferred_at DESC, t.job_id
), open AS (
    SELECT a.post_id, array_agg(DISTINCT a.file_id ORDER BY a.file_id) AS photos,
           max(coalesce(p.removed_at, '-infinity')) AS since, NULL::text AS skipped
    FROM library.posts
    JOIN library.post_photos a ON a.post_id = posts.id AND a.kind = 'photo' AND a.status = 'saved'
    JOIN library.photo_presence p ON p.file_id = a.file_id AND p.shown_file_id IS NULL
    WHERE posts.profile_id = $1 AND posts.status = 'complete' AND posts.skip_reason IS NULL
      AND NOT EXISTS (SELECT FROM library.events e WHERE e.event_type = 'corrected_slide' AND e.asset_id = a.id)
    GROUP BY a.post_id
    UNION ALL
    SELECT skips.post_id, '{}', '-infinity', skips.reason
    FROM skips
    JOIN library.posts ON posts.id = skips.post_id
    WHERE posts.status <> 'complete' AND posts.skip_reason IS NULL
), wanted AS (
    SELECT open.post_id, open.photos, open.skipped, greatest(open.since, asked.at) AS since
    FROM open
    LEFT JOIN (SELECT post_id, max(occurred_at) AS at FROM library.events
        WHERE event_type = 'asked_again' AND profile_id = $1 GROUP BY post_id) asked USING (post_id)
), tries AS (
    SELECT wanted.post_id,
           count(DISTINCT ended.at) FILTER (WHERE ended.at > clock_timestamp() - make_interval(days => $5)) AS recent,
           count(DISTINCT ended.at) AS every,
           max(ended.at) AS last,
           -- None when the last one took everything that there was.
           (array_agg(CASE WHEN t.job_state <> 'accepted' THEN t.defer_reason END ORDER BY ended.at DESC))[1] AS reason,
           bool_or(CASE t.job_state
               WHEN 'acquisition_skipped' THEN t.defer_reason <> ALL($2::text[])
               -- The job took everything that there was.
               WHEN 'accepted' THEN j.state = 'succeeded'
               ELSE t.job_state = 'ownership_skipped' END) AS over
    FROM library.jobs j
    JOIN library.job_posts t ON t.job_id = j.id
    JOIN wanted ON wanted.post_id = t.post_id
    CROSS JOIN LATERAL (SELECT coalesce(t.deferred_at, t.updated_at) AS at) ended
    WHERE j.profile_id = $1 AND ended.at > wanted.since AND t.job_state NOT IN ('discovered', 'outside_window')
      -- Its page was read, and the job ended before the post did. Of a finished post nobody
      -- knows whether the page was opened.
      AND (t.job_state <> 'actionable' OR (wanted.skipped IS NOT NULL AND j.finished_at IS NOT NULL))
      AND (t.discovery_disposition = 'missing_photo' OR t.job_state = 'acquisition_skipped')
    GROUP BY wanted.post_id
), candidates AS (
    SELECT wanted.post_id, wanted.photos, coalesce(wanted.skipped, tries.reason) AS reason,
           coalesce(tries.every, 0) AS tries, tries.last,
           CASE WHEN wanted.skipped = ANY($3::text[]) THEN 'never'
                WHEN posts.publication_calendar_date < dates.first
                  OR posts.publication_calendar_date > dates.last THEN 'outside_dates'
                WHEN tries.over OR tries.every >= $6 THEN 'on_request'
                WHEN tries.recent >= $4 THEN 'later'
                ELSE 'next_run' END AS next
    FROM wanted
    JOIN library.posts ON posts.id = wanted.post_id
    CROSS JOIN dates
    LEFT JOIN tries USING (post_id)
)
