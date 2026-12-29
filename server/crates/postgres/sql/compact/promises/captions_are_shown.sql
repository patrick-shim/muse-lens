-- One of the captions of a photo is the one that is shown.
SELECT 'photo ' || p.id AS id FROM library.photos p
WHERE p.current_caption_id IS NULL AND EXISTS (SELECT FROM library.captions c WHERE c.file_id = p.id)
