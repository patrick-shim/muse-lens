UPDATE library.clients AS t SET last_seen_at=clock_timestamp() WHERE (t.id=$1) AND (t.kind='worker')
