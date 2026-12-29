SELECT (p.fact->>'byte_size')::bigint AS byte_size,p.fact->>'sha256' AS sha256,
       p.fact->>'sha512' AS sha512,p.fact->>'blake3' AS blake3
  FROM library.publishing_at($2,$3,$4) p
  JOIN library.events t ON t.event_type='archive_publication' AND t.source_key=p.source_key
 WHERE t.task_id<>$1
   FOR UPDATE OF t
