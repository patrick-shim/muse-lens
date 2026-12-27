-- The posts for one run: the ones tried least, then the newest. $7: a full pass that the owner
-- started also tries those that are otherwise given up. $8 posts at most, and $9 in one day
-- for all profiles.
SELECT candidates.post_id AS post, candidates.photos,
       coalesce((SELECT array_agg(byte_size) FROM library.photos WHERE id = ANY(candidates.photos)), '{}') AS sizes
FROM candidates
JOIN library.posts ON posts.id = candidates.post_id
WHERE next = 'next_run' OR ($7 AND next IN ('later', 'on_request'))
ORDER BY candidates.tries, posts.published_at_utc DESC NULLS LAST, candidates.post_id DESC
LIMIT (SELECT greatest(0, least($8, $9 - count(*))) FROM library.job_posts
    WHERE discovery_disposition = 'missing_photo' AND created_at > clock_timestamp() - interval '1 day')
