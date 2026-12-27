SELECT bootstrap_status FROM (SELECT p.*,p.id AS profile_id FROM library.profiles p WHERE sync_created_at IS NOT NULL) profile_sync_state WHERE profile_id=$1
