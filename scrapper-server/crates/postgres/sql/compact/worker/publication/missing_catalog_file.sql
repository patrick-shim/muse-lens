-- A worker did not find the file. That is the first absence. The place ends only after a
-- complete listing. The last time the file was seen is never later than the start of the
-- listing that absent_at stands for. The photo is locked before its place, as everywhere.
WITH photo AS MATERIALIZED (
    SELECT id FROM library.photos WHERE id=(SELECT file_id FROM library.photo_locations WHERE id=$2) FOR NO KEY UPDATE)
UPDATE library.photo_locations AS t SET absent_at=coalesce(t.absent_at,
    CASE WHEN pg_input_is_valid(t.last_seen_at,'timestamptz') THEN least(t.last_seen_at::timestamptz,$1::text::timestamptz)
     ELSE '-infinity' END)
FROM photo WHERE t.id=$2 AND t.file_id=photo.id AND t.state IN ('retained','conflicting')
