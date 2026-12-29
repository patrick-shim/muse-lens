-- A photo that waits for the server is in its queue. For a moment after it arrived it is not yet.
SELECT 'receipt ' || r.id AS id FROM library.receipts r
WHERE r.kind = 'asset' AND r.updated_at < clock_timestamp() - interval '10 minutes'
  AND CASE r.state
    WHEN 'verifying_existing' THEN NOT EXISTS (SELECT FROM library.processing_tasks t
        WHERE t.kind = 'verify' AND t.receipt_id = r.id AND t.state NOT IN ('succeeded', 'failed', 'quarantined'))
    WHEN 'publishing' THEN NOT EXISTS (SELECT FROM library.processing_tasks t
        WHERE t.kind = 'publish' AND t.upload_id = r.upload_id AND t.state NOT IN ('succeeded', 'failed', 'quarantined'))
    ELSE false END
