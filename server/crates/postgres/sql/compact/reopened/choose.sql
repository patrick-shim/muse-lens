-- The posts for one run: those with a photo that the owner chose, those that the owner asked
-- for and that were not tried since, the ones tried least, then the newest. $7: a full pass
-- that the owner started also tries those that are otherwise given up. $8 posts at most and,
-- beyond them, only what the owner asked for: each further run would read the list once more.
-- Those that the list did not show are taken last and are $11 at most, unless the owner asked: the
-- whole list may be read twice for each. $9 in one day for all profiles, and $10 of those that
-- nobody asked for.
SELECT post, photos, sizes
FROM (
    SELECT candidates.post_id AS post, candidates.photos,
           coalesce((SELECT array_agg(byte_size) FROM library.photos WHERE id = ANY(candidates.photos)), '{}') AS sizes,
           candidates.asked AND candidates.tries = 0 AS asked, gone,
           row_number() OVER (PARTITION BY gone ORDER BY candidates.tries, posts.published_at_utc DESC NULLS LAST,
               candidates.post_id DESC) AS among_these,
           row_number() OVER (ORDER BY candidates.chosen > 0 DESC, candidates.asked AND candidates.tries = 0 DESC,
               gone, candidates.tries, posts.published_at_utc DESC NULLS LAST, candidates.post_id DESC) AS place
    FROM candidates
    JOIN library.posts ON posts.id = candidates.post_id
    CROSS JOIN LATERAL (SELECT coalesce(candidates.reason <> ALL($2), false) AS gone) list
    WHERE next = 'next_run' OR ($7 AND next IN ('later', 'on_request'))
) waiting
CROSS JOIN (SELECT count(*) AS opened FROM library.job_posts
    WHERE discovery_disposition = 'missing_photo' AND job_state <> 'deferred_limit'
      AND created_at > clock_timestamp() - interval '1 day') today
WHERE (place <= least($8, $10 - opened) AND ($7 OR NOT gone OR among_these <= $11))
   OR (asked AND place <= $9 - opened)
ORDER BY place
