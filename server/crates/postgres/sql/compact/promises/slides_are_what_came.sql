-- What a computer sent for a slide and the server kept has the bytes that it promised.
SELECT 'receipt ' || r.id AS id FROM library.receipts r
WHERE r.kind = 'asset' AND r.state = 'retained'
  AND NOT EXISTS (SELECT FROM library.events v JOIN library.photos p ON p.id = v.file_id
      WHERE v.event_type = 'file_version' AND v.source_key = jsonb_build_array(r.verified_file_version_id)::text
        AND (p.byte_size, p.sha256, p.sha512, p.blake3) = (r.byte_size, r.sha256, r.sha512, r.blake3))
