UPDATE library.processing_tasks AS t SET state='error' WHERE (t.publication_id=$1 AND t.asset_id=$2) AND (t.kind='publication')
