-- The posts of profile $1 without all of their photos on the NAS, and when each is opened
-- again. This is the only place that decides it. Four kinds:
-- * A finished post with a photo that is neither on the NAS nor replaced there by its edited
--   copy. A photo without a person is 'filtered' and not missing.
-- * A finished post with a filtered photo that the owner chose by hand.
-- * A finished post with a photo that the owner wants larger, until a try took what there was.
-- * A post that a run skipped and none finished since.
-- A photo that came and could not be stored leaves its slide of a finished post at 'processing' or
-- 'error'. It is missing as before, once its upload has come to its end.
-- A try counts from the last loss, or from when the owner asked again. A job that takes over
-- a skip keeps the time of it, so that is no new try. $2: the reasons that may pass, $3: those
-- of a post that is not of this profile. The remaining one says that the list does not show the
-- post any more. A list that stopped too early says so too, so it takes two of them.
-- $4 tries in $5 days are enough, and $6 in all.
-- A post that a job found to be somebody else's is never opened again, whatever else is known.
-- A post outside the dates that apply now is not wanted.
WITH dates AS (
    SELECT CASE WHEN own ? 'date_from' THEN own->>'date_from' ELSE base->>'date_from' END AS first,
           CASE WHEN own ? 'date_to' THEN own->>'date_to' ELSE base->>'date_to' END AS last
    FROM library.profiles
    LEFT JOIN library.settings active ON active.category = 'policy' AND active.name = 'download' AND active.active
    CROSS JOIN LATERAL (SELECT coalesce(profiles.overrides->'selection', '{}') AS own,
                               active.document->'selection' AS base) selection
    WHERE profiles.id = $1
), others AS (
    SELECT DISTINCT t.post_id
    FROM library.jobs j
    JOIN library.job_posts t ON t.job_id = j.id
    WHERE j.profile_id = $1 AND t.job_state = 'ownership_skipped'
), skips AS (
    SELECT DISTINCT ON (t.post_id) t.post_id, t.defer_reason AS reason
    FROM library.jobs j
    JOIN library.job_posts t ON t.job_id = j.id
    WHERE j.profile_id = $1 AND t.job_state = 'acquisition_skipped'
    ORDER BY t.post_id, t.deferred_at DESC, t.job_id
), wishes AS (
    SELECT asset_id, (detail->>'instead_of')::bigint AS instead_of
    FROM library.events WHERE event_type = 'photo_wanted' AND profile_id = $1
), choices AS (
    SELECT asset_id FROM wishes WHERE instead_of IS NULL
), larger AS (
    SELECT a.id FROM wishes
    JOIN library.post_photos a ON a.id = wishes.asset_id AND a.status <> 'filtered' AND a.file_id = wishes.instead_of
    JOIN library.photo_presence here ON here.file_id = a.file_id AND here.present
), open AS (
    SELECT a.post_id,
           coalesce(array_agg(DISTINCT a.file_id ORDER BY a.file_id) FILTER (WHERE p.file_id IS NOT NULL), '{}') AS photos,
           count(DISTINCT a.id) FILTER (WHERE a.status = 'filtered' OR a.file_id IS NULL) AS chosen,
           count(DISTINCT a.id) FILTER (WHERE a.id IN (SELECT id FROM larger)) AS larger,
           max(coalesce(p.removed_at, '-infinity')) AS since, NULL::text AS skipped
    FROM library.posts
    JOIN library.post_photos a ON a.post_id = posts.id AND a.kind = 'photo'
    LEFT JOIN library.photo_presence p ON a.status <> 'filtered' AND p.file_id = a.file_id AND p.shown_file_id IS NULL
    WHERE (p.file_id IS NOT NULL OR ((a.status = 'filtered' OR a.file_id IS NULL) AND a.id IN (SELECT asset_id FROM choices))
        OR a.id IN (SELECT id FROM larger))
      AND posts.profile_id = $1 AND posts.status = 'complete' AND posts.skip_reason IS NULL
      AND (a.status IN ('saved', 'filtered') OR NOT EXISTS (SELECT FROM library.processing_tasks u
          WHERE u.kind = 'upload' AND u.asset_id = a.id AND u.state IN ('staged', 'processing', 'publishing')))
      AND NOT EXISTS (SELECT FROM library.events e WHERE e.event_type = 'corrected_slide' AND e.asset_id = a.id)
    GROUP BY a.post_id
    UNION ALL
    SELECT skips.post_id, '{}', (SELECT count(*) FROM library.post_photos a
        WHERE a.post_id = skips.post_id AND a.status = 'filtered' AND a.id IN (SELECT asset_id FROM choices)),
        0, '-infinity', skips.reason
    FROM skips
    JOIN library.posts ON posts.id = skips.post_id
    WHERE posts.status <> 'complete' AND posts.skip_reason IS NULL
), wanted AS (
    SELECT open.post_id, open.photos, open.chosen, open.larger, open.skipped, greatest(open.since, asked.at) AS since,
           coalesce(asked.at >= open.since, false) AS asked
    FROM open
    LEFT JOIN (SELECT post_id, max(occurred_at) AS at FROM library.events
        WHERE event_type IN ('asked_again', 'photo_wanted') AND profile_id = $1 GROUP BY post_id) asked USING (post_id)
), tries AS (
    SELECT wanted.post_id,
           count(DISTINCT ended.at) FILTER (WHERE ended.at > clock_timestamp() - make_interval(days => $5)) AS recent,
           count(DISTINCT ended.at) AS every,
           max(ended.at) AS last,
           -- None when the last one took everything that there was.
           (array_agg(CASE WHEN t.job_state <> 'accepted' THEN t.defer_reason END ORDER BY ended.at DESC))[1] AS reason,
           bool_or(CASE t.job_state
               WHEN 'acquisition_skipped' THEN t.defer_reason = ANY($3::text[])
               -- The job took everything that there was. A photo that is still only chosen was
               -- chosen after the job had passed it.
               WHEN 'accepted' THEN j.state = 'succeeded' AND wanted.chosen = 0
               ELSE false END)
           OR count(DISTINCT ended.at) FILTER (WHERE t.job_state = 'acquisition_skipped'
               AND t.defer_reason <> ALL($2::text[])) > 1 AS over
    FROM library.jobs j
    JOIN library.job_posts t ON t.job_id = j.id
    JOIN wanted ON wanted.post_id = t.post_id
    CROSS JOIN LATERAL (SELECT coalesce(t.deferred_at, t.updated_at) AS at) ended
    WHERE j.profile_id = $1 AND ended.at > wanted.since
      -- One that a job left to the next was not tried.
      AND t.job_state NOT IN ('discovered', 'outside_window', 'deferred_limit')
      -- Its page was read, and the job ended before the post did. Of a finished post nobody
      -- knows whether the page was opened.
      AND (t.job_state <> 'actionable' OR (wanted.skipped IS NOT NULL AND j.finished_at IS NOT NULL))
      AND (t.discovery_disposition = 'missing_photo' OR t.job_state = 'acquisition_skipped')
    GROUP BY wanted.post_id
), candidates AS (
    SELECT wanted.post_id, wanted.photos, wanted.chosen, wanted.larger, wanted.asked,
           CASE WHEN others.post_id IS NOT NULL THEN 'ownership_unverified'
                ELSE coalesce(wanted.skipped, tries.reason) END AS reason,
           coalesce(tries.every, 0) AS tries, tries.last,
           CASE WHEN others.post_id IS NOT NULL OR wanted.skipped = ANY($3::text[]) THEN 'never'
                WHEN posts.publication_calendar_date < dates.first
                  OR posts.publication_calendar_date > dates.last THEN 'outside_dates'
                WHEN tries.over OR tries.every >= $6 THEN 'on_request'
                WHEN tries.recent >= $4 THEN 'later'
                ELSE 'next_run' END AS next
    FROM wanted
    JOIN library.posts ON posts.id = wanted.post_id
    CROSS JOIN dates
    LEFT JOIN tries USING (post_id)
    LEFT JOIN others USING (post_id)
    WHERE wanted.skipped IS NOT NULL OR cardinality(wanted.photos) + wanted.chosen > 0 OR tries.over IS NOT TRUE
)
