// Pages that Instagram refuses, and posts that are gone.
import assert from 'node:assert/strict';
import { EventEmitter } from 'node:events';
import { readProbe } from '../../../../shared/Browser/read-probe.mjs';
import { nextPost, post, until } from './fixtures.mjs';

export async function membershipNetwork(world) {
  const { invoke, result, statusScript, window } = world;
  const probe = readProbe();
  const unavailable = 'ownership_document_unavailable';
  const binding = (url, entry = 'membership_check') => ({url, profile:'loading_fixture', entry});
  const read = (url, script, entry) => invoke('evaluate', {script, ownership_document:binding(url, entry)}, 2);
  await until(() => world.contents.getURL() === post && !world.contents.isLoadingMainFrame(), 3000, 'membership healthy commit');
  result.membershipBindings = [];
  for (const status of [200,404,410]) {
    const url = status === 200 ? post : `https://www.instagram.com/p/Membership${status}/`;
    if (status !== 200) assert.equal(await invoke('navigate',{url},5),'started');
    await until(() => world.contents.getURL() === url && !world.contents.isLoadingMainFrame(),3000,'membership exact document');
    const code = new URL(url).pathname.split('/')[2];
    const value = await read(url,`${probe}\nwindow.InstagramProbe.transportMembershipCheck(${JSON.stringify(code)},'loading_fixture',muselensMembershipResponseStatus);`);
    assert.equal(value,status === 200 ? 'membership_unverified' : 'membership_unavailable');
    assert.equal(await read(url,'String(muselensMembershipResponseStatus)'),String(status));
    if (status === 200) {
      const inbox = '<a href="/direct/inbox/">Inbox</a>';
      const metadata = `<section><a href="${post}"><time datetime="2026-01-01T00:00:00.000Z">January 1</time></a><p>Post metadata remains readable without any author or ready media. PRIVATE_MEMBERSHIP_METADATA_CANARY</p><img id="unreadableFixtureMedia" alt="Unreadable fixture"></section>`;
      const style = '<style>nav,main,article,header,a,time,section,p,h1,h2{display:block;min-height:24px}main{min-height:200px}input{width:200px;height:40px}</style>';
      const surface = async (content = metadata, authentication = `<nav>${inbox}</nav>`, attributes = '', canonical = post, mainTag = 'main', ogValues = []) => {
        const body = `${style}${authentication}<${mainTag} ${attributes}>${content}</${mainTag}>`;
        await invoke('evaluate',{script:`document.body.innerHTML=${JSON.stringify(body)};(()=>{const canonicals=Array.from(document.head.querySelectorAll('link[rel="canonical"]'));const previous=canonicals.shift();for(const extra of canonicals)extra.remove();const value=${JSON.stringify(canonical)};if(value===null){previous?.remove()}else{const marker=previous||document.createElement('link');marker.rel='canonical';marker.href=value;if(!marker.isConnected)document.head.append(marker)}for(const previousOG of document.head.querySelectorAll('meta[property="og:url"]'))previousOG.remove();for(const value of ${JSON.stringify(ogValues)}){const element=document.createElement('meta');element.setAttribute('property','og:url');element.setAttribute('content',value);document.head.append(element)}})();'set'`});
      };
      const classify = () => read(post,`${probe}\nwindow.InstagramProbe.transportMembershipCheck('LoadingFixtureOne','loading_fixture',muselensMembershipResponseStatus);`);
      const check = async (name,expected,content=metadata,authentication=`<nav>${inbox}</nav>`,attributes='',canonical=post,mainTag='main',ogValues=[]) => {
        await surface(content,authentication,attributes,canonical,mainTag,ogValues);
        const observed=await classify();
        assert.equal(observed,expected,name);
        assert.match(observed,/^(?:membership_(?:unverified|unavailable|refusal_(?:authentication|ambiguous|busy|not_visible|scope_mismatch|context_changed|missing_main|missing_metadata|missing_exact_marker|generic_error_surface))|login|challenge|restricted|unclear)$/);
        assert.doesNotMatch(observed,/PRIVATE|https?:|[<>]/);
        result.membershipMetadata.push({name,outcome:expected});
      };
      result.membershipMetadata=[];
      await check('author_and_ready_media_not_required','membership_unverified');
      const failedMedia=JSON.parse(await invoke('evaluate',{script:`${probe}\nwindow.InstagramProbe.transportMedia('LoadingFixtureOne','loading_fixture');`}));
      assert.equal(failedMedia.kind,'loading','Membership metadata must not grant ordinary media authority');
      await check('inbox_navigation_inside_main','membership_unverified',`<nav>${inbox}</nav>${metadata}`,'');
      await check('inbox_role_navigation_inside_main','membership_unverified',`<div role="navigation">${inbox}</div>${metadata}`,'');
      await check('aria_main','membership_unverified',metadata,`<nav>${inbox}</nav>`,'role="main"',post,'div');
      await check('main_and_role_main_deduplicate','membership_unverified',metadata,`<nav>${inbox}</nav>`,'role="main"');
      await check('aria_main_inbox_navigation','membership_unverified',`<nav>${inbox}</nav>${metadata}`,'','role="main"',post,'div');
      await check('aria_main_inbox_without_navigation','membership_refusal_authentication',`${inbox}${metadata}`,'','role="main"',post,'div');
      await check('nested_semantic_mains','membership_refusal_ambiguous',`<div role="main">${metadata}</div>`);
      await check('missing_author_no_timestamp','membership_unverified',`<section><h2>Substantive post caption</h2><p>This registered post has readable metadata.</p></section>`);
      await check('healthy_exact_permalink_without_head_marker','membership_unverified',metadata,`<nav>${inbox}</nav>`,'',null);
      const timestampPermalink=(href,datetime='2026-01-01T00:00:00.000Z',attributes='')=>`<section><a id="timestampPermalink" href="${href}"><time ${attributes} datetime="${datetime}">January 1</time></a><p>Readable registered post metadata.</p></section>`;
      const queryCheck=(name,expected,content,canonical=null,og=[])=>check(name,expected,content,`<nav>${inbox}</nav>`,'',canonical,'main',og);
      await queryCheck('timestamp_carousel_first','membership_unverified',timestampPermalink(`${post}?img_index=1`));
      await queryCheck('timestamp_carousel_protocol_ceiling','membership_unverified',timestampPermalink(`${post}?img_index=10000`));
      await queryCheck('timestamp_carousel_relative_permalink','membership_unverified',timestampPermalink('/p/LoadingFixtureOne/?img_index=2'));
      await queryCheck('timestamp_carousel_owner_alias','membership_unverified',timestampPermalink('https://www.instagram.com/fixture_profile/reel/LoadingFixtureOne/?img_index=3'));
      for(const [name,query] of [
        ['zero','?img_index=0'],['over_ceiling','?img_index=10001'],['leading_zero','?img_index=01'],
        ['plus','?img_index=+1'],['decimal','?img_index=1.0'],['encoded_name','?img%5Findex=1'],
        ['encoded_value','?img_index=%31'],['duplicate','?img_index=1&img_index=2'],
        ['extra','?img_index=1&fixture=1'],['fragment','?img_index=1#fixture'],
        ['empty_fragment','?img_index=1#'],['other_name','?slide=1'],
      ]) await queryCheck(`timestamp_carousel_rejects_${name}`,'membership_refusal_missing_exact_marker',timestampPermalink(`${post}${query}`));
      await queryCheck('queried_generic_anchor_is_not_timestamp_identity','membership_refusal_missing_exact_marker',`<section><a href="${post}?img_index=1">Readable post permalink</a></section>`);
      await queryCheck('queried_timestamp_requires_valid_instant','membership_refusal_missing_exact_marker',timestampPermalink(`${post}?img_index=1`,'not-a-publication-instant'));
      await queryCheck('queried_timestamp_must_be_rendered','membership_refusal_missing_exact_marker',timestampPermalink(`${post}?img_index=1`,undefined,'hidden'));
      await queryCheck('queried_timestamp_must_have_exact_code','membership_refusal_missing_exact_marker',timestampPermalink(`${nextPost}?img_index=1`));
      await queryCheck('queried_timestamp_must_have_exact_origin','membership_refusal_missing_exact_marker',timestampPermalink('https://example.invalid/p/LoadingFixtureOne/?img_index=1'));
      for(const [name,wrapper] of [['header','header'],['navigation','nav'],['comment','div role="comment"'],['busy','div aria-busy="true"']]) {
        const tag=wrapper.split(' ')[0];
        await queryCheck(`queried_timestamp_excludes_${name}`,'membership_refusal_missing_exact_marker',`<${wrapper}>${timestampPermalink(`${post}?img_index=1`)}</${tag}><p>Readable registered post metadata.</p>`);
      }
      await queryCheck('timestamp_does_not_override_queried_canonical','membership_refusal_scope_mismatch',timestampPermalink(`${post}?img_index=1`),`${post}?img_index=1`);
      await queryCheck('timestamp_does_not_override_queried_og','membership_refusal_scope_mismatch',timestampPermalink(`${post}?img_index=1`),null,[`${post}?img_index=1`]);
      for(const [name,mutation] of [
        ['anchor_replaced',"const anchor=document.querySelector('#timestampPermalink');anchor.replaceWith(anchor.cloneNode(true))"],
        ['time_replaced',"const time=document.querySelector('#timestampPermalink time');time.replaceWith(time.cloneNode(true))"],
        ['raw_href_changed',`document.querySelector('#timestampPermalink').setAttribute('href',${JSON.stringify(`${post}?img_index=1`)})`],
        ['carousel_ordinal_changed',"document.querySelector('#timestampPermalink').setAttribute('href','/p/LoadingFixtureOne/?img_index=2')"],
        ['raw_datetime_changed',"document.querySelector('#timestampPermalink time').setAttribute('datetime','2026-01-01T00:00:00Z')"],
      ]) {
        await surface(timestampPermalink('/p/LoadingFixtureOne/?img_index=1'),`<nav>${inbox}</nav>`,'',null);
        const outcome=await read(post,`${probe}\n(()=>{const result=window.InstagramProbe.transportMembershipCheck('LoadingFixtureOne','loading_fixture',muselensMembershipResponseStatus);setTimeout(()=>{${mutation}},50);return result})()`);
        assert.equal(outcome,'membership_refusal_context_changed',name);
        result.membershipMetadata.push({name:`timestamp_carousel_${name}`,outcome});
      }
      await check('healthy_without_any_exact_marker','membership_refusal_missing_exact_marker','<p>This registered post has readable metadata.</p>',`<nav>${inbox}</nav>`,'',null);
      const noPermalink='<section><p>Substantive post metadata without a rendered permalink.</p></section>';
      await check('og_exact_identity_fallback','membership_unverified',noPermalink,`<nav>${inbox}</nav>`,'',null,'main',[post]);
      await check('og_agrees_with_canonical','membership_unverified',metadata,`<nav>${inbox}</nav>`,'',post,'main',[post]);
      await check('og_agrees_with_permalink','membership_unverified',metadata,`<nav>${inbox}</nav>`,'',null,'main',[post]);
      await check('wrong_og_with_canonical','membership_refusal_scope_mismatch',metadata,`<nav>${inbox}</nav>`,'',post,'main',[nextPost]);
      await check('wrong_og_with_permalink','membership_refusal_scope_mismatch',metadata,`<nav>${inbox}</nav>`,'',null,'main',[nextPost]);
      await check('duplicate_og','membership_refusal_ambiguous',noPermalink,`<nav>${inbox}</nav>`,'',null,'main',[post,post]);
      await check('conflicting_og_values','membership_refusal_ambiguous',noPermalink,`<nav>${inbox}</nav>`,'',null,'main',[post,nextPost]);
      await check('canonical_and_reel_og_alias','membership_unverified',metadata,`<nav>${inbox}</nav>`,'',post,'main',['https://www.instagram.com/reel/LoadingFixtureOne/']);
      await check('owner_prefixed_canonical_and_plain_og','membership_unverified',metadata,`<nav>${inbox}</nav>`,'','https://www.instagram.com/fixture_profile/p/LoadingFixtureOne/','main',[post]);
      await check('owner_prefixed_permalink_and_plain_og','membership_unverified',`${noPermalink}<a href="https://www.instagram.com/fixture_profile/p/LoadingFixtureOne/">Exact post</a>`,`<nav>${inbox}</nav>`,'',null,'main',[post]);
      await check('queried_og','membership_refusal_scope_mismatch',noPermalink,`<nav>${inbox}</nav>`,'',null,'main',[`${post}?img_index=2`]);
      await check('fragment_og','membership_refusal_scope_mismatch',noPermalink,`<nav>${inbox}</nav>`,'',null,'main',[`${post}#fixture`]);
      await check('foreign_origin_og','membership_refusal_scope_mismatch',noPermalink,`<nav>${inbox}</nav>`,'',null,'main',['https://example.invalid/p/LoadingFixtureOne/']);
      await check('empty_og','membership_refusal_scope_mismatch',noPermalink,`<nav>${inbox}</nav>`,'',null,'main',['']);
      await check('relative_og','membership_refusal_scope_mismatch',noPermalink,`<nav>${inbox}</nav>`,'',null,'main',['/p/LoadingFixtureOne/']);
      await check('control_character_og','membership_refusal_scope_mismatch',noPermalink,`<nav>${inbox}</nav>`,'',null,'main',['https://www.instagram.com/\np/LoadingFixtureOne/']);
      await check('og_does_not_override_foreign_permalink','membership_refusal_ambiguous',`${noPermalink}<a href="${nextPost}">Another post</a>`,`<nav>${inbox}</nav>`,'',null,'main',[post]);
      await check('og_does_not_override_short_body_gate','membership_refusal_missing_metadata','<p>x</p>',`<nav>${inbox}</nav>`,'',null,'main',[post]);
      await check('og_does_not_override_empty_body_gate','membership_refusal_missing_metadata','<img alt="Unloaded fixture">',`<nav>${inbox}</nav>`,'',null,'main',[post]);
      await check('foreign_author_not_an_acquisition_gate','membership_unverified',`<header><a href="/fixture_other/">fixture_other</a></header>${metadata}`);
      await check('hidden_authentication','membership_refusal_not_visible',metadata,`<nav hidden>${inbox}</nav>`);
      await check('authentication_inside_article','membership_refusal_authentication',metadata,`<article>${inbox}</article>`);
      await check('authentication_inside_dialog','membership_refusal_authentication',metadata,`<div role="dialog">${inbox}</div>`);
      await check('inbox_inside_main_without_navigation','membership_refusal_authentication',`${inbox}${metadata}`,'');
      await check('unbounded_authentication_navigation','membership_refusal_ambiguous',`<nav>${inbox}${'<span>Fixture</span>'.repeat(65)}</nav>${metadata}`,'');
      await check('missing_authentication','membership_refusal_authentication',metadata,'');
      await check('empty_main','membership_refusal_missing_metadata',`<a href="${post}"></a>`);
      await invoke('evaluate',{script:"document.querySelector('main').remove();'set'"});
      assert.equal(await classify(),'membership_refusal_missing_main');
      await check('busy_main','membership_refusal_busy',metadata,`<nav>${inbox}</nav>`,'aria-busy="true"');
      await check('hidden_main','membership_refusal_not_visible',metadata,`<nav>${inbox}</nav>`,'hidden');
      await check('ambiguous_main','membership_refusal_ambiguous',`${metadata}</main><main><p>Other main</p>`);
      await check('unbounded_main','membership_refusal_ambiguous',`${metadata}${'<span>Fixture</span>'.repeat(2050)}`);
      await check('wrong_canonical','membership_refusal_scope_mismatch',metadata,`<nav>${inbox}</nav>`,'',nextPost);
      await check('generic_error_is_not_permanent','membership_refusal_generic_error_surface','<h2>Something went wrong</h2>');
      await check('loading_post_shell','membership_refusal_busy','<h2>Loading post…</h2>');
      await check('article_wrapped_loading_post_shell','membership_refusal_busy','<article><h2>Loading post…</h2></article>');
      await check('article_wrapped_generic_error_shell','membership_refusal_generic_error_surface','<article><h2>Something went wrong</h2></article>');
      await check('explicit_status_loading_shell','membership_refusal_busy','<article><div role="status">Loading post...</div></article>');
      await check('incidental_caption_error_phrase','membership_unverified','<article><p>Something went wrong while loading post previews yesterday; this is a substantive caption.</p></article>');
      await check('incidental_articleless_caption_error_phrase','membership_unverified','<section><p>Something went wrong while loading post previews yesterday; this is a substantive caption.</p></section>');
      await check('explicit_unavailable_heading','membership_unavailable',"<h2>Sorry, this page isn't available.</h2><p>The link may be broken, or the page may have been removed.</p>");
      await check('explicit_unavailable_without_canonical','membership_unavailable',"<h2>Sorry, this page isn't available.</h2><p>The link may be broken, or the page may have been removed.</p>",`<nav>${inbox}</nav>`,'',null);
      const unavailableKo = '<p>죄송합니다. 페이지를 사용할 수 없습니다.</p><p>클릭하신 링크가 잘못되었거나 페이지가 삭제되었습니다. <a href="/">Instagram으로 돌아가기.</a></p>';
      await queryCheck('korean_plain_unavailable_with_home_action','membership_unavailable',unavailableKo);
      await queryCheck('korean_unavailable_requires_exact_home_action','membership_refusal_missing_exact_marker',unavailableKo.replace('href="/"','href="/explore/"'));
      await queryCheck('korean_unavailable_requires_full_surface','membership_refusal_missing_exact_marker',`<p>Reported by another account:</p>${unavailableKo}`);
      await queryCheck('korean_unavailable_never_matches_post_article','membership_refusal_missing_exact_marker',`<article>${unavailableKo}</article>`);
      await check('absence_does_not_require_og_identity','membership_unavailable',"<h2>Sorry, this page isn't available.</h2><p>The link may be broken, or the page may have been removed.</p>",`<nav>${inbox}</nav>`,'',null,'main',[nextPost]);
      await check('generic_error_without_canonical_is_not_permanent','membership_refusal_generic_error_surface','<h2>Something went wrong</h2>',`<nav>${inbox}</nav>`,'',null);
      await check('caption_unavailable_text_is_not_an_error_surface','membership_unverified',"<article><h2>Sorry, this page isn't available.</h2><p>This is ordinary caption text inside a post.</p></article>");
      await check('login_remains_global','login','<input type="password">');
      await check('challenge_remains_global','challenge','<h1>Verify your identity</h1>');
      await check('rate_limit_remains_global','restricted','<div role="dialog"><h2>Try again later</h2><p>We restrict certain activity to protect our community.</p></div>');
      await check('unclear_notice_remains_global','unclear','<h2>Try again later</h2>');
      await surface();
      const changed=await read(post,`${probe}\n(()=>{const result=window.InstagramProbe.transportMembershipCheck('LoadingFixtureOne','loading_fixture',muselensMembershipResponseStatus);setTimeout(()=>document.querySelector('main').replaceWith(document.querySelector('main').cloneNode(true)),50);return result})()`);
      assert.equal(changed,'membership_refusal_context_changed');
      result.membershipMetadata.push({name:'changed_context',outcome:changed});
      await surface();
      const loadingChanged=await read(post,`${probe}\n(()=>{const result=window.InstagramProbe.transportMembershipCheck('LoadingFixtureOne','loading_fixture',muselensMembershipResponseStatus);setTimeout(()=>document.querySelector('main').innerHTML='<article><h2>Loading post…</h2></article>',50);return result})()`);
      assert.equal(loadingChanged,'membership_refusal_context_changed');
      result.membershipMetadata.push({name:'positive_changed_to_loading',outcome:loadingChanged});
      await surface(metadata,`<nav>${inbox}</nav>`,'',post,'main',[post]);
      await invoke('evaluate',{script:"document.head.append(document.head.querySelector('link[rel=canonical]').cloneNode(true));'set'"});
      assert.equal(await classify(),'membership_refusal_ambiguous');
      result.membershipMetadata.push({name:'duplicate_canonical_with_og',outcome:'membership_refusal_ambiguous'});
      await surface(metadata,`<nav>${inbox}</nav>`,'',post,'main',[post]);
      const ogReplaced=await read(post,`${probe}\n(()=>{const result=window.InstagramProbe.transportMembershipCheck('LoadingFixtureOne','loading_fixture',muselensMembershipResponseStatus);setTimeout(()=>{const marker=document.head.querySelector('meta[property="og:url"]');marker.replaceWith(marker.cloneNode(true))},50);return result})()`);
      assert.equal(ogReplaced,'membership_refusal_context_changed');
      result.membershipMetadata.push({name:'og_node_replaced',outcome:ogReplaced});
      await surface(metadata,`<nav>${inbox}</nav>`,'',post,'main',[post]);
      const ogChanged=await read(post,`${probe}\n(()=>{const result=window.InstagramProbe.transportMembershipCheck('LoadingFixtureOne','loading_fixture',muselensMembershipResponseStatus);setTimeout(()=>document.head.querySelector('meta[property="og:url"]').setAttribute('content','https://www.instagram.com/reel/LoadingFixtureOne/'),50);return result})()`);
      assert.equal(ogChanged,'membership_refusal_context_changed');
      result.membershipMetadata.push({name:'og_value_changed',outcome:ogChanged});
    }
    if (status !== 200) {
      assert.equal(await invoke('evaluate',{script:'String(document.head.querySelectorAll(\'link[rel="canonical"]\').length)'}),'0','Confirmed404/410 identity comes from the fresh host document');
      assert.equal(await read(url,"window.forbiddenMediaAuthority=true;'unexpected'",'direct'),unavailable);
      assert.equal(await invoke('evaluate',{script:'window.forbiddenMediaAuthority===true'}),'false');
      if (status === 404) {
        const absence = `${probe}\nwindow.InstagramProbe.transportMembershipCheck('Membership404','loading_fixture',muselensMembershipResponseStatus);`;
        await invoke('evaluate',{script:"document.querySelector('main').replaceChildren();'set'"});
        assert.equal(await read(url,absence),'membership_refusal_missing_metadata');
        result.membershipMetadata.push({name:'malformed404',outcome:'membership_refusal_missing_metadata'});
        await invoke('evaluate',{script:"document.querySelector('main').innerHTML='<h2>Unavailable</h2>';document.querySelector('main').setAttribute('aria-busy','true');'set'"});
        assert.equal(await read(url,absence),'membership_refusal_busy');
        result.membershipMetadata.push({name:'busy404',outcome:'membership_refusal_busy'});
      }
    }
    result.membershipBindings.push({status,value});
  }
  for (const status of [429,500]) {
    const url=`https://www.instagram.com/p/Membership${status}/`;
    assert.equal(await invoke('navigate',{url},5),'started');
    await until(()=>!world.contents.isLoadingMainFrame(),3000,'membership rejected document');
    assert.equal(await read(url,"window.forbiddenMembershipDecision=true;'unexpected'"),unavailable);
    assert.equal(await invoke('evaluate',{script:'window.forbiddenMembershipDecision===true'}),'false');
    if (status === 429) assert.equal(JSON.parse(await invoke('evaluate',{script:statusScript})).state,'rate_limited');
  }
  const redirect='https://www.instagram.com/p/MembershipLogin/';
  await assert.rejects(invoke('navigate',{url:redirect},5),{code:'post_route_refused'});
  await until(()=>!world.contents.isLoadingMainFrame(),3000,'membership login redirect');
  assert.equal(JSON.parse(await invoke('evaluate',{script:statusScript})).state,'login');
  assert.equal(await read(redirect,"'unexpected'"),unavailable);
  result.membershipPresentation={minimized:window.isMinimized(),focused:window.isFocused(),focusEvents: world.focusEvents};
  assert.equal(await invoke('close',{}),'closed');
}

export async function networkRateLimit(world) {
  const { result, invoke, statusScript, browser, navigationStartedAt, window } = world;
  result.stage = 'loopback-https-429';
  await until(
    () => world.contents.getURL() === post && !world.contents.isLoadingMainFrame(),
    3000,
    'loopback HTTP429 commit',
  );
  const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
  assert.equal(status.state, 'rate_limited');
  assert.equal(status.reason, 'rate_limit_response');
  const response = browser.rateLimitResponse();
  result.loopback429 = response?.source;
  assert.equal(response?.source, 'network');
  assert(
    response.retryAfterAt >= navigationStartedAt + 90_000 &&
      response.retryAfterAt <= Date.now() + 90_000,
  );
  result.loopbackPresentation = {
    minimized: window.isMinimized(),
    focused: window.isFocused(),
    focusEvents: world.focusEvents,
  };
  assert.equal(await invoke('close', {}), 'closed');
}

export async function httpRateLimit(world) {
  const { NavigationRateLimitObserver, invoke, statusScript, result, browser, patches, window } = world;
  function evidence({ wireStatus, header, cached, worker, stale, redirected, deliveredStatus = 429, requestedStatus = 429 }) {
    const transport = Object.assign(new EventEmitter(), {
      isAttached: () => false,
      attach: () => undefined,
      sendCommand: async () => undefined,
    });
    const observer = new NavigationRateLimitObserver({ debugger: transport });
    const send = (event, params) => transport.emit('message', null, event, params);
    const requestId = 'browser-request';
    const frameId = 'main-frame';
    const loaderId = 'current-loader';
    observer.watch(nextPost);
    send('Network.requestWillBeSent', {
      requestId,
      type: 'Document',
      frameId,
      loaderId,
      request: { method: 'GET', url: nextPost },
    });
    if (redirected)
      send('Network.requestWillBeSent', { requestId, redirectResponse: {} });
    if (wireStatus !== undefined)
      send('Network.responseReceivedExtraInfo', {
        requestId: stale ? 'earlier-request' : requestId,
        statusCode: wireStatus,
        headers: { 'Retry-After': header, 'Set-Cookie': 'PRIVATE_RATE_HEADER_CANARY' },
      });
    if (cached) send('Network.requestServedFromCache', { requestId });
    send('Network.responseReceived', {
      requestId,
      frameId,
      loaderId,
      type: 'Document',
      hasExtraInfo: wireStatus !== undefined,
      response: {
        url: nextPost,
        status: deliveredStatus,
        fromServiceWorker: worker,
        securityState: 'secure',
        securityDetails: { protocol: 'TLS 1.3' },
      },
    });
    send('Page.frameNavigated', { frame: { id: frameId, loaderId, url: nextPost } });
    const response = observer.response(nextPost,requestedStatus);
    observer.close();
    assert.deepEqual(observer.response(nextPost), { source: 'unknown' });
    assert.doesNotMatch(JSON.stringify(response), /PRIVATE|cookie|instagram|https/i);
    return response;
  }
  const start = Date.now();
  const delta = evidence({ wireStatus: 429, header: '90' });
  assert.equal(delta.source, 'network');
  assert(delta.retryAfterAt >= start + 90_000 && delta.retryAfterAt <= Date.now() + 90_000);
  const retryDate = 'Thu, 01 Jan 2026 01:00:00 GMT';
  assert.deepEqual(evidence({ wireStatus: 429, header: retryDate }), {
    source: 'network',
    retryAfterAt: Date.parse(retryDate),
  });
  assert.deepEqual(evidence({ wireStatus: 429, header: '90\n1' }), { source: 'network' });
  assert.deepEqual(evidence({ wireStatus: 429, cached: true }), { source: 'cache' });
  assert.deepEqual(evidence({ wireStatus: 429, worker: true }), { source: 'service_worker' });
  for (const status of [200,404,410]) {
    const exact={wireStatus:status,deliveredStatus:status,requestedStatus:status};
    assert.deepEqual(evidence(exact),{source:'network'});
    assert.deepEqual(evidence({...exact,cached:true}),{source:'cache'});
    assert.deepEqual(evidence({...exact,worker:true}),{source:'service_worker'});
    assert.deepEqual(evidence({...exact,wireStatus:304}),{source:'unknown'});
    assert.deepEqual(evidence({...exact,wireStatus:undefined}),{source:'unknown'});
    assert.deepEqual(evidence({...exact,redirected:true}),{source:'unknown'});
  }
  for (const scenario of [
    {},
    { wireStatus: 304 },
    { wireStatus: 429, stale: true },
    { wireStatus: 429, redirected: true },
  ])
    assert.deepEqual(evidence(scenario), { source: 'unknown' });
  const statusKeys = [
    'ready',
    'origin',
    'path',
    'state',
    'reason',
    'hasMain',
    'hasArticle',
    'asksAlone',
    'visibility',
    'bodyPresent',
    'bodyChildCount',
    'bodyNodeCount',
    'scriptCount',
    'styleSheetCount',
    'resourceCount',
    'htmlLength',
  ].sort();
  const observe = async (expectedURL) => {
    const raw = await invoke('evaluate', { script: statusScript });
    assert(Buffer.byteLength(raw) < 2048);
    assert.doesNotMatch(raw, /PRIVATE_|responseStatus|navigationEntries|X-Private/i);
    const status = JSON.parse(raw);
    assert.deepEqual(Object.keys(status).sort(), statusKeys);
    assert.equal(status.origin + status.path, expectedURL);
    const timing = JSON.parse(
      await invoke('evaluate', {
        script: `(()=>{const entries=performance.getEntriesByType('navigation');return {count:entries.length,status:entries[0]?.responseStatus,numeric:typeof entries[0]?.responseStatus==='number',routeMatches:entries[0]?.name===location.href}})()`,
      }),
    );
    return {
      state: status.state,
      reason: status.reason,
      ready: status.ready,
      empty:
        status.bodyPresent &&
        !status.hasMain &&
        !status.hasArticle &&
        [
          'bodyChildCount',
          'bodyNodeCount',
          'scriptCount',
          'styleSheetCount',
          'resourceCount',
        ].every((key) => status[key] === 0) &&
        status.htmlLength <= 512,
      timing,
    };
  };
  result.stage = 'empty-http200-status';
  await until(
    () => world.contents.getURL() === post && !world.contents.isLoadingMainFrame(),
    3000,
    'empty HTTP200 commit',
  );
  result.http200 = await observe(post);
  assert.equal(browser.rateLimitResponse(), null);
  assert.deepEqual(result.http200, {
    state: 'ok',
    reason: '',
    ready: 'complete',
    empty: true,
    timing: { count: 1, status: 200, numeric: true, routeMatches: true },
  });
  result.stage = 'language-of-the-page';
  // It takes the name of another language and buttons in it. A page where either is unclear is as before.
  const words = { ko: ['홈', '검색', '좋아요'], en: ['Home', 'Search', 'Like'], fr: ['Accueil', 'Rechercher', 'J’aime'], none: [], few: ['Accueil'] };
  result.languages = {};
  for (const [lang, shown] of [['', 'fr'], ['en', 'en'], ['en-GB', 'fr'], ['KO', 'ko'], ['ko-KR', 'fr'], ['fr', 'fr'], ['zh-Hant', 'fr'], ['fr', 'ko'], ['de', 'en'], ['fr', 'none'], ['fr', 'few'], ['?', 'fr']]) {
    const buttons = words[shown].map((word) => `<button aria-label="${word}" style="width:9px;height:9px"></button>`).join('');
    const script = `document.documentElement.lang=${JSON.stringify(lang)};document.body.innerHTML=${JSON.stringify(buttons)};'set'`;
    assert.equal(await invoke('evaluate', { script }), 'set');
    result.languages[`${lang} ${shown}`] = (await observe(post)).state;
  }
  assert.equal(await invoke('evaluate', { script: "document.documentElement.lang='';document.body.innerHTML='';'set'" }), 'set');
  result.stage = 'empty-http429-status';
  assert.equal(await invoke('navigate', { url: nextPost }), 'started');
  await until(
    () => world.contents.getURL() === nextPost && !world.contents.isLoadingMainFrame(),
    3000,
    'empty HTTP429 commit',
  );
  result.http429 = await observe(nextPost);
  result.local429Evidence = browser.rateLimitResponse();
  assert.deepEqual(result.local429Evidence, { source: 'unknown' });
  assert.equal(
    patches.findLast((patch) => patch.message)?.message,
    'Instagram page reported HTTP 429',
  );
  assert.deepEqual(result.http429, {
    state: 'rate_limited',
    reason: 'rate_limit_response',
    ready: 'complete',
    empty: true,
    timing: { count: 1, status: 429, numeric: true, routeMatches: true },
  });
  result.stage = 'stale-spa-response-status';
  assert.equal(
    await invoke('evaluate', {
      script: `(()=>{history.pushState({},'',${JSON.stringify(post)});return 'moved'})()`,
    }),
    'moved',
  );
  result.staleSPA = await observe(post);
  assert.equal(browser.rateLimitResponse(), null);
  assert.deepEqual(result.staleSPA, {
    state: 'ok',
    reason: '',
    ready: 'complete',
    empty: true,
    timing: { count: 1, status: 429, numeric: true, routeMatches: false },
  });
  assert.equal(world.postRequests, 2);
  assert.equal(await invoke('navigate', { url: nextPost }), 'started');
  assert.equal(await invoke('close', {}), 'closed');
  assert.deepEqual(browser.rateLimitResponse(), { source: 'unknown' });
  assert.equal(world.postRequests, 3);
  await browser.endInvocation();
  assert.equal(browser.rateLimitResponse(), null);
  result.ratePresentation = {
    minimized: window.isMinimized(),
    focused: window.isFocused(),
    focusEvents: world.focusEvents,
  };
  assert.deepEqual(result.ratePresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
  assert.doesNotMatch(
    JSON.stringify([result.http200, result.http429, result.staleSPA]),
    /PRIVATE_|https?:|loading_fixture|LoadingFixture/,
  );
}
