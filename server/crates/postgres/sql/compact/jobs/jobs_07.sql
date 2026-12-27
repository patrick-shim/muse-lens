UPDATE library.jobs SET state='cancelled', cancel_requested=TRUE,
                    finished_at=clock_timestamp()
             WHERE id=ANY($1) AND state IN ('queued','paused')
               AND NOT cancel_requested AND finished_at IS NULL
