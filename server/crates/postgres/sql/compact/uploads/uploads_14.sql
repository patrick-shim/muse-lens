SELECT * FROM (SELECT * FROM library.receipts WHERE kind='asset') WHERE upload_id=$1 AND job_id=$2 AND asset_id=$3 AND agent_id=$4 FOR UPDATE
