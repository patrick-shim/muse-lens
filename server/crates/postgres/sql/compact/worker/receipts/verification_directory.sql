-- Every folder where the photo should be, also one that was not found the last time or whose
-- record has no SHA-512. No filename heuristics. The worker opens and hashes the file itself.
SELECT l.relative_directory
  FROM library.photo_locations l JOIN library.photos p ON p.id=l.file_id
 WHERE l.storage_location_key=$1 AND l.state IN ('retained','conflicting')
   AND l.relative_directory IS NOT NULL
   AND (p.byte_size,p.sha256,p.blake3)=($2,$3,$5) AND (p.sha512 IS NULL OR p.sha512=$4)
   AND l.relative_directory COLLATE "C"<>$6
   AND l.relative_directory COLLATE "C">$7
 GROUP BY l.relative_directory
 ORDER BY l.relative_directory COLLATE "C" LIMIT 32
