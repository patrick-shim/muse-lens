-- The last job that brought each of the photos $1, or that found it on the NAS. A photo that no
-- app collected has none.
SELECT DISTINCT ON (a.file_id) a.file_id AS photo,r.job_id
FROM library.post_photos a
JOIN library.receipts r ON r.kind='asset' AND r.asset_id=a.id AND r.state='retained'
WHERE a.file_id=ANY($1::bigint[])
ORDER BY a.file_id,r.terminal_at DESC,r.id
