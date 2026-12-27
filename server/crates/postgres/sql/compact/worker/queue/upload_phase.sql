UPDATE library.processing_tasks AS t SET state=$1 WHERE (t.id=$2) AND (t.kind='upload')
