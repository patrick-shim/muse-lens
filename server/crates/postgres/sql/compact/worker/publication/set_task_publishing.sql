UPDATE library.processing_tasks AS t SET state='publishing' WHERE (t.id=$1) AND (t.kind='publish')
