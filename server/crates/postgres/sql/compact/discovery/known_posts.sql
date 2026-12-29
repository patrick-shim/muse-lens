-- The newest $2 posts that are surely of profile $1: a photo of them is stored, or a list named
-- them as its own and no job found them to be somebody else's. A page that did not open may
-- have been that. Not every post has a date, so the order is that of the lists, the last first.
SELECT posts.shortcode
FROM library.posts posts
CROSS JOIN LATERAL (
    SELECT max(ARRAY[extract(epoch FROM jobs.created_at), -seen.discovery_position]) AS place,
           bool_or(seen.membership_state = 'verified') AS verified,
           bool_or(seen.job_state = 'ownership_skipped' OR seen.defer_stage = 'membership'
               OR seen.defer_reason IN ('ownership_unverified', 'navigation_failed')) AS doubted
    FROM library.job_posts seen
    JOIN library.jobs jobs ON jobs.id = seen.job_id
    WHERE seen.post_id = posts.id
) lists
WHERE posts.profile_id = $1
  AND ((lists.verified AND lists.doubted IS NOT TRUE)
    OR EXISTS (SELECT 1 FROM library.post_photos photos
               WHERE photos.post_id = posts.id AND photos.file_id IS NOT NULL))
ORDER BY lists.place DESC NULLS LAST, posts.published_at_utc DESC NULLS LAST, posts.id
LIMIT $2
