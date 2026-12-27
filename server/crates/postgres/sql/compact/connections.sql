-- A waiting request is an enrollment row with a protocol version, named by the app's own
-- request ID. An old enrollment code has none. The accepted request becomes the key of the
-- computer, so nothing else remains of it. Values are those of core/src/limits.rs.
-- Answers waiting, accepted, declined, expired, full or refused.
CREATE FUNCTION library.request_connection(request uuid, key_sha256 bytea, computer text, os text,
 version text, protocol integer, features jsonb) RETURNS text LANGUAGE plpgsql SET search_path=pg_catalog AS $$
DECLARE r library.clients%ROWTYPE;
BEGIN
 PERFORM pg_advisory_xact_lock(hashtextextended('connections',4));
 SELECT * INTO r FROM library.clients WHERE id=request FOR UPDATE;
 IF FOUND THEN RETURN CASE WHEN r.token_sha256=key_sha256 THEN library.connection_state(request,key_sha256) ELSE 'refused' END; END IF;
 IF protocol IS NULL OR computer IS NULL OR char_length(computer) NOT BETWEEN 1 AND 64 OR octet_length(key_sha256)<>32
  OR EXISTS(SELECT FROM library.clients WHERE token_sha256=key_sha256) THEN RETURN 'refused'; END IF;
 DELETE FROM library.clients WHERE kind='enrollment' AND protocol_version IS NOT NULL AND expires_at<=clock_timestamp();
 IF (SELECT count(*) FROM library.clients WHERE kind='enrollment' AND protocol_version IS NOT NULL AND revoked_at IS NULL)>=5
 THEN RETURN 'full'; END IF;
 INSERT INTO library.clients(id,kind,token_sha256,name,os_name,app_version,protocol_version,capabilities,created_at,expires_at)
 VALUES(request,'enrollment',key_sha256,computer,os,version,protocol,features,clock_timestamp(),clock_timestamp()+interval '10 minutes');
 RETURN 'waiting';
END $$;
-- What the app hears. A request that left no row had expired.
CREATE FUNCTION library.connection_state(request uuid, key_sha256 bytea) RETURNS text LANGUAGE sql STABLE
SET search_path=pg_catalog AS $$
 SELECT coalesce((SELECT CASE WHEN r.kind='credential' THEN CASE WHEN r.revoked_at IS NULL THEN 'accepted' ELSE 'refused' END
   WHEN r.kind<>'enrollment' OR r.protocol_version IS NULL THEN 'refused'
   WHEN r.revoked_at IS NOT NULL THEN 'declined' WHEN r.expires_at<=clock_timestamp() THEN 'expired' ELSE 'waiting' END
  FROM library.clients r WHERE r.id=request AND r.token_sha256=key_sha256),'expired')
$$;
-- The owner accepts. same: the computer it was before, whose old key ends. Otherwise a
-- name in use gets a number. Returns the computer, the same one for a repeated press, or
-- NULL when the request expired or was declined.
CREATE FUNCTION library.accept_connection(request uuid, same uuid) RETURNS uuid LANGUAGE plpgsql
SET search_path=pg_catalog AS $$
DECLARE r library.clients%ROWTYPE; computer uuid; label text; n integer:=1;
BEGIN
 PERFORM pg_advisory_xact_lock(hashtextextended('connections',4));
 SELECT * INTO r FROM library.clients WHERE id=request FOR UPDATE;
 IF NOT FOUND THEN RETURN NULL; END IF;
 IF r.kind='credential' THEN RETURN r.client_id; END IF;
 IF r.kind<>'enrollment' OR r.protocol_version IS NULL OR r.revoked_at IS NOT NULL OR r.expires_at<=clock_timestamp()
 THEN RETURN NULL; END IF;
 IF same IS NOT NULL THEN
  UPDATE library.clients SET enabled=true,revoked_at=NULL,os_name=r.os_name,app_version=r.app_version,
   protocol_version=r.protocol_version,capabilities=r.capabilities
  WHERE id=same AND kind='desktop' RETURNING id INTO STRICT computer;
  UPDATE library.clients SET revoked_at=clock_timestamp() WHERE kind='credential' AND client_id=computer AND revoked_at IS NULL;
 ELSE
  label:=r.name;
  WHILE EXISTS(SELECT FROM library.clients WHERE kind='desktop' AND library.portable_key(name)=library.portable_key(label)) LOOP
   n:=n+1; label:=rtrim(left(r.name,63-char_length(n::text)))||' '||n;
  END LOOP;
  INSERT INTO library.clients(kind,name,os_name,app_version,protocol_version,capabilities,enabled,created_at)
  VALUES('desktop',label,r.os_name,r.app_version,r.protocol_version,r.capabilities,true,clock_timestamp()) RETURNING id INTO computer;
 END IF;
 UPDATE library.clients SET kind='credential',client_id=computer,name=NULL,os_name=NULL,app_version=NULL,
  protocol_version=NULL,capabilities=NULL,expires_at=NULL WHERE id=request;
 RETURN computer;
END $$;
-- True when the request is declined afterwards. It stays until it would have expired, so
-- that the app hears it.
CREATE FUNCTION library.decline_connection(request uuid) RETURNS boolean LANGUAGE sql SET search_path=pg_catalog AS $$
 WITH done AS (UPDATE library.clients SET revoked_at=coalesce(revoked_at,clock_timestamp())
  WHERE id=request AND kind='enrollment' AND protocol_version IS NOT NULL
   AND (revoked_at IS NOT NULL OR expires_at>clock_timestamp()) RETURNING 1)
 SELECT EXISTS(SELECT FROM done)
$$;
REVOKE EXECUTE ON FUNCTION library.request_connection(uuid,bytea,text,text,text,integer,jsonb),library.connection_state(uuid,bytea),
 library.accept_connection(uuid,uuid),library.decline_connection(uuid) FROM PUBLIC;
