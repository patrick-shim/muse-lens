UPDATE library.jobs SET current_run_id=$1,browser_updated_at=clock_timestamp() WHERE id=$2 AND current_run_id=$3 AND scan_id=$4 AND browser_sealed_at IS NULL
