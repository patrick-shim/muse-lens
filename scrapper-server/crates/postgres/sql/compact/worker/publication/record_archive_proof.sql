UPDATE library.processing_tasks AS t SET pending_archive_proof=$1 WHERE (t.id=$2) AND (t.kind='publish')
