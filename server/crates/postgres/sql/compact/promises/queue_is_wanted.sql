-- Nothing stands in the queue for a photo that needs it no more.
SELECT t.kind || ' ' || t.id AS id FROM library.processing_tasks t
LEFT JOIN library.receipts r ON r.kind = 'asset' AND CASE t.kind WHEN 'verify' THEN r.id = t.receipt_id ELSE r.upload_id = t.upload_id END
WHERE t.kind IN ('verify', 'publish') AND t.state NOT IN ('succeeded', 'failed', 'quarantined')
  AND r.state IS DISTINCT FROM CASE t.kind WHEN 'verify' THEN 'verifying_existing' ELSE 'publishing' END
