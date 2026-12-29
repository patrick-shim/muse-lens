-- The rules of the eighteen tables, one after another, as the restricted runtime role.
SET search_path=pg_catalog,library;
SET ROLE muselens_runtime;

-- Places and removed photos.
DO $$
DECLARE a bigint:=checks.photo(); one bigint; two bigint; t timestamptz;
BEGIN
 one:=checks.place(a,'사진','a.jpg'); two:=checks.place(a,'more','a.jpg');
 UPDATE photo_locations SET state='missing' WHERE id=one;
 PERFORM checks.ok((SELECT removed_at IS NULL FROM photos WHERE id=a),'another place is left');
 UPDATE photo_locations SET absent_at=clock_timestamp() WHERE id=two;
 PERFORM checks.ok((SELECT present AND NOT removed FROM photo_presence WHERE file_id=a),'one absence ends nothing');
 PERFORM checks.ok(name_taken('nas','more','A.JPG',NULL) AND NOT name_taken('nas','more','A.JPG',two) AND NOT name_taken('nas','사진','a.jpg',NULL),'and keeps the name');
 UPDATE photo_locations SET state='missing',absent_at=NULL WHERE id=two;
 SELECT removed_at INTO t FROM photos WHERE id=a;
 PERFORM checks.ok(t IS NOT NULL AND (SELECT removed FROM photo_presence WHERE file_id=a),'confirmed is removed');
 UPDATE photo_locations SET state='deleted',deleted_at='x' WHERE id=one;
 PERFORM checks.ok((SELECT removed_at=t FROM photos WHERE id=a),'the time of the removal stays');
 PERFORM checks.place(a,'사진','back.jpg');
 PERFORM checks.ok((SELECT removed_at IS NULL FROM photos WHERE id=a),'a return ends the removal');
 PERFORM checks.ok(checks.refused(format('UPDATE library.photo_locations SET file_id=%s WHERE id=%s',checks.photo(),one),'23514'),'a place keeps its photo');
END $$;

-- Links.
DO $$
DECLARE a bigint:=checks.photo('collected'); b bigint; c bigint; earlier bigint; place bigint;
BEGIN
 place:=checks.place(a,'links','a.jpg'); PERFORM checks.post(a,place);
 SELECT id INTO earlier FROM photos WHERE added_via='owner' AND id<a ORDER BY id LIMIT 1;
 PERFORM checks.ok(NOT link_edited_photo(earlier,a),'a photo that was there before is no edit');
 b:=checks.photo();
 PERFORM checks.ok(link_edited_photo(b,a),'an edit is linked');
 PERFORM checks.ok((SELECT (x.added_at,x.added_via)=(y.added_at,'collected') FROM photos x,photos y WHERE x.id=b AND y.id=a),'an edit keeps the place in the order');
 PERFORM checks.ok(NOT link_edited_photo(b,a),'only one original');
 PERFORM checks.ok(checks.refused(format('INSERT INTO library.photo_links(file_id,related_file_id,reason) VALUES(%s,%s,''edited'')',a,b),'23514'),'no circle');
 c:=checks.photo('collected');
 PERFORM checks.ok(NOT link_edited_photo(c,a),'a collected photo is no edit');
 -- While the edit is not there either, the photo is on the list of removed ones.
 UPDATE photo_locations SET state='missing' WHERE id=place;
 PERFORM checks.ok((SELECT removed AND shown_file_id IS NULL FROM photo_presence WHERE file_id=a),'on the list');
 PERFORM checks.place(b,'links','b.jpg');
 PERFORM checks.ok((SELECT NOT removed AND shown_file_id=b FROM photo_presence WHERE file_id=a),'the edit is shown');
 PERFORM checks.ok(checks.refused(format('INSERT INTO library.photo_links(file_id,related_file_id,reason) VALUES(%s,%s,''not_duplicate'')',a,c),'23514'),'one order for a pair');
 PERFORM checks.ok(checks.refused('DELETE FROM library.photo_links','42501') AND checks.refused('UPDATE library.photo_links SET created_at=now()','42501'),'links stay');
END $$;

-- Captions. save: the owner, offered: what a computer sends.
DO $$
DECLARE mac uuid:='00000000-0000-0000-0000-000000000001'; a bigint:=checks.photo(); b bigint; ticket uuid; job uuid; first bigint; human bigint; model bigint; later bigint;
BEGIN
 PERFORM checks.place(a,'captions','a.jpg');
 ticket:=claim_caption(a,mac,'ollama','m','r');
 PERFORM checks.ok(ticket IS NOT NULL AND claim_caption(a,mac,'ollama','m','r') IS NULL,'one job for a photo');
 human:=save_caption(a,NULL,'내 설명');
 model:=complete_caption(a,mac,ticket,'model text');
 PERFORM checks.ok(model IS NOT NULL AND (SELECT current_caption_id FROM photos WHERE id=a)=human,'the model never replaces the owner');
 PERFORM checks.ok(complete_caption(a,mac,ticket,'model text')=model AND complete_caption(a,mac,ticket,'other') IS NULL,'a repeated answer');
 PERFORM checks.ok(save_caption(a,NULL,'old window') IS NULL AND save_caption(a,model,'old window') IS NULL,'an old window is refused');
 PERFORM checks.ok(NOT caption_eligible(a,mac),'nothing more to do');
 -- Regenerate over a caption of the owner only offers.
 job:=regenerate_caption(a,'owner');
 PERFORM checks.ok(job=regenerate_caption(a,'owner'),'one request');
 ticket:=claim_caption(a,mac,'ollama','m','r'); model:=complete_caption(a,mac,ticket,'second');
 PERFORM checks.ok(model IS NOT NULL AND (SELECT current_caption_id FROM photos WHERE id=a)=human,'offered beside the owner');
 PERFORM checks.ok(choose_caption(a,human,model)=model AND choose_caption(a,human,human) IS NULL,'the owner takes it');
 -- Over a model caption it replaces, unless the owner was faster.
 job:=regenerate_caption(a,'owner'); ticket:=claim_caption(a,mac,'ollama','m','r'); later:=complete_caption(a,mac,ticket,'third');
 PERFORM checks.ok((SELECT current_caption_id FROM photos WHERE id=a)=later,'regenerated');
 job:=regenerate_caption(a,'owner'); ticket:=claim_caption(a,mac,'ollama','m','r'); human:=save_caption(a,later,'again mine');
 PERFORM complete_caption(a,mac,ticket,'fourth');
 PERFORM checks.ok((SELECT current_caption_id FROM photos WHERE id=a)=human,'the owner was faster');
 PERFORM checks.ok(cancel_caption(regenerate_caption(a,'owner')),'a waiting request can be cancelled');
 job:=regenerate_caption(a,'owner'); ticket:=claim_caption(a,mac,'ollama','m','r');
 PERFORM checks.ok(NOT cancel_caption(job),'a running one cannot');
 -- The photo goes while the model works.
 UPDATE photo_locations SET state='missing' WHERE file_id=a;
 PERFORM checks.ok(complete_caption(a,mac,ticket,'late') IS NULL AND regenerate_caption(a,'owner') IS NULL,'no caption for a photo that is gone');
 PERFORM checks.ok((SELECT (state,error_type)=('cancelled','photo_removed') FROM processing_tasks WHERE id=job),'its job ends');
 -- An edit of the picture gets the owner's text offered, one of the file information gets it.
 b:=checks.photo(); PERFORM checks.place(b,'captions','a.jpg'); PERFORM link_edited_photo(b,a);
 PERFORM checks.ok((SELECT current_caption_id IS NULL FROM photos WHERE id=b),'another picture has no caption');
 PERFORM checks.ok((SELECT caption_id=human FROM offered_captions WHERE file_id=b),'the owner text is offered');
 later:=choose_caption(b,NULL,human);
 PERFORM checks.ok(later IS NOT NULL AND NOT EXISTS(SELECT FROM offered_captions WHERE file_id=b) AND (SELECT caption='again mine' AND origin='human' FROM captions WHERE id=later),'taken once');
 PERFORM checks.ok(choose_caption(a,human,later) IS NULL,'not from the newer to the older');
 UPDATE photos SET pixel_width=1,pixel_height=1 WHERE id=b;
 INSERT INTO photo_hashes(file_id,phash,dhash,ahash,hash_profile) VALUES(b,b'0'::bit(64),b'0'::bit(64),b'0'::bit(64),'v');
 a:=checks.photo(); UPDATE photos SET pixel_width=1,pixel_height=1 WHERE id=a;
 INSERT INTO photo_hashes(file_id,phash,dhash,ahash,hash_profile) VALUES(a,b'0'::bit(64),b'0'::bit(64),b'0'::bit(64),'v');
 PERFORM link_edited_photo(a,b);
 PERFORM checks.ok((SELECT c.caption='again mine' AND c.origin='human' FROM photos p JOIN captions c ON c.id=p.current_caption_id WHERE p.id=a),'the same picture keeps the text');
 PERFORM checks.ok(checks.refused('UPDATE library.captions SET caption=''x''','42501') AND checks.refused('DELETE FROM library.captions','42501'),'captions stay');
END $$;

-- Moves, the trash and names.
DO $$
DECLARE w uuid; a bigint:=checks.photo(); b bigint:=checks.photo(); one bigint; two bigint; three bigint; job uuid; t processing_tasks; d jsonb;
BEGIN
 INSERT INTO clients(kind,name,created_at) VALUES('worker','w',now()) RETURNING id INTO w;
 one:=checks.place(a,'moves','A.jpg'); two:=checks.place(a,'moves','b.jpg'); three:=checks.place(b,'moves','c.jpg');
 PERFORM checks.ok(request_move(three,'trash',NULL,NULL,'owner',false) IS NULL,'the last copy needs a second word');
 PERFORM checks.ok(checks.refused(format('SELECT library.request_move(%s,''standard_name'',''moves'',''B.JPG'',''x'',false)',one),'23505'),'a taken name');
 PERFORM checks.ok(checks.refused(format('SELECT library.request_move(%s,''standard_name'',''Moves'',''z.jpg'',''x'',false)',one),'23505'),'a folder in another spelling');
 job:=request_move(one,'standard_name','moves','new.jpg','worker',false);
 PERFORM checks.ok(job=request_move(one,'standard_name','moves','new.jpg','worker',false),'one intent');
 PERFORM checks.ok(checks.refused(format('SELECT library.request_move(%s,''trash'',NULL,NULL,''x'',false)',one),'23505'),'no second kind of move');
 PERFORM checks.ok(checks.refused(format('SELECT library.request_move(%s,''standard_name'',''moves'',''NEW.jpg'',''x'',false)',three),'23505'),'the target is taken');
 PERFORM checks.ok(checks.refused(format('SELECT library.record_paths(ARRAY[%s],ARRAY[''moves''],ARRAY[''y.jpg''],ARRAY[false],''x'')',one),'55000'),'an open intent keeps the path');
 -- A publication cannot take either end of it.
 d:=jsonb_build_object('id','x','upload_id','x','storage_location_key','nas','relative_directory','moves','filename','NEW.JPG','state','publishing','byte_size',1,
  'sha256',repeat('a',64),'sha512',repeat('b',128),'blake3',repeat('c',64));
 PERFORM checks.ok(checks.refused(format('INSERT INTO library.events(event_type,source_key,detail) VALUES(''archive_publication'',''["x"]'',%L)',d),'23505'),'reserved for the move');
 SELECT * INTO t FROM claim_move(w,60);
 PERFORM checks.ok(t.id=job AND t.fence_generation=1 AND NOT EXISTS(SELECT FROM claim_move(w,60)),'one writer');
 PERFORM checks.ok(checks.refused(format('INSERT INTO library.processing_tasks(kind,state,upload_id) VALUES(''publish'',''leased'',gen_random_uuid())'),'23505'),'no publication meanwhile');
 PERFORM checks.ok(move_step(job,1,'moved',60) AND NOT move_step(job,2,'moved',60),'only the claim');
 UPDATE processing_tasks SET lease_expires_at=now()-interval '1 second' WHERE id=job;
 SELECT * INTO t FROM claim_move(w,60);
 PERFORM checks.ok(t.id=job AND t.fence_generation=2 AND t.details->>'step'='moved','continued');
 PERFORM checks.ok(NOT close_move(job,1,NULL,'moves','new.jpg') AND close_move(job,2,NULL,'moves','new.jpg') AND NOT close_move(job,2,NULL,'moves','new.jpg'),'closed once');
 PERFORM checks.ok((SELECT (relative_path,state)=('moves/new.jpg','retained') FROM photo_locations WHERE id=one),'renamed');
 -- The old name is free, for a publication too.
 INSERT INTO events(event_type,source_key,detail) VALUES('archive_publication','["free"]',d||'{"filename":"a.JPG"}');
 PERFORM checks.ok(name_taken('nas','moves','A.jpg',NULL),'and then taken by it');
 PERFORM append_fact('archive_publication','["free"]','{"state":"committed"}');
 PERFORM checks.ok(NOT name_taken('nas','moves','A.jpg',NULL),'a finished publication holds nothing');
 -- Trash and back.
 job:=request_move(one,'trash',NULL,NULL,'owner',false);
 PERFORM checks.ok(job IS NOT NULL AND request_move(two,'trash',NULL,NULL,'owner',false) IS NULL,'one copy stays');
 SELECT * INTO t FROM claim_move(w,60);
 PERFORM checks.ok(close_move(job,1,NULL,'.muselens-trash',one::text),'trashed');
 PERFORM checks.ok((SELECT l.state='trashed' AND p.removed_at IS NULL FROM photo_locations l JOIN photos p ON p.id=l.file_id WHERE l.id=one),'the other copy is there');
 job:=request_move(two,'trash',NULL,NULL,'owner',true); PERFORM claim_move(w,60); PERFORM close_move(job,1,NULL,'.muselens-trash',two::text);
 PERFORM checks.ok((SELECT removed FROM photo_presence WHERE file_id=a),'both in the trash');
 job:=request_move(two,'restore','moves','b.jpg','owner',false); PERFORM claim_move(w,60); PERFORM close_move(job,1,NULL,'moves','b.jpg');
 PERFORM checks.ok((SELECT present AND NOT removed FROM photo_presence WHERE file_id=a),'restored');
 -- For good, and only out of the trash.
 PERFORM checks.ok(checks.refused(format('SELECT library.request_move(%s,''delete'',NULL,NULL,''x'',true)',two),'55000'),'a file outside the trash stays');
 job:=request_move(one,'delete',NULL,NULL,'owner',false);
 PERFORM checks.ok(job=request_move(one,'delete',NULL,NULL,'owner',false),'one intent to delete');
 PERFORM checks.ok(checks.refused(format('SELECT library.request_move(%s,''restore'',''moves'',''back.jpg'',''x'',false)',one),'23505'),'not back meanwhile');
 PERFORM claim_move(w,60); PERFORM close_move(job,1,'changed',NULL,NULL);
 PERFORM checks.ok((SELECT state='trashed' AND deleted_at IS NULL FROM photo_locations WHERE id=one),'not deleted, so still in the trash');
 job:=request_move(one,'delete',NULL,NULL,'owner',false); PERFORM claim_move(w,60);
 PERFORM checks.ok(close_move(job,1,NULL,'.muselens-trash',one::text),'deleted');
 PERFORM checks.ok((SELECT l.state='deleted' AND l.deleted_at IS NOT NULL AND p.removed_at IS NULL FROM photo_locations l JOIN photos p ON p.id=l.file_id WHERE l.id=one),'gone, and the other copy is there');
 PERFORM checks.ok(checks.refused(format('SELECT library.request_move(%s,''restore'',''moves'',''back.jpg'',''x'',false)',one),'55000'),'nothing comes back');
 PERFORM checks.ok(checks.refused(format('INSERT INTO library.processing_tasks(kind,state,file_id,requested_by,details) SELECT kind,''waiting'',file_id,requested_by,details FROM library.processing_tasks WHERE id=%L OR id=%L',request_move(two,'standard_name','moves','twice.jpg','x',false),NULL),'23505'),'a second intent for one file');
 UPDATE processing_tasks SET state='stopped',finished_at=now() WHERE kind='move' AND state='waiting';
 -- The other copy went between the request and the move.
 one:=checks.place(a,'moves','last.jpg'); job:=request_move(one,'trash',NULL,NULL,'owner',false);
 UPDATE photo_locations SET state='missing' WHERE id=two;
 PERFORM checks.ok(NOT EXISTS(SELECT FROM claim_move(w,60)),'not started');
 PERFORM checks.ok((SELECT (state,error_type)=('stopped','last_copy') FROM processing_tasks WHERE id=job),'stopped before the file');
 -- A failed move leaves the state and records where the file is.
 job:=request_move(one,'trash',NULL,NULL,'owner',true); PERFORM claim_move(w,60);
 PERFORM checks.ok(close_move(job,1,'changed','moves','last (1).jpg'),'stopped');
 PERFORM checks.ok((SELECT (state,relative_path)=('retained','moves/last (1).jpg') FROM photo_locations WHERE id=one),'still there');
 -- Two files exchange their names, and a circle of three.
 two:=checks.place(checks.photo(),'moves','two.jpg');
 PERFORM record_paths(ARRAY[one,three],ARRAY['moves','moves'],ARRAY['c.jpg','last (1).jpg'],ARRAY[false,false],'scanner');
 PERFORM record_paths(ARRAY[one,two,three],ARRAY['moves','moves','other'],ARRAY['two.jpg','last (1).jpg','c.jpg'],ARRAY[false,false,false],'scanner');
 PERFORM checks.ok((SELECT array_agg(relative_path ORDER BY id)=ARRAY['other/c.jpg','moves/two.jpg','moves/last (1).jpg'] FROM photo_locations WHERE id IN (one,two,three)),'exchanged');
 PERFORM checks.ok(checks.refused(format('SELECT library.record_paths(ARRAY[%s],ARRAY[''moves''],ARRAY[''TWO.jpg''],ARRAY[false],''x'')',three),'23505'),'not onto another file');
END $$;

-- What another review broke on purpose without any check above noticing.
DO $$
DECLARE mac uuid:='00000000-0000-0000-0000-000000000001'; w uuid; a bigint; b bigint; c bigint; one bigint; two bigint; job uuid; ticket uuid; later bigint; t processing_tasks;
BEGIN
 SELECT id INTO w FROM clients WHERE kind='worker';
 -- A root that is off and a second record of one path are no other copy.
 a:=checks.photo(); one:=checks.place(a,'c','X.jpg');
 INSERT INTO photo_locations(file_id,storage_location_key,relative_directory,filename,state,created_at,verified_at,last_seen_at) VALUES(a,'off','c','y.jpg','retained','x','x','x'),(a,'early','c','y.jpg','retained','x','x','x');
 PERFORM checks.ok(request_move(one,'trash',NULL,NULL,'owner',false) IS NULL,'a root that is off');
 INSERT INTO photo_locations(file_id,storage_location_key,relative_directory,filename,state,created_at,verified_at,last_seen_at) VALUES(a,'nas','c','x.jpg','conflicting','x','x','x') RETURNING id INTO two;
 PERFORM checks.ok(request_move(one,'trash',NULL,NULL,'owner',false) IS NULL,'the same path twice');
 UPDATE photo_locations SET state='missing' WHERE id=two;
 two:=checks.place(a,'c','z.jpg'); UPDATE photo_locations SET absent_at=clock_timestamp() WHERE id=two;
 PERFORM checks.ok(request_move(one,'trash',NULL,NULL,'owner',false) IS NULL,'an absent copy');
 UPDATE photo_locations SET absent_at=NULL,verified_at=NULL WHERE id=two;
 PERFORM checks.ok(request_move(one,'trash',NULL,NULL,'owner',false) IS NULL,'a copy that failed a check');
 UPDATE photo_locations SET verified_at='x' WHERE id=two;
 -- The second word of the owner reaches an intent that waits.
 job:=request_move(one,'trash',NULL,NULL,'owner',false);
 PERFORM checks.ok(job=request_move(one,'trash',NULL,NULL,'owner',true),'the same intent');
 PERFORM checks.ok((SELECT (details->>'last')::boolean FROM processing_tasks WHERE id=job),'the confirmation counts');
 UPDATE photo_locations SET absent_at=clock_timestamp() WHERE id=one;
 PERFORM claim_move(w,60); PERFORM close_move(job,1,NULL,'.muselens-trash',one::text);
 PERFORM checks.ok((SELECT absent_at IS NULL AND state='trashed' FROM photo_locations WHERE id=one),'a moved file is not absent');
 job:=request_move(two,'standard_name','c','new.jpg','worker',false);
 PERFORM checks.ok(checks.refused(format('SELECT library.request_move(%s,''standard_name'',''c'',''other.jpg'',''x'',false)',two),'23505'),'no other target');
 UPDATE processing_tasks SET state='stopped',finished_at=now() WHERE id=job;
 -- Only the early record is left: neither here nor in the trash of the owner.
 UPDATE photo_locations SET state='missing' WHERE id=two; UPDATE photo_locations SET state='missing' WHERE file_id=a AND storage_location_key='off';
 PERFORM checks.ok((SELECT removed AND NOT present FROM photo_presence WHERE file_id=a),'an early record holds no file');
 -- The file of the early record was found.
 UPDATE photo_locations SET storage_location_key='nas',filename='found.jpg' WHERE file_id=a AND storage_location_key='early';
 PERFORM checks.ok((SELECT present AND NOT removed AND removed_at IS NULL FROM photo_presence WHERE file_id=a),'found again');
 -- A name collision.
 b:=checks.photo(); two:=checks.place(b,'d','k.jpg'); one:=checks.place(checks.photo(),'d','l.jpg');
 PERFORM record_paths(ARRAY[one],ARRAY['d'],ARRAY['K.jpg'],ARRAY[true],'scanner');
 PERFORM checks.ok((SELECT (state,relative_path)=('conflicting','d/K.jpg') FROM photo_locations WHERE id=one),'recorded as conflicting');
 -- The worker found the first file itself with the right bytes.
 INSERT INTO events(event_type,source_key,detail) SELECT 'archive_publication','["own"]',jsonb_build_object('id','o','upload_id','o','storage_location_key','nas',
  'relative_directory','d','filename','k.jpg','state','publishing','byte_size',byte_size,'sha256',sha256,'sha512',sha512,'blake3',blake3) FROM photos WHERE id=b;
 PERFORM append_fact('archive_publication','["own"]','{"state":"committed"}');
 UPDATE photo_locations SET state='missing',absent_at=NULL WHERE id=two;
 PERFORM checks.ok(name_taken('nas','d','k.JPG',NULL),'a conflicting file holds its name');
 PERFORM checks.ok(checks.refused(format('INSERT INTO library.events(event_type,source_key,detail) VALUES(''archive_publication'',''["k"]'',%L)',
  jsonb_build_object('id','k','upload_id','k','storage_location_key','nas','relative_directory','d','filename','k.jpg','state','publishing','byte_size',1,
  'sha256',repeat('a',64),'sha512',repeat('b',128),'blake3',repeat('c',64))),'23505'),'for a publication too');
 UPDATE photo_locations SET absent_at=clock_timestamp(),asked_at=clock_timestamp() WHERE id=one;
 PERFORM record_paths(ARRAY[one],ARRAY['d'],ARRAY['K.jpg'],ARRAY[false],'scanner');
 PERFORM checks.ok((SELECT state='retained' AND absent_at IS NULL AND asked_at IS NULL FROM photo_locations WHERE id=one),'the collision ended');
 PERFORM checks.ok((SELECT count(*)=1 FROM events WHERE event_type='place_moved' AND location_id=one),'one move in the history');
 -- Who gets a caption without being asked.
 a:=checks.photo(); one:=checks.place(a,'e','a.jpg');
 PERFORM checks.ok(caption_eligible(a,mac),'a photo without a caption');
 UPDATE photos SET person_result='uncertain' WHERE id=a; PERFORM checks.ok(caption_eligible(a,mac),'uncertain');
 UPDATE photos SET person_result='no_human' WHERE id=a; PERFORM checks.ok(NOT caption_eligible(a,mac),'known to be without a person');
 UPDATE photos SET person_result=NULL WHERE id=a; UPDATE photo_locations SET absent_at=clock_timestamp() WHERE id=one;
 PERFORM checks.ok(NOT caption_eligible(a,mac),'a file that was missed');
 UPDATE photo_locations SET absent_at=NULL,state='conflicting' WHERE id=one; PERFORM checks.ok(caption_eligible(a,mac),'a file with a name collision');
 ticket:=claim_caption(a,mac,'ollama','m','r'); UPDATE processing_tasks SET lease_expires_at=now()-interval '1 second' WHERE attempt=ticket;
 PERFORM checks.ok(complete_caption(a,mac,ticket,'too late') IS NULL,'the lease ended');
 -- Edits: not with a post of its own, and not when both arrived together.
 a:=checks.photo(); b:=checks.photo(); PERFORM checks.post(b,checks.place(b,'e','b.jpg'));
 PERFORM checks.ok(NOT link_edited_photo(b,a),'it has a post');
 b:=checks.photo(); UPDATE photos SET added_at=(SELECT added_at FROM photos WHERE id=a) WHERE id=b;
 PERFORM checks.ok(NOT link_edited_photo(b,a),'at the same time');
 -- The same picture: text that the owner wrote for the copy stays.
 b:=checks.photo(); UPDATE photos SET pixel_width=1,pixel_height=1 WHERE id IN (a,b);
 INSERT INTO photo_hashes(file_id,phash,dhash,ahash,hash_profile) SELECT id,b'0'::bit(64),b'0'::bit(64),b'0'::bit(64),'v' FROM photos WHERE id IN (a,b);
 PERFORM save_caption(a,NULL,'old text'); later:=save_caption(b,NULL,'its own text');
 PERFORM link_edited_photo(b,a);
 PERFORM checks.ok((SELECT current_caption_id=later FROM photos WHERE id=b),'its own text stays');
 -- An imported caption of the same picture is carried over as well.
 a:=checks.photo('collected'); b:=checks.photo(); UPDATE photos SET pixel_width=1,pixel_height=1 WHERE id IN (a,b);
 INSERT INTO photo_hashes(file_id,phash,dhash,ahash,hash_profile) SELECT id,b'0'::bit(64),b'0'::bit(64),b'0'::bit(64),'v' FROM photos WHERE id IN (a,b);
 INSERT INTO captions(file_id,origin,caption,details,snapshot_sha256,source_path) VALUES(a,'import','imported','{}',repeat('a',64),'e/old.jpg');
 PERFORM link_edited_photo(b,a);
 PERFORM checks.ok((SELECT o.caption='imported' FROM photos p JOIN captions o ON o.id=p.current_caption_id WHERE p.id=b),'an imported text is carried over');
END $$;

-- Connection requests.
DO $$
DECLARE r uuid[]; k bytea:=sha256('key'); c uuid; again uuid; i integer;
BEGIN
 FOR i IN 1..6 LOOP r:=r||gen_random_uuid(); END LOOP;
 PERFORM checks.ok(request_connection(r[1],k,'mac','macos','1',2,'{}')='waiting' AND request_connection(r[1],k,'mac','macos','1',2,'{}')='waiting','repeated request');
 PERFORM checks.ok(request_connection(r[1],sha256('z'),'mac','macos','1',2,'{}')='refused' AND request_connection(r[2],k,'mac','macos','1',2,'{}')='refused','the key belongs to the request');
 FOR i IN 2..5 LOOP PERFORM checks.ok(request_connection(r[i],sha256(i::text::bytea),'pc','windows','1',2,'{}')='waiting','five wait'); END LOOP;
 PERFORM checks.ok(request_connection(r[6],sha256('6'),'pc','windows','1',2,'{}')='full','not six');
 PERFORM checks.ok(decline_connection(r[2]) AND decline_connection(r[2]),'declined twice');
 r:=r||gen_random_uuid();
 PERFORM checks.ok(request_connection(r[7],sha256('7'),'pc','windows','1',2,'{}')='waiting' AND decline_connection(r[7]),'a declined one does not count');
 PERFORM checks.ok(connection_state(r[2],sha256('2'))='declined' AND accept_connection(r[2],NULL) IS NULL,'declined');
 UPDATE clients SET expires_at=now()-interval '1 second' WHERE id=r[3];
 PERFORM checks.ok(connection_state(r[3],sha256('3'))='expired' AND accept_connection(r[3],NULL) IS NULL AND NOT decline_connection(r[3]),'expired');
 PERFORM checks.ok(request_connection(r[6],sha256('6'),'pc','windows','1',2,'{}')='waiting','room again');
 PERFORM checks.ok(NOT EXISTS(SELECT FROM clients WHERE id=r[3]),'expired ones go');
 PERFORM checks.ok(connection_state(r[3],sha256('3'))='expired','without a row too');
 c:=accept_connection(r[1],NULL);
 PERFORM checks.ok(c=accept_connection(r[1],NULL) AND connection_state(r[1],k)='accepted' AND (SELECT name='mac 2' AND enabled FROM clients WHERE id=c),'accepted, with a free name');
 again:=accept_connection(r[4],c);
 PERFORM checks.ok(again=c AND connection_state(r[1],k)='refused' AND connection_state(r[4],sha256('4'))='accepted','the same computer gets a new key');
 PERFORM checks.ok(checks.refused(format('DELETE FROM library.clients WHERE id=%L',c),'55000') AND checks.refused(format('DELETE FROM library.clients WHERE id=%L',r[5]),'55000'),'nothing else can be deleted');
END $$;
RESET ROLE;
DO $$
DECLARE a bigint:=checks.photo('collected'); n bigint;
BEGIN
 PERFORM checks.post(a,checks.place(a,'walk','copy1.jpg')); PERFORM checks.place(a,'walk','copy2.jpg');
 n:=checks.walk(a,ARRAY[a,a],ARRAY[a,a],'{}',6);
 RAISE NOTICE '% states of two copies',n;
END $$;
