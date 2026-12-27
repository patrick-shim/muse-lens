UPDATE library.jobs SET config_revision_id=$1,config_overrides_snapshot='{}'::jsonb WHERE id=$2
