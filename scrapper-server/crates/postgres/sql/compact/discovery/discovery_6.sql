SELECT * FROM (SELECT j.*,j.id AS job_id,j.current_run_id AS run_id FROM library.jobs j WHERE j.current_run_id IS NOT NULL) browser_ingest_sessions WHERE job_id=$1 FOR UPDATE
