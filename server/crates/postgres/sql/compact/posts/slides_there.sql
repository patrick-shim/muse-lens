-- Those of the records $1 whose photo is on the NAS, itself or as its edited copy.
SELECT a.slide_index FROM library.post_photos a
JOIN library.photo_presence here ON here.file_id = a.file_id AND here.shown_file_id IS NOT NULL
WHERE a.id = ANY($1) AND a.status <> 'filtered'
ORDER BY a.slide_index
