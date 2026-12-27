-- Where to look first. The worker hashes the file itself, so an old record without SHA-512
-- or one whose file was not found the last time counts as well.
SELECT l.filename::text AS filename
  FROM library.photo_locations l JOIN library.photos p ON p.id=l.file_id
 WHERE l.storage_location_key=$1 AND coalesce(l.relative_directory,'')=$2
   AND l.state IN ('retained','conflicting')
   AND p.byte_size=$3 AND p.sha256=$4 AND (p.sha512 IS NULL OR p.sha512=$5) AND p.blake3=$6
 ORDER BY lower(l.filename),l.filename,l.id
 LIMIT $7
