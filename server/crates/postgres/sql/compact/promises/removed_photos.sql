-- A photo is marked as removed while all of its places ended, and only then. As track_place.
SELECT 'photo ' || p.id AS id FROM library.photos p
LEFT JOIN (SELECT l.file_id, bool_or(l.state IN ('missing', 'deleted', 'trashed'))
        AND NOT bool_or(l.state IN ('retained', 'conflicting') AND r.archive_uuid IS NOT NULL) AS gone
    FROM library.photo_locations l JOIN library.storage_roots r ON r.location_key = l.storage_location_key
    GROUP BY l.file_id) places ON places.file_id = p.id
WHERE (p.removed_at IS NOT NULL) <> coalesce(places.gone, false)
