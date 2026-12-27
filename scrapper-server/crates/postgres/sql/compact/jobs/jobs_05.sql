UPDATE library.jobs SET cancel_requested=TRUE
             WHERE id=$1 AND state IN ('leased','running')
