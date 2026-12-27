SELECT location_key AS storage_location_key FROM library.storage_roots WHERE enabled AND verification_status='healthy'ORDER BY location_key FOR SHARE
