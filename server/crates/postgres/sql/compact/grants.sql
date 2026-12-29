-- Apply only as schema owner in the reviewed, closed library transaction.
-- No role creation, passwords, ownership transfer or connection grants here.
REVOKE ALL ON SCHEMA library FROM PUBLIC;
REVOKE ALL ON ALL FUNCTIONS IN SCHEMA library FROM PUBLIC;
GRANT USAGE ON SCHEMA library TO muselens_runtime,muselens_backup;
GRANT SELECT ON ALL TABLES IN SCHEMA library TO muselens_runtime,muselens_backup;
GRANT SELECT ON ALL SEQUENCES IN SCHEMA library TO muselens_backup;
GRANT USAGE ON ALL SEQUENCES IN SCHEMA library TO muselens_runtime;
GRANT INSERT,UPDATE ON library.campaigns,library.clients,library.job_posts,
 library.job_runs,library.jobs,library.photo_hashes,library.photo_locations,library.photos,
 library.post_photos,library.posts,library.processing_tasks,library.profiles,
 library.receipts,library.settings TO muselens_runtime;
-- ended_request allows only a connection request that ended.
GRANT DELETE ON library.clients TO muselens_runtime;
GRANT UPDATE ON library.storage_roots TO muselens_runtime;
GRANT INSERT ON library.captions,library.events,library.photo_links TO muselens_runtime;
-- SELECT FOR UPDATE requires one updateable column. protect_events denies all changes.
GRANT UPDATE(id) ON library.events TO muselens_runtime;
GRANT EXECUTE ON FUNCTION library.portable_key(text),library.fact_detail(text,text),
 library.append_fact(text,text,jsonb),library.next_history_id(text),
 library.activate_policy(bigint,text),library.caption_eligible(bigint,uuid),
 library.claim_caption(bigint,uuid,text,text,text),
 library.complete_caption(bigint,uuid,uuid,text),library.save_caption(bigint,bigint,text),
 library.choose_caption(bigint,bigint,bigint),library.regenerate_caption(bigint,text),library.cancel_caption(uuid),
 library.lock_captions(bigint,bigint),library.carry_caption(bigint,bigint),library.link_edited_photo(bigint,bigint),
 library.portable_path(text,text),library.moving_place(text,text,jsonb),
 library.moving_name(text,text,jsonb,text),library.moving_at(text,text,text),library.publication_of(library.events),library.publishing_at(text,text,text),
 library.name_taken(text,text,text,bigint),library.lock_folder(text,text),
 library.request_move(bigint,text,text,text,text,boolean),library.other_copy(bigint),library.claim_move(uuid,integer),
 library.move_step(uuid,bigint,text,integer),library.close_move(uuid,bigint,text,text,text),
 library.record_paths(bigint[],text[],text[],boolean[],text),
 library.request_connection(uuid,bytea,text,text,text,integer,jsonb),library.connection_state(uuid,bytea),
 library.accept_connection(uuid,uuid),library.decline_connection(uuid) TO muselens_runtime;
