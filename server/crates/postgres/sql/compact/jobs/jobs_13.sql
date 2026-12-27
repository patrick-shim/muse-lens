SELECT EXISTS(SELECT 1 FROM library.job_posts WHERE job_id=$1 AND job_state='acquisition_skipped')
