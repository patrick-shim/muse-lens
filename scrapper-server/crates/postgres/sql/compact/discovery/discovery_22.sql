UPDATE library.jobs SET last_batch_sequence=$1,reached_end=reached_end OR $2,coverage_incomplete=coverage_incomplete OR $3,browser_updated_at=clock_timestamp()WHERE id=$4
