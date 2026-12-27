SELECT * FROM (SELECT * FROM library.receipts WHERE kind='asset') WHERE upload_id=$1 FOR UPDATE
