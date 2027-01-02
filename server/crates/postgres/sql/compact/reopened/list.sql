-- The page of the list after post $7, last found first, with $8 rows at most.
SELECT candidates.post_id, posts.shortcode AS post, posts.canonical_url AS url,
       posts.published_at_utc::timestamptz AS published_at,
       -- Everything was taken, and the last look at a photo that is missing saw no person in it.
       coalesce(candidates.reason, CASE WHEN candidates.tries > 0 AND EXISTS (
           SELECT FROM library.post_photos a
           CROSS JOIN LATERAL (SELECT r.state, r.analysis FROM library.receipts r
               WHERE r.kind = 'asset' AND r.asset_id = a.id ORDER BY r.created_at DESC LIMIT 1) looked
           WHERE a.post_id = candidates.post_id AND a.file_id = ANY(candidates.photos)
             AND looked.state = 'filtered' AND NOT coalesce(looked.analysis ? 'left_post_at', false))
           THEN 'no_person'
           -- Or the post has it no more, or the same photo is saved as another one of the post.
           WHEN candidates.next = 'on_request' AND cardinality(candidates.photos) > 0 THEN 'nothing_more' END) AS reason,
       cardinality(candidates.photos) + candidates.chosen + candidates.larger AS missing_photos, candidates.tries,
       candidates.last AS last_try, candidates.next, (SELECT count(*) FROM candidates) AS total
FROM candidates
JOIN library.posts ON posts.id = candidates.post_id
WHERE $7::bigint IS NULL OR candidates.post_id < $7
ORDER BY candidates.post_id DESC
LIMIT $8
