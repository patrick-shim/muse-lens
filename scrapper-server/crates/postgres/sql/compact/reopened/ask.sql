-- The owner wants these posts of profile $1 tried again, or when $7 is empty all of them, except
-- those where the last try took everything and still kept no photo. Their
-- tries count from now on. $8: the request, $9: who asked.
, chosen AS (
    SELECT candidates.post_id FROM candidates
    JOIN library.posts ON posts.id = candidates.post_id
    WHERE next NOT IN ('never', 'outside_dates') AND CASE WHEN cardinality($7::text[]) = 0
        THEN next <> 'on_request' OR reason IS NOT NULL ELSE posts.shortcode = ANY($7) END
), noted AS (
    INSERT INTO library.events(event_type, source_key, occurred_at, actor, profile_id, post_id, detail)
    SELECT 'asked_again', jsonb_build_array(post_id, $8::uuid)::text, clock_timestamp(), $9, $1, post_id, '{}'
    FROM chosen
    RETURNING post_id
)
SELECT count(*) FROM noted
