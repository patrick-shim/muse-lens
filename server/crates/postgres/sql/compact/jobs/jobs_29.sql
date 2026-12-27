SELECT EXISTS(SELECT 1 FROM library.job_posts WHERE job_id=$1 AND post_id=$2 AND job_state<>'history_terminal')
