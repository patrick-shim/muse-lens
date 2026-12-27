UPDATE library.processing_tasks AS t SET state=CASE WHEN $1='failed' THEN 'error' ELSE 'staged' END,
    error_type=$2,
    error_message=$3 WHERE (t.id=$4) AND (t.kind='upload')
