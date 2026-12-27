-- Links between photos. The scanner decides when, these keep the rules.
-- Both caption locks, always before the photos, as captions.sql does.
CREATE FUNCTION library.lock_captions(one bigint, other bigint) RETURNS void LANGUAGE plpgsql
SET search_path=pg_catalog AS $$
BEGIN
 PERFORM pg_advisory_xact_lock(hashtextextended('caption/'||least(one,other),2));
 PERFORM pg_advisory_xact_lock(hashtextextended('caption/'||greatest(one,other),2));
END $$;
-- Give a photo the captions of the one it replaces, as core/src/caption_rules.rs says.
-- The caller holds the locks of lock_captions.
CREATE FUNCTION library.carry_caption(newer bigint, older bigint) RETURNS void LANGUAGE plpgsql
SET search_path=pg_catalog AS $$
DECLARE c library.captions%ROWTYPE; carried bigint;
BEGIN
 -- Only the file information changed. Unknown sizes or hashes are equal to nothing.
 IF NOT EXISTS(SELECT FROM library.photos a JOIN library.photos b ON b.id=older
   JOIN library.photo_hashes x ON x.file_id=a.id JOIN library.photo_hashes y ON y.file_id=b.id
   WHERE a.id=newer AND (a.pixel_width,a.pixel_height)=(b.pixel_width,b.pixel_height)
    AND (x.hash_profile,x.phash,x.dhash,x.ahash)=(y.hash_profile,y.phash,y.dhash,y.ahash))
  -- What the owner wrote for the newer photo stays.
  OR EXISTS(SELECT FROM library.photos p JOIN library.captions o ON o.id=p.current_caption_id
   WHERE p.id=newer AND o.origin='human')
 THEN RETURN; END IF;
 SELECT o.* INTO c FROM library.photos p JOIN library.captions o ON o.id=p.current_caption_id WHERE p.id=older;
 IF NOT FOUND THEN RETURN; END IF;
 -- An import is identified by its snapshot and path, and the copy needs its own.
 INSERT INTO library.captions(file_id,origin,caption,details,provider,model,prompt_revision,snapshot_sha256,source_path)
 VALUES(newer,c.origin,c.caption,c.details||jsonb_build_object('carried_from',c.id),c.provider,c.model,c.prompt_revision,
  c.snapshot_sha256,CASE WHEN c.origin='import' THEN 'carried/'||newer||'/'||c.id||'/'||c.source_path END)
 RETURNING id INTO carried;
 UPDATE library.photos SET current_caption_id=carried WHERE id=newer;
END $$;
-- A photo of the owner took the path of another one: a new file, or a copy that was
-- registered before. False when it is a photo of its own.
CREATE FUNCTION library.link_edited_photo(copy bigint, original bigint) RETURNS boolean LANGUAGE plpgsql
SET search_path=pg_catalog AS $$
DECLARE o library.photos%ROWTYPE;
BEGIN
 PERFORM library.lock_captions(copy,original);
 PERFORM FROM library.photos WHERE id IN (copy,original) ORDER BY id FOR NO KEY UPDATE;
 SELECT * INTO STRICT o FROM library.photos WHERE id=original;
 IF NOT EXISTS(SELECT FROM library.photos WHERE id=copy AND id<>original AND added_via='owner'
    AND added_at IS NOT NULL AND (o.added_at IS NULL OR added_at>o.added_at))
  OR EXISTS(SELECT FROM library.post_photos WHERE file_id=copy)
  OR EXISTS(SELECT FROM library.photo_links WHERE file_id=copy AND reason='edited')
 THEN RETURN false; END IF;
 INSERT INTO library.photo_links(file_id,related_file_id,reason) VALUES(copy,original,'edited');
 UPDATE library.photos SET added_at=o.added_at,added_via=o.added_via WHERE id=copy;
 PERFORM library.carry_caption(copy,original);
 RETURN true;
END $$;
REVOKE EXECUTE ON FUNCTION library.lock_captions(bigint,bigint),library.carry_caption(bigint,bigint),library.link_edited_photo(bigint,bigint) FROM PUBLIC;
