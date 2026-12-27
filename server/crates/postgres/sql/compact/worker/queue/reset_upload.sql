UPDATE library.processing_tasks AS t SET state=CASE WHEN t.state IN ('processing','publishing')
                                         THEN 'staged' ELSE t.state END WHERE (t.id=$1 AND t.state NOT IN ('retained','filtered','quarantined')) AND (t.kind='upload')
