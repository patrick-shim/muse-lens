UPDATE library.processing_tasks AS t SET state='abandoned' WHERE t.id=$1 AND t.kind='upload'
