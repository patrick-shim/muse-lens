SELECT location_key AS storage_location_key,verification_status='healthy' AS healthy FROM library.storage_roots WHERE enabled ORDER BY location_key FOR SHARE
