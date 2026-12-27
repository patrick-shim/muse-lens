UPDATE library.jobs SET browser_sealed_at=clock_timestamp(),browser_updated_at=clock_timestamp()WHERE id=$1
