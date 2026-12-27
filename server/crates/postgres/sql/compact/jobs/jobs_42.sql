UPDATE library.jobs SET state='processing',finished_at=NULL,last_error_type=NULL,last_error_message=NULL WHERE id=$1
