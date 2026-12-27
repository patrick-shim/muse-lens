-- The file is there or cannot be judged, but the check of its bytes failed. That is no absence.
-- Nobody uses it until the next synchronization read it again.
WITH photo AS MATERIALIZED (
    SELECT id FROM library.photos WHERE id=(SELECT file_id FROM library.photo_locations WHERE id=$1) FOR NO KEY UPDATE)
UPDATE library.photo_locations AS t SET verified_at=NULL,observed_mtime_ns=NULL
FROM photo WHERE t.id=$1 AND t.file_id=photo.id AND t.state IN ('retained','conflicting')
