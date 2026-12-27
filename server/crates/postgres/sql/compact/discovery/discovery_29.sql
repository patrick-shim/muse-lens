UPDATE library.jobs SET discovery_closed=TRUE,browser_updated_at=clock_timestamp()WHERE id=$1
