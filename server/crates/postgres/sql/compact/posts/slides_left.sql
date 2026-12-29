-- The records $2 of post $1 are of slides that the page does not have any more. A photo that was
-- never taken cannot be taken now, so it does not keep its job from the end.
UPDATE library.post_photos SET
    response_metadata = CASE WHEN id = ANY($2)
        THEN jsonb_build_object('left_post_at', $3::text) || response_metadata
        ELSE response_metadata - 'left_post_at' END,
    status = CASE WHEN id <> ALL($2) OR status IN ('saved', 'filtered', 'skipped_video') THEN status
        WHEN kind = 'video' THEN 'skipped_video' ELSE 'filtered' END,
    updated_at = $3
WHERE post_id = $1 AND (id = ANY($2)) <> (response_metadata ? 'left_post_at')
