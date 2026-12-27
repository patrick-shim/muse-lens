SELECT bootstrap_status,committed_scan_id,anchor_generation::bigint AS anchor_generation FROM library.profiles WHERE id=$1 AND sync_created_at IS NOT NULL
