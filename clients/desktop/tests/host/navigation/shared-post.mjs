// A post of several authors: whose it is, with which photo and which video.
import assert from 'node:assert/strict';

export async function sharedPost(world, shared) {
  const { result, invoke } = world;
  const {
    reloadShared, mediaFacts, readPublication, advanceShared, manualFacts, whose, shortcode,
  } = shared;
  result.stage = 'shared-canonical-positive';
  await reloadShared('twoAuthors:canonical');
  result.sharedCanonical = await mediaFacts();
  assert.equal(result.sharedCanonical.articles, 0);
  assert.equal(result.sharedCanonical.names, 2);
  assert.equal(result.sharedCanonical.avatars, 2);
  assert.equal(result.sharedCanonical.countActions, 0);
  assert.equal(result.sharedCanonical.viewport, 354);
  assert.equal(result.sharedCanonical.y, 0);
  assert.equal(result.sharedCanonical.kind, 'photo');
  assert.equal(result.sharedCanonical.selectedOwnerOnly, true);
  assert.equal(result.sharedCanonical.fixtureSource, true);
  assert.equal(result.sharedCanonical.signaturePresent, true);
  assert.equal(result.sharedCanonical.next, true);
  const canonical = await readPublication('fixture_original');
  assert.equal(canonical.kind, 'publication');
  assert.deepEqual(canonical.owners, ['fixture_original']);
  // The post is the first author's alone. To the second one, and to anybody else, it is not their own.
  assert.equal((await readPublication('loading_fixture')).kind, 'loading');
  assert.equal(await whose('fixture_original'), 'owned');
  assert.equal(await whose('loading_fixture'), 'co_author');
  assert.equal(await whose('other_selected'), 'other_author');
  assert.equal(await whose('loading_fixture', { signedIn: false }), 'unavailable');
  // What the page says only once is not enough: it may still be filling.
  assert.equal(await whose('loading_fixture', {
    meanwhile: "document.querySelector('.permalink time').removeAttribute('datetime')",
  }), 'unavailable');
  await reloadShared('twoAuthors:canonical');
  const sharedAdvance = await advanceShared();
  result.sharedNext = sharedAdvance.next;
  result.sharedFinal = sharedAdvance.final;
  result.sharedRefusals = [];
  for (const [name, variant, secondAuthor = 'unavailable', kind = 'loading'] of [
    ['third_author', 'twoAuthors:thirdAuthor'],
    ['profile_not_named', 'twoAuthors:foreignSelected', 'other_author', 'photo'],
    ['wrong_original', 'twoAuthors:wrongOriginal'],
    ['swapped_authors', 'twoAuthors:swappedAuthors'],
    ['covered_names', 'twoAuthors:coveredNames'],
    ['hidden_selected', 'twoAuthors:hiddenSelected'],
    ['ambiguous_cards', 'twoAuthors:competingCards'],
  ]) {
    result.stage = `shared-refusal-${name}`;
    await reloadShared(variant);
    const facts = await mediaFacts();
    result.sharedRefusals.push({
      name,
      refused: facts.kind === kind,
      reason: facts.reason,
      diagnostic: facts.diagnostic,
    });
    assert.equal(facts.kind, kind, name);
    assert.equal((await mediaFacts('loading_fixture')).kind, 'loading', name);
    assert.equal(await whose('loading_fixture'), secondAuthor, name);
  }
  await reloadShared('twoAuthors:canonical');
  for (const [name, selected, code, kind] of [
    ['second_author', 'loading_fixture', shortcode, 'loading'],
    ['somebody_else', 'other_selected', shortcode, 'loading'],
    ['wrong_route', 'fixture_original', 'OtherCode', 'wrong_page'],
  ]) {
    result.stage = `shared-refusal-${name}`;
    const facts = await mediaFacts(selected, code);
    result.sharedRefusals.push({ name, refused: facts.kind === kind, kind: facts.kind });
    assert.equal(facts.kind, kind, name);
  }
  result.sharedManual = await manualFacts();
  assert.deepEqual(result.sharedManual, { blocked: true, count: 0 });
  result.primaryProofs = [];
  for (const [name, variant, selected, links, avatars, rowHeight] of [
    ['primary_pair', 'twoAuthors:canonical', 'fixture_original', 2, 2, 60],
    ['sponsored_primary', 'sponsored:canonical', 'loading_fixture', 3, 1, 111],
  ]) {
    result.stage = `shared-positive-${name}`;
    await reloadShared(variant);
    const facts = await mediaFacts(selected);
    assert.equal(facts.kind, 'photo', JSON.stringify(facts));
    assert.equal(facts.selectedOwnerOnly, true);
    assert.equal(facts.fixtureSource, true);
    assert.equal(facts.signaturePresent, true);
    assert.equal(facts.next, true);
    assert.equal(facts.articles, 0);
    assert.equal(facts.names, links);
    assert.equal(facts.avatars, avatars);
    assert.equal(facts.rowHeight, rowHeight);
    assert.equal(await whose(selected), 'owned', name);
    const publication = await readPublication(selected);
    assert.equal(publication.kind, 'publication');
    assert.deepEqual(publication.owners, [selected]);
    assert.equal(publication.candidates.length, 1);
    assert.deepEqual(await manualFacts(), { blocked: true, count: 0 });
    result.primaryProofs.push({
      name,
      strictPublication: true,
      ...(await advanceShared(selected)),
    });
  }
  // Exercise actual DOM source attributes without starting playback. The
  // browser owns token production; Rust's maintained identity checks own
  // equivalence. No comparator is duplicated in this fixture.
  await reloadShared('twoAuthors:canonical');
  result.videoIdentity = JSON.parse(
    await invoke('evaluate', {
      script: `(()=>{
            const code=${JSON.stringify(shortcode)},owner='fixture_original',frame=document.querySelector('.left .frame');
            const poster=document.querySelector('#desktopPhoto').currentSrc,otherPoster=document.querySelector('.comments img').currentSrc;
            const read=()=>JSON.parse(InstagramProbe.transportMedia(code,owner,true));
            const proof=(postCode=code,expectedOwner=owner)=>JSON.parse(InstagramProbe.transportCarouselProofMedia(postCode,expectedOwner));
            const unmarked=proof();
            frame.setAttribute('role','group');frame.setAttribute('aria-label','Video player');
            const coveredManaged=read(),markup=frame.outerHTML,coveredProof=proof();
            const coverParity=coveredManaged.kind==='photo'&&coveredProof.kind===coveredManaged.kind&&
              coveredProof.signature===coveredManaged.signature&&coveredProof.next===coveredManaged.next&&
              coveredProof.nextCount===coveredManaged.nextCount&&coveredProof.owners[0]===owner&&
              frame.outerHTML===markup&&JSON.stringify(read())===JSON.stringify(coveredManaged)&&
              !Object.hasOwn(coveredManaged,'imageProvenance')&&!Object.hasOwn(coveredProof,'url');
            frame.removeAttribute('role');frame.removeAttribute('aria-label');
            const photo=JSON.parse(read().signature);
            const playback=()=>URL.createObjectURL(new Blob(['opaque playback handle'],{type:'video/mp4'}));
            const setVideo=(source,image)=>{
              const video=document.createElement('video');video.preload='none';video.poster=image;video.src=source;
              video.style.cssText='display:block;width:450px;height:600px';frame.replaceChildren(video);return video;
            };
            const observe=(source,image)=>{setVideo(source,image);const value=read();if(value.kind!=='video')throw new Error('video scope refused');return {value,id:JSON.parse(value.signature)}};
            const common=(a,b)=>a.filter(token=>b.includes(token)).length;
            const a=observe(playback(),poster),b=observe(playback(),poster);
            const httpA=observe('https://www.instagram.com/runtime-media-a.mp4',poster),httpB=observe('https://www.instagram.com/runtime-media-b.mp4',poster);
            const separate=observe(playback(),otherPoster);
            setVideo(playback(),poster);const beforeNext=read(),button=document.createElement('button');
            let clicks=0;button.className='next';button.setAttribute('aria-label','Next');button.textContent='Next';button.addEventListener('click',()=>clicks++);frame.append(button);
            const oldNext=read();frame.querySelector('video').src=playback();const freshNext=read();
            const stale=InstagramProbe.transportNext(code,owner,oldNext.signature),staleClicks=clicks;
            const fresh=InstagramProbe.transportNext(code,owner,freshNext.signature);
            const wrong=JSON.parse(InstagramProbe.transportMedia(code,'loading_fixture',true));
            const manual=InstagramProbe.snapshot();
            return JSON.stringify({primaryVideo:a.value.kind==='video'&&a.value.owners.length===1&&a.value.owners[0]===owner,
              coverParity,coverClassified:coveredProof.imageProvenance==='video_player_cover',
              unmarkedClassified:unmarked.imageProvenance==='unmarked_image',videoProvenanceNull:proof().imageProvenance===null,
              provenanceOwnerRefused:!Object.hasOwn(proof(code,'loading_fixture'),'imageProvenance'),
              provenanceRouteRefused:!Object.hasOwn(proof('WrongFixture'),'imageProvenance'),
              photoBlobStrong:photo.kind==='photo'&&photo.strong.some(token=>token.startsWith('blob:'))&&photo.fallback.length===0,
              videoStrongEmpty:a.id.strong.length===0&&b.id.strong.length===0,
              videoBlobFallback:a.id.fallback.some(token=>token.startsWith('blob:'))&&b.id.fallback.some(token=>token.startsWith('blob:')),
              renewalChanged:a.value.signature!==b.value.signature,posterOverlap:common(a.id.fallback,b.id.fallback)>0,
              httpStrong:httpA.id.strong.length===1&&httpB.id.strong.length===1,httpConflict:common(httpA.id.strong,httpB.id.strong)===0,
              httpPosterOverlap:common(httpA.id.fallback,httpB.id.fallback)>0,missingOverlap:common(b.id.fallback,separate.id.fallback)===0,
              nextChanged:beforeNext.next===false&&oldNext.next===true,staleRefused:stale==='already_changed'&&staleClicks===0,
              freshNext:fresh==='clicked'&&clicks===1,wrongOwnerRefused:wrong.kind==='loading',manualStrict:!!manual.blockReason&&manual.media.length===0});
          })()`,
    }),
  );
  assert(
    Object.values(result.videoIdentity).every((value) => value === true),
    JSON.stringify(result.videoIdentity),
  );
  const videoPublication = await readPublication('fixture_original');
  assert.equal(videoPublication.kind, 'publication');
  assert.deepEqual(videoPublication.owners, ['fixture_original']);
  result.videoIdentity.strictPublication = true;
  result.primaryRefusals = [];
  for (const [name, variant, selected] of [
    ['primary_not_first', 'twoAuthors:swappedAuthors', 'fixture_original'],
    ['sponsor_missing_prefix', 'sponsored:missingPrefix', 'loading_fixture'],
    ['sponsor_wrong_timed_owner', 'sponsored:foreignPermalinkOwner', 'loading_fixture'],
    ['sponsor_fake_disclosure', 'sponsored:fakeDisclosure', 'loading_fixture'],
    ['sponsor_foreign_anchor', 'sponsored:foreignAnchor', 'loading_fixture'],
  ]) {
    result.stage = `shared-refusal-${name}`;
    await reloadShared(variant);
    const facts = await mediaFacts(selected);
    assert.equal(facts.kind, 'loading', `${name}: ${JSON.stringify(facts)}`);
    assert.equal(facts.fixtureSource, false);
    assert.equal(facts.next, false);
    result.primaryRefusals.push({ name, reason: facts.reason, diagnostic: facts.diagnostic });
  }
  result.sharedMetadata = [];
  for (const name of [
    'audio',
    'location',
    'unknown',
    'external',
    'other_origin',
    'foreign_post',
    'extra_profile',
    'disabled',
    'ambiguous',
    'nested_action',
    'embedded_media',
    'outside_row',
    'unproven_pair',
  ]) {
    result.stage = `shared-metadata-${name}`;
    await reloadShared('twoAuthors:canonical');
    await invoke('evaluate', {
      script: `(()=>{
              const name=${JSON.stringify(name)},row=document.querySelector('.authorRow'),names=row.querySelector('.twoAuthorNames');
              const container=document.createElement('div'),link=document.createElement('a');
              container.style.cssText='width:291px;flex:none';
              names.before(container);container.append(names,link);
              link.style.cssText='display:block;position:relative;width:180px;height:18px;line-height:18px;font-size:12px';
              link.textContent='Attribution';
              link.href=name==='location'?'/explore/locations/123456789/fixture-location/':'/reels/audio/123456789/?neutral=1#details';
              if(name==='unknown')link.href='/explore/unknown/123456789/';
              if(name==='external')link.href='https://example.com/reels/audio/123456789/';
              if(name==='other_origin')link.href='https://help.instagram.com/reels/audio/123456789/';
              if(name==='foreign_post')link.href='/p/ForeignTwo/';
              if(name==='extra_profile'){link.href='/extra_author/';link.textContent='extra_author'}
              if(name==='disabled')link.setAttribute('aria-disabled','true');
              if(name==='ambiguous')container.append(link.cloneNode(true));
              if(name==='nested_action'){const button=document.createElement('button');button.textContent='Action';link.append(button)}
              if(name==='embedded_media'){const image=row.querySelector('img').cloneNode();image.style.cssText='width:18px;height:18px';link.append(image)}
              if(name==='outside_row')link.style.left='500px';
              if(name==='unproven_pair')names.querySelectorAll('a')[1].textContent='unproven';
              return true;
            })()`,
    });
    const positive = name === 'audio' || name === 'location';
    const primary = await mediaFacts();
    assert.equal(primary.kind, positive ? 'photo' : 'loading', name);
    assert.equal(primary.fixtureSource, positive, name);
    assert.deepEqual(await manualFacts(), { blocked: true, count: 0 }, name);
    const diagnostic = JSON.parse(
      await invoke('evaluate', {
        script: `(()=>{
                const d=InstagramProbe.snapshot().diagnostics;
                return JSON.stringify({kind:d.scopeSplitMetadataKind,refusal:d.scopeSplitMetadataRefusal,
                  pair:d.scopeSplitMetadataPair,forms:d.scopeSplitRowForms});
              })()`,
      }),
    );
    assert(
      Number.isSafeInteger(diagnostic.kind) && diagnostic.kind >= 0 && diagnostic.kind <= 3,
      name,
    );
    assert(
      Number.isSafeInteger(diagnostic.refusal) &&
        diagnostic.refusal >= 0 &&
        diagnostic.refusal <= 127,
      name,
    );
    assert.equal(diagnostic.pair, positive ? 1 : 0, name);
    if (positive) {
      assert.equal(diagnostic.kind, name === 'audio' ? 1 : 2, name);
      assert.equal(diagnostic.refusal, 0, name);
      assert.equal(diagnostic.forms & 4, 4, name);
      assert.equal((await mediaFacts('loading_fixture')).kind, 'loading', name);
      assert.equal(await whose('fixture_original'), 'owned', name);
      assert.equal(await whose('loading_fixture'), 'co_author', name);
      result.sharedMetadata.push({ name, diagnostic, ...(await advanceShared()) });
    } else {
      if (name === 'unproven_pair') assert.equal(diagnostic.refusal & 64, 64, name);
      assert.equal(await whose('loading_fixture'), 'unavailable', name);
      result.sharedMetadata.push({ name, diagnostic, refused: true });
    }
  }
  result.sharedHiddenLinks = [];
  for (const [name, expectedMask, positive] of [
    ['original_copy', 1, true],
    ['coauthor_copy', 2, true],
    ['attribution_copy', 4, true],
    ['pair_copy', 2, true],
    ['different_attribution', 4, true],
    ['rotation_location_audio', 4, true],
    ['rotation_audio_location', 4, true],
    ['unknown', 32, false],
    ['external', 32, false],
    ['foreign_profile', 16, false],
    ['foreign_post', 8, false],
    ['same_post', 8, false],
    ['embedded_time', 65, false],
    ['embedded_action', 65, false],
    ['avatar_wrapper', 65, false],
    ['disabled', 65, false],
    ['rotation_unknown', 36, false],
    ['rotation_external', 36, false],
    ['rotation_unsafe', 68, false],
    ['visible_copy', 0, false],
    ['rendered_other_avatar', 0, false],
    ['raw_cap', 0, false],
  ]) {
    result.stage = `shared-hidden-${name}`;
    await reloadShared('twoAuthors:canonical');
    await invoke('evaluate', {
      script: `(()=>{
              const name=${JSON.stringify(name)},row=document.querySelector('.authorRow'),names=row.querySelector('.twoAuthorNames');
              const authors=Array.from(names.querySelectorAll('a')),container=document.createElement('div'),attribution=document.createElement('a');
              container.style.cssText='width:291px;flex:none';names.before(container);container.append(names);
              attribution.href='/reels/audio/123456789/?neutral=1#details';attribution.textContent='Attribution';
              if(name.startsWith('rotation_')&&name!=='rotation_audio_location')attribution.href='/explore/locations/123456789/fixture-location/';
              attribution.style.cssText='display:block;width:180px;height:18px;line-height:18px;font-size:12px';
              if(name!=='pair_copy')container.append(attribution);
              if(name==='rendered_other_avatar'){
                const text=document.createElement('span'),link=document.createElement('a'),image=row.querySelectorAll('img')[1];
                text.textContent=authors[1].textContent;authors[1].replaceWith(text);
                link.href=authors[1].href;link.style.cssText='display:block;width:28px;height:28px';
                image.before(link);link.append(image);return true;
              }
              let extra=(name==='coauthor_copy'||name==='pair_copy'?authors[1]:authors[0]).cloneNode(true);
              extra.style.display='none';
              if(name==='attribution_copy'||name==='different_attribution'){
                extra=attribution.cloneNode(true);extra.style.display='none';
                if(name==='different_attribution')extra.href='/reels/audio/987654321/';
              }
              if(name.startsWith('rotation_')){
                extra=attribution.cloneNode(true);extra.style.display='none';
                extra.href=name==='rotation_audio_location'?'/explore/locations/987654321/other-location/':'/reels/audio/987654321/';
                if(name==='rotation_unknown')extra.href='/explore/unknown/123/';
                if(name==='rotation_external')extra.href='https://example.com/reels/audio/987654321/';
                if(name==='rotation_unsafe')extra.append(document.createElement('button'));
                const duplicate=attribution.cloneNode(true);duplicate.style.display='none';container.append(duplicate);
              }
              if(name==='unknown')extra.href='/explore/unknown/123/';
              if(name==='external')extra.href='https://example.com/fixture_original/';
              if(name==='foreign_profile'){extra.href='/foreign_owner/';extra.textContent='foreign_owner'}
              if(name==='foreign_post')extra.href='/p/ForeignTwo/';
              if(name==='same_post')extra.href='/p/${shortcode}/';
              if(name==='embedded_time')extra.append(document.createElement('time'));
              if(name==='embedded_action')extra.append(document.createElement('button'));
              if(name==='disabled')extra.setAttribute('aria-disabled','true');
              if(name==='visible_copy')extra.style.display='inline';
              if(name==='avatar_wrapper'){
                extra.textContent='';extra.style.display='contents';
                const avatar=row.querySelector('img');avatar.before(extra);extra.append(avatar);
              }else if(name==='original_copy'||name==='coauthor_copy'||name==='pair_copy')names.append(extra);
              else container.append(extra);
              if(name==='raw_cap')for(let index=0;index<513;index++)container.append(extra.cloneNode(true));
              return true;
            })()`,
    });
    const primary = await mediaFacts();
    assert.equal(primary.kind, positive ? 'photo' : 'loading', name);
    assert.equal(primary.fixtureSource, positive, name);
    assert.deepEqual(await manualFacts(), { blocked: true, count: 0 }, name);
    const facts = JSON.parse(
      await invoke('evaluate', {
        script: `(()=>{
                const d=InstagramProbe.snapshot().diagnostics;
                return JSON.stringify({raw:d.scopeSplitRawLinks,hidden:d.scopeSplitHiddenLinks,mask:d.scopeSplitHiddenMask,
                  rendered:d.scopeSplitRowLinks,pair:d.scopeSplitRowForms&4,cap:d.scopeFallbackRefusal===2,
                  otherText:d.scopeSplitOtherTextLinks,otherAvatar:d.scopeSplitOtherAvatarLinks});
              })()`,
      }),
    );
    assert.equal(facts.mask, expectedMask, name);
    if (name === 'raw_cap') assert.equal(facts.cap, true, name);
    else if (name === 'rendered_other_avatar') {
      assert.equal(facts.raw, 3, name);
      assert.equal(facts.rendered, 3, name);
      assert.equal(facts.hidden, 0, name);
      assert.equal(facts.pair, 0, name);
      assert.equal(facts.otherText, 0, name);
      assert.equal(facts.otherAvatar, 1, name);
    } else {
      assert.equal(
        facts.hidden,
        name === 'visible_copy' ? 0 : name.startsWith('rotation_') ? 2 : 1,
        name,
      );
      assert.equal(
        facts.raw,
        name === 'pair_copy' ? 3 : name.startsWith('rotation_') ? 5 : 4,
        name,
      );
      assert.equal(
        facts.rendered,
        name === 'pair_copy' ? 2 : name === 'visible_copy' ? 4 : 3,
        name,
      );
      assert.equal(facts.pair, positive ? 4 : 0, name);
      assert.equal(facts.otherText, 1, name);
      assert.equal(facts.otherAvatar, 0, name);
    }
    if (positive) {
      assert.equal((await mediaFacts('loading_fixture')).kind, 'loading', name);
      // The second author opened directly: refused, and the log can tell what the row looks like.
      const direct = JSON.parse(await invoke('evaluate', {
        script: `InstagramProbe.transportWorklistMedia(${JSON.stringify(shortcode)},'loading_fixture')`,
      }));
      assert.equal(direct.diagnostic.reason, 'split_owner_row', name);
      assert.deepEqual(direct.diagnostic.shape, ['permalink_of_another', 'author_row_two_names'], name);
      await advanceShared();
    }
    result.sharedHiddenLinks.push({ name, ...facts, accepted: positive });
  }
  result.sharedPublicationBounds = [];
  for (const name of [
    'many_comments',
    'eligible_cap',
    'raw_cap',
    'invalid_instant',
    'instant_conflict',
    'wrong_owner',
    'duplicate_prefix',
  ]) {
    result.stage = `shared-publication-${name}`;
    await reloadShared('twoAuthors:canonical');
    const facts = JSON.parse(
      await invoke('evaluate', {
        script: `(()=>{
              const name=${JSON.stringify(name)},permalink=document.querySelector('.permalink');
              const stamp=(parent,instant='2026-01-01T00:00:00Z')=>{
                const time=document.createElement('time');time.setAttribute('datetime',instant);time.textContent='x';parent.append(time);
              };
              if(name==='many_comments'||name==='raw_cap'){
                const comment=document.createElement('a');comment.href='/commenter/';document.querySelector('.comments').append(comment);
                for(let index=0;index<(name==='many_comments'?20:512);index++)stamp(comment);
              }
              if(name==='eligible_cap')for(let index=0;index<16;index++)stamp(permalink);
              if(name==='invalid_instant')document.querySelector('time').setAttribute('datetime','2026-01-01T00:00:00.000000Z');
              if(name==='instant_conflict'){
                const other=document.createElement('a');other.href='/p/${shortcode}/';document.querySelector('.footer').append(other);
                stamp(other,'2026-01-02T00:00:00Z');
              }
              if(name==='wrong_owner'){
                const other=document.createElement('a');other.href='/other_original/p/${shortcode}/';document.querySelector('.footer').append(other);stamp(other);
              }
              if(name==='duplicate_prefix')permalink.after(permalink.cloneNode(true));
              const media=JSON.parse(InstagramProbe.transportMedia(${JSON.stringify(shortcode)},'fixture_original',true));
              const snapshot=InstagramProbe.snapshot(),d=snapshot.diagnostics;
              return JSON.stringify({kind:media.kind,reason:media.diagnostic?.reason||'none',
                mask:d.scopeSplitPublicationMask,times:d.scopeSplitPublicationTimes,
                permalinks:d.scopeSplitPublicationPermalinks,instants:d.scopeSplitPublicationInstants});
            })()`,
      }),
    );
    assert.equal(facts.kind, name === 'many_comments' ? 'photo' : 'loading', name);
    if (name === 'many_comments') {
      assert.equal(facts.mask & 1, 0);
      assert.equal(facts.permalinks, 1);
      assert.equal(facts.instants, 1);
    }
    if (name === 'eligible_cap' || name === 'raw_cap') assert.equal(facts.mask & 1, 1, name);
    if (name === 'invalid_instant') assert.equal(facts.mask & 2, 2);
    if (name === 'instant_conflict') assert.equal(facts.mask & 16, 16);
    if (name === 'duplicate_prefix') {
      assert.equal(facts.mask & 8, 8);
      assert.equal(facts.permalinks, 2);
    }
    result.sharedPublicationBounds.push({ name, ...facts });
  }
  result.sharedDiagnostics = [];
  for (const [name, variant, mutation, selected] of [
    ['pair_context', 'twoAuthors:canonical', 'none', 'fixture_original'],
    ['owner_avatar_tuple', 'shared:canonical', 'owner_avatar', 'loading_fixture'],
    ['compact_count_tuple', 'shared:canonical', 'compact_count', 'loading_fixture'],
    ['unknown_count_tuple', 'shared:canonical', 'unknown_count', 'loading_fixture'],
    ['foreign_profile_tuple', 'shared:canonical', 'third_profile', 'loading_fixture'],
    ['wrong_name', 'wrongName', 'none', 'loading_fixture'],
    ['tall_row', 'carousel', 'tall', 'loading_fixture'],
    ['covered_pair', 'twoAuthors:coveredNames', 'none', 'fixture_original'],
    ['foreign_visible', 'foreignPostInCard', 'none', 'loading_fixture'],
    ['foreign_hidden', 'foreignPostInCard', 'hide_foreign', 'loading_fixture'],
    ['owner_conflict', 'carousel', 'foreign_owner', 'loading_fixture'],
    ['nested_article', 'carousel', 'nested', 'loading_fixture'],
    ['invalid_time', 'twoAuthors:canonical', 'invalid_time', 'fixture_original'],
    ['duplicate_time', 'twoAuthors:canonical', 'duplicate_time', 'fixture_original'],
    ['diagnostic_failure', 'twoAuthors:canonical', 'diagnostic_failure', 'loading_fixture'],
  ]) {
    result.stage = `shared-diagnostic-${name}`;
    await reloadShared(variant);
    const facts = JSON.parse(
      await invoke('evaluate', {
        script: `(()=>{
              const mutation=${JSON.stringify(mutation)},row=document.querySelector('.authorRow');
              if(['owner_avatar','compact_count','unknown_count'].includes(mutation)){
                const avatars=row.querySelector('.sharedAvatars'),anchor=document.createElement('a');
                anchor.href='/loading_fixture/';anchor.style.cssText='display:block;width:44px;height:44px;flex:none';
                avatars.before(anchor);anchor.append(avatars);
              }
              if(mutation==='compact_count')row.querySelector('.coauthors').textContent='외2명';
              if(mutation==='unknown_count')row.querySelector('.coauthors').textContent='Other authors';
              if(mutation==='third_profile'){
                const anchor=document.createElement('a');anchor.href='/other_author/';anchor.textContent='other_author';
                row.querySelector('.sharedName').append(anchor);
              }
              if(mutation==='tall')row.style.height='150px';
              if(mutation==='hide_foreign')document.querySelector('a[href="/p/ForeignTwo/"]').hidden=true;
              if(mutation==='foreign_owner'){
                const anchor=document.createElement('a');anchor.href='/foreign_owner/p/${shortcode}/';anchor.hidden=true;
                document.querySelector('.comments').append(anchor);
              }
              if(mutation==='nested'){
                const article=document.createElement('article');article.hidden=true;document.querySelector('.comments').append(article);
              }
              if(mutation==='invalid_time')document.querySelector('time').setAttribute('datetime','2026-01-01T00:00:00.000000Z');
              if(mutation==='duplicate_time')document.querySelector('.footer').append(document.querySelector('.permalink').cloneNode(true));
              if(mutation==='diagnostic_failure'){
                const original=row.querySelectorAll.bind(row);
                row.querySelectorAll=selector=>{if(selector==='*')throw new Error('PRIVATE_DIAGNOSTIC_CANARY');return original(selector)};
              }
              const beforeDOM=document.querySelector('main').outerHTML;
              const before=InstagramProbe.transportMedia(${JSON.stringify(shortcode)},${JSON.stringify(selected)},true);
              const snapshot=InstagramProbe.snapshot();
              const after=InstagramProbe.transportMedia(${JSON.stringify(shortcode)},${JSON.stringify(selected)},true);
              const details=Object.fromEntries(Object.entries(snapshot.diagnostics).filter(([key])=>key.startsWith('scopeSplit')));
              return JSON.stringify({details,blocked:!!snapshot.blockReason,unchanged:before===after,
                immutable:beforeDOM===document.querySelector('main').outerHTML,numeric:Object.values(details).every(Number.isSafeInteger)});
            })()`,
      }),
    );
    assert.equal(facts.unchanged, true, name);
    assert.equal(facts.immutable, true, name);
    assert.equal(facts.numeric, true, name);
    const d = facts.details;
    assert.equal(d.scopeSplitAttempted, 1, name);
    if (name === 'pair_context') {
      assert.equal(d.scopeSplitRowForms & 4, 4);
      assert.equal(d.scopeSplitRowForms & 16, 0);
      assert.equal(d.scopeSplitRowMask & 128, 128);
      assert.equal(d.scopeSplitPairRefusal, 0);
    }
    if (['owner_avatar_tuple', 'compact_count_tuple', 'unknown_count_tuple'].includes(name)) {
      assert.equal(d.scopeSplitRowLinks, 3);
      assert.equal(d.scopeSplitProfileTargets, 1);
      assert.equal(d.scopeSplitOwnerTextLinks, 1);
      assert.equal(d.scopeSplitOwnerAvatarLinks, 1);
      assert.equal(d.scopeSplitOwnerAvatarMedia, 2);
      assert.equal(d.scopeSplitSamePostLinks, 1);
      assert.equal(d.scopeSplitCountLinks, name === 'owner_avatar_tuple' ? 1 : 0);
      assert.equal(d.scopeSplitOtherLinks, name === 'owner_avatar_tuple' ? 0 : 1);
      assert.equal(
        d.scopeSplitCountLabelMask,
        name === 'owner_avatar_tuple' ? 3 : name === 'compact_count_tuple' ? 2 : 0,
      );
      assert.equal(d.scopeSplitRefusal, 3); // Tuple diagnostics do not admit this unsupported row.
    }
    if (name === 'foreign_profile_tuple') {
      assert.equal(d.scopeSplitRowLinks, 3);
      assert.equal(d.scopeSplitProfileTargets, 2);
      assert.equal(d.scopeSplitOwnerAvatarLinks, 0);
      assert.equal(d.scopeSplitOtherLinks, 1);
    }
    if (name === 'wrong_name') assert.equal(d.scopeSplitRowMask & 2048, 2048);
    if (name === 'tall_row') {
      assert.equal(d.scopeSplitRowMask & 8, 8);
      assert.equal(d.scopeSplitRowHeight, 150);
    }
    if (name === 'covered_pair') assert.equal(d.scopeSplitPairRefusal, 3);
    if (name === 'foreign_visible' || name === 'foreign_hidden') {
      assert.equal(d.scopeSplitConflictMask & 2, 2);
      assert.equal(d.scopeSplitForeignPosts, 1);
      assert.equal(d.scopeSplitForeignRendered, name === 'foreign_visible' ? 1 : 0);
    }
    if (name === 'owner_conflict') {
      assert.equal(d.scopeSplitConflictMask & 4, 4);
      assert.equal(d.scopeSplitForeignOwners, 1);
    }
    if (name === 'nested_article') assert.equal(d.scopeSplitConflictMask & 1, 1);
    if (name === 'invalid_time') {
      assert.equal(d.scopeSplitConflictMask & 8, 8);
      assert.equal(d.scopeSplitPublicationMask & 2, 2);
    }
    if (name === 'duplicate_time') {
      assert.equal(d.scopeSplitConflictMask & 8, 8);
      assert.equal(d.scopeSplitPublicationMask & 8, 8);
      assert.equal(d.scopeSplitPublicationPermalinks, 2);
      assert.equal(d.scopeSplitPublicationInstants, 1);
    }
    assert.equal(d.scopeSplitDiagnosticError, name === 'diagnostic_failure' ? 1 : 0, name);
    result.sharedDiagnostics.push({ name, ...facts });
  }
  assert.doesNotMatch(
    JSON.stringify(result.sharedDiagnostics),
    /PRIVATE|fixture_original|foreign_owner|instagram|https|blob:|<|>/i,
  );

}
