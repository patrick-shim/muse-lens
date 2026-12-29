-- The page of the list after post $7, last found first, with $8 rows at most.
SELECT candidates.post_id, posts.shortcode AS post, posts.canonical_url AS url,
       posts.published_at_utc::timestamptz AS published_at, candidates.reason,
       cardinality(candidates.photos) + candidates.chosen + candidates.larger AS missing_photos, candidates.tries,
       candidates.last AS last_try, candidates.next, (SELECT count(*) FROM candidates) AS total
FROM candidates
JOIN library.posts ON posts.id = candidates.post_id
WHERE $7::bigint IS NULL OR candidates.post_id < $7
ORDER BY candidates.post_id DESC
LIMIT $8
