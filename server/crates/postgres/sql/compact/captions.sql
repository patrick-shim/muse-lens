-- Which caption a photo shows and which one a job may write. Whoever writes takes the caption lock of the photo
-- first. A photo has one waiting or leased job. Finished jobs stay as history.
CREATE FUNCTION library.caption_eligible(f bigint, client uuid) RETURNS boolean
 LANGUAGE sql STABLE SET search_path=pg_catalog AS $eligible$
 SELECT EXISTS (SELECT FROM library.clients WHERE id=client AND kind='desktop' AND enabled AND revoked_at IS NULL)
    AND EXISTS (
        SELECT FROM library.photos m
        JOIN library.photo_locations i ON i.file_id=m.id
        JOIN library.storage_roots a ON a.location_key=i.storage_location_key
        WHERE m.id=f AND m.hash_completeness='complete_triple_hash'
          AND i.state IN ('retained','conflicting') AND i.absent_at IS NULL AND i.verified_at IS NOT NULL
          AND i.observed_byte_size=m.byte_size AND m.byte_size>0
          AND a.enabled AND a.verification_status='healthy'
          -- Automatic only without a caption and not known to be without a person.
          AND ((m.current_caption_id IS NULL AND (m.person_result IS NULL OR m.person_result IN ('human','uncertain')))
            OR EXISTS (SELECT FROM library.processing_tasks t WHERE t.file_id=m.id AND t.kind='caption'
              AND t.state IN ('waiting','leased') AND t.requested_by IS NOT NULL)))
$eligible$;

-- Serialise per original across all paths and providers. Bound the lease
-- above the client's maximum 300s request timeout. Never renew on replay.
CREATE FUNCTION library.claim_caption(f bigint, client uuid, service text, model_name text, revision text)
RETURNS uuid LANGUAGE plpgsql SET search_path=pg_catalog AS $claim$
DECLARE ticket uuid;
BEGIN
    IF current_setting('transaction_isolation')<>'read committed'
       OR NOT pg_try_advisory_xact_lock(hashtextextended('caption/'||f,2))
    THEN RETURN NULL; END IF;
    IF octet_length(model_name) NOT BETWEEN 1 AND 128 OR octet_length(revision) NOT BETWEEN 1 AND 80 OR NOT library.caption_eligible(f,client) THEN RETURN NULL; END IF;
    INSERT INTO library.processing_tasks AS c(kind,state,file_id,client_id,attempt,lease_expires_at,provider,model,prompt_revision)
    VALUES('caption','leased',f,client,gen_random_uuid(),clock_timestamp()+interval '6 minutes',service,model_name,revision)
    ON CONFLICT(file_id) WHERE kind='caption' AND state IN ('waiting','leased') DO UPDATE SET state='leased', client_id=excluded.client_id, attempt=excluded.attempt,
      lease_expires_at=excluded.lease_expires_at,provider=excluded.provider,model=excluded.model,
      prompt_revision=excluded.prompt_revision
    WHERE c.state='waiting' OR c.lease_expires_at<=clock_timestamp()
    RETURNING attempt INTO ticket;
    RETURN ticket;
END
$claim$;

-- Returns the saved caption, also when it is only offered beside the current one.
CREATE FUNCTION library.complete_caption(f bigint, client uuid, ticket uuid, body text)
RETURNS bigint LANGUAGE plpgsql SET search_path=pg_catalog AS $finish$
DECLARE c library.processing_tasks%ROWTYPE;
        now_shown bigint; shown_origin text;
        saved_caption_id bigint;
BEGIN
    IF current_setting('transaction_isolation')<>'read committed'
       OR body IS NULL OR octet_length(body) NOT BETWEEN 1 AND 4096
       OR body<>btrim(body) OR body ~ '[[:cntrl:]]'
    THEN RETURN NULL; END IF;
    PERFORM pg_advisory_xact_lock(hashtextextended('caption/'||f,2));
    SELECT * INTO c FROM library.processing_tasks
      WHERE kind='caption' AND file_id=f AND client_id=client AND attempt=ticket FOR UPDATE;
    IF NOT FOUND OR NOT EXISTS(SELECT FROM library.clients WHERE id=client AND kind='desktop' AND enabled AND revoked_at IS NULL)
    THEN RETURN NULL; END IF;
    IF c.caption_id IS NOT NULL THEN
        RETURN (SELECT id FROM library.captions WHERE id=c.caption_id AND file_id=f AND caption=body);
    END IF;
    IF c.state<>'leased' OR c.lease_expires_at<=clock_timestamp() THEN RETURN NULL; END IF;
    IF NOT (SELECT present FROM library.photo_presence WHERE file_id=f) THEN
        UPDATE library.processing_tasks SET state='cancelled',error_type='photo_removed',finished_at=clock_timestamp()
          WHERE id=c.id;
        RETURN NULL;
    END IF;
    PERFORM FROM library.photos WHERE id=f FOR NO KEY UPDATE;
    SELECT p.current_caption_id,o.origin INTO now_shown,shown_origin
      FROM library.photos p LEFT JOIN library.captions o ON o.id=p.current_caption_id WHERE p.id=f;
    INSERT INTO library.captions(file_id,origin,caption,details,provider,model,prompt_revision,supersedes_id)
      VALUES(f,'model',body,'{}',c.provider,c.model,c.prompt_revision,now_shown) RETURNING id INTO saved_caption_id;
    IF c.requested_by IS NOT NULL AND now_shown=c.base_caption_id AND shown_origin<>'human' THEN
        UPDATE library.photos SET current_caption_id=saved_caption_id WHERE id=f;
    END IF;
    UPDATE library.processing_tasks SET caption_id=saved_caption_id,state='saved',finished_at=clock_timestamp()
      WHERE id=c.id;
    RETURN saved_caption_id;
END
$finish$;

-- The owner saves a text. NULL when another caption than shown is current now.
CREATE FUNCTION library.save_caption(f bigint, shown bigint, body text)
RETURNS bigint LANGUAGE plpgsql SET search_path=pg_catalog AS $save$
DECLARE saved bigint;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended('caption/'||f,2));
    PERFORM FROM library.photos WHERE id=f AND current_caption_id IS NOT DISTINCT FROM shown FOR NO KEY UPDATE;
    IF NOT FOUND THEN RETURN NULL; END IF;
    INSERT INTO library.captions(file_id,origin,caption,details,supersedes_id)
      VALUES(f,'human',body,'{}',shown) RETURNING id INTO saved;
    UPDATE library.photos SET current_caption_id=saved WHERE id=f;
    RETURN saved;
END
$save$;
-- The owner goes back to an earlier caption or takes an offered one, also one of a photo
-- that this one replaces. Returns what is current then, NULL as above or without that caption.
CREATE FUNCTION library.choose_caption(f bigint, shown bigint, wanted bigint)
RETURNS bigint LANGUAGE plpgsql SET search_path=pg_catalog AS $choose$
DECLARE c library.captions%ROWTYPE; chosen bigint:=wanted;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended('caption/'||f,2));
    PERFORM FROM library.photos WHERE id=f AND current_caption_id IS NOT DISTINCT FROM shown FOR NO KEY UPDATE;
    IF NOT FOUND THEN RETURN NULL; END IF;
    SELECT * INTO c FROM library.captions WHERE id=wanted;
    IF NOT FOUND THEN RETURN NULL; END IF;
    IF c.file_id<>f THEN
        IF NOT EXISTS(SELECT FROM library.offered_captions o WHERE o.file_id=f AND o.caption_id=wanted) THEN RETURN NULL; END IF;
        INSERT INTO library.captions(file_id,origin,caption,details,supersedes_id)
          VALUES(f,'human',c.caption,jsonb_build_object('carried_from',c.id),shown) RETURNING id INTO chosen;
    END IF;
    UPDATE library.photos SET current_caption_id=chosen WHERE id=f;
    INSERT INTO library.events(event_type,source_key,occurred_at,actor,file_id,detail)
      VALUES('caption_chosen',gen_random_uuid()::text,clock_timestamp(),'owner',f,jsonb_build_object('from',shown,'to',chosen));
    RETURN chosen;
END
$choose$;
-- The owner presses Regenerate. Returns the one active job of the photo. A job that is
-- running already for another reason becomes this request.
CREATE FUNCTION library.regenerate_caption(f bigint, who text)
RETURNS uuid LANGUAGE plpgsql SET search_path=pg_catalog AS $again$
DECLARE job uuid;
BEGIN
    PERFORM pg_advisory_xact_lock(hashtextextended('caption/'||f,2));
    IF NOT coalesce((SELECT present FROM library.photo_presence WHERE file_id=f),false) THEN RETURN NULL; END IF;
    INSERT INTO library.processing_tasks AS t(kind,state,file_id,base_caption_id,requested_by)
      SELECT 'caption','waiting',f,current_caption_id,who FROM library.photos WHERE id=f
    ON CONFLICT(file_id) WHERE kind='caption' AND state IN ('waiting','leased') DO UPDATE
      SET requested_by=excluded.requested_by,base_caption_id=excluded.base_caption_id
    RETURNING id INTO job;
    RETURN job;
END
$again$;
-- Only a request that still waits for a computer can be cancelled.
CREATE FUNCTION library.cancel_caption(job uuid) RETURNS boolean LANGUAGE sql SET search_path=pg_catalog AS $cancel$
 WITH done AS (
  UPDATE library.processing_tasks SET state='cancelled',error_type='cancelled',finished_at=clock_timestamp()
  WHERE id=job AND kind='caption' AND state='waiting' RETURNING 1)
 SELECT EXISTS(SELECT FROM done)
$cancel$;
-- The newest caption the owner wrote for a photo that this one replaces, unless it was taken.
CREATE VIEW library.offered_captions AS
SELECT p.id AS file_id,c.id AS caption_id,c.caption,c.created_at
FROM library.photos p
CROSS JOIN LATERAL (
    WITH RECURSIVE earlier(id) AS (
        SELECT related_file_id FROM library.photo_links WHERE file_id=p.id AND reason='edited'
        UNION
        SELECT k.related_file_id FROM earlier e JOIN library.photo_links k ON k.file_id=e.id AND k.reason='edited')
    SELECT o.id,o.caption,o.created_at FROM library.captions o JOIN earlier e ON e.id=o.file_id
    WHERE o.origin='human' AND e.id<>p.id ORDER BY o.created_at DESC,o.id DESC LIMIT 1) c
WHERE NOT EXISTS(SELECT FROM library.captions t WHERE t.file_id=p.id AND (t.details->>'carried_from')::bigint=c.id);
REVOKE EXECUTE ON FUNCTION library.caption_eligible(bigint,uuid),
    library.claim_caption(bigint,uuid,text,text,text),
    library.complete_caption(bigint,uuid,uuid,text),library.save_caption(bigint,bigint,text),
    library.choose_caption(bigint,bigint,bigint),library.regenerate_caption(bigint,text),
    library.cancel_caption(uuid) FROM PUBLIC;
