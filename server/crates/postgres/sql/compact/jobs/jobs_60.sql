SELECT profile_id::bigint FROM library.jobs
         WHERE profile_id=ANY($1) AND state IN ('queued','leased','running','processing','paused')
