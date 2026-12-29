-- Work that the server began goes on, or is taken up again soon after its time ran out.
SELECT t.kind || ' ' || t.id AS id FROM library.processing_tasks t
WHERE t.kind IN ('verify', 'publish', 'move') AND t.state IN ('leased', 'processing', 'publishing')
  AND t.lease_expires_at IS NOT NULL
  AND t.lease_expires_at < clock_timestamp() - interval '10 minutes'
