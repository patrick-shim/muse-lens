DO $$
BEGIN
 IF current_database()<>'scrapper_u10_review' OR current_setting('listen_addresses')<>'' THEN
   RAISE EXCEPTION 'Disconnected review fixture only';
 END IF;
END $$;
CREATE ROLE instagram_runtime LOGIN;
CREATE ROLE instagram_backup LOGIN;
REVOKE CREATE,TEMP ON DATABASE scrapper_u10_review FROM PUBLIC;
