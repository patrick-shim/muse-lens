// The list of a profile: scrolling, whose posts are on it, and the way back to it.
import assert from 'node:assert/strict';
import {
  deadline, engineScript, expectedMembershipCandidates, expectedMembershipState, membershipCases,
  membershipCodes, post, profile, queriedPost, tileImage, until,
} from './fixtures.mjs';

export async function roundTrip(world) {
  const { result, committed, finished, invoke, historyVariant, historyDestination, window } = world;
  result.stage = 'history-profile-commit';
  await deadline(
    Promise.all([committed.promise, finished.promise]),
    5000,
    'history profile commit',
  );
  const [template, routeGuard, membership, historyTemplate] = await Promise.all([
    engineScript('profile_post_anchor_script_template'),
    engineScript('profile_route_guard_helper'),
    engineScript('profile_post_membership_helper'),
    engineScript('profile_history_back_script_template'),
  ]);
  const anchorScript = (click) =>
    template
      .replaceAll('__PROFILE__', JSON.stringify('loading_fixture'))
      .replaceAll('__SHORTCODE__', JSON.stringify('LoadingFixtureOne'))
      .replaceAll('__PROFILE_ROUTE_GUARD_HELPER__', routeGuard)
      .replaceAll('__PROFILE_POST_MEMBERSHIP_HELPER__', membership)
      .replaceAll('__SHOULD_CLICK__', String(click));
  const historyScript = historyTemplate
    .replaceAll('__PROFILE__', JSON.stringify('loading_fixture'))
    .replaceAll('__SHORTCODE__', JSON.stringify('LoadingFixtureOne'));
  const category = (url) =>
    url === profile
      ? 'profile'
      : url === post
        ? 'canonical_post'
        : url === queriedPost
          ? 'query_post'
          : 'other';
  const pageFacts = `(()=>({route:location.pathname===${JSON.stringify(new URL(profile).pathname)}?'profile':location.search?'query_post':'canonical_post',profileDocument:window.historyFixture?.profileDocument??null,persisted:window.historyFixture?.persisted===true,hydrated:document.querySelectorAll('[data-hydrated="original-grid"]').length,y:scrollY,document:document.querySelector('article')?.dataset.document??null,slides:Array.from(document.querySelectorAll('[data-slide]')).filter(el=>!el.hidden&&el.getClientRects().length>0).map(el=>Number(el.dataset.slide)),historyLength:history.length,ready:document.readyState}))()`;
  const observe = async () => {
    const page = JSON.parse(await invoke('evaluate', { script: pageFacts }));
    const entries = world.contents.navigationHistory.getAllEntries();
    return {
      ...page,
      count: entries.length,
      index: world.contents.navigationHistory.getActiveIndex(),
      entries: entries.map((entry) => category(entry.url)),
      profileRequests: world.profileRequests,
      postRequests: world.postRequests,
    };
  };
  result.stage = 'history-profile-hydration';
  await invoke('evaluate', { script: "window.scrollTo(0,1100);'scrolled'" });
  await until(
    async () => (await invoke('evaluate', { script: anchorScript(false) })) === 'found',
    3000,
    'owned history anchor hydration',
  );
  result.historyRoundTrip = {
    spa: historyVariant[1],
    query: historyVariant[2],
    beforeClick: await observe(),
  };
  assert.equal(result.historyRoundTrip.beforeClick.hydrated, 1);
  assert.equal(result.historyRoundTrip.beforeClick.y, 1100);
  result.stage = 'history-owned-anchor-click';
  result.anchorAcknowledgement = await invoke('evaluate', { script: anchorScript(true) });
  assert.equal(result.anchorAcknowledgement, 'clicked');
  await until(
    () => world.contents.getURL() === historyDestination && !world.contents.isLoadingMainFrame(),
    3000,
    'owned history post navigation',
  );
  result.historyRoundTrip.afterClick = await observe();
  result.stage = 'history-canonical-reload';
  result.reloadAcknowledgement = await invoke('reload', { url: post }, 3);
  assert.equal(result.reloadAcknowledgement, 'reload_scheduled');
  result.historyRoundTrip.afterReload = await observe();
  assert.equal(result.historyRoundTrip.afterReload.route, 'canonical_post');
  assert.deepEqual(result.historyRoundTrip.afterReload.slides, [1]);
  assert.notEqual(
    result.historyRoundTrip.afterReload.document,
    result.historyRoundTrip.afterClick.document,
  );
  const previousIndex = result.historyRoundTrip.afterReload.index;
  result.stage = 'history-single-back';
  result.historyAcknowledgement = await invoke('evaluate', { script: historyScript });
  assert.equal(result.historyAcknowledgement, 'back_started');
  await until(
    () =>
      world.contents.navigationHistory.getActiveIndex() < previousIndex &&
      !world.contents.isLoadingMainFrame(),
    3000,
    'single owned history return',
  );
  // Read after the traversal settles; no additional navigation or scrolling
  // repairs its outcome, so the result exposes the actual return boundary.
  // The page draws its grid itself after it is loaded, which a slow computer shows late.
  const settled = performance.now() + 3000;
  do result.historyRoundTrip.afterBack = await observe();
  while (result.historyRoundTrip.afterBack.hydrated !== 1 && performance.now() < settled);
  result.historyRoundTrip.retainedOriginalGrid =
    result.historyRoundTrip.afterBack.profileDocument ===
      result.historyRoundTrip.beforeClick.profileDocument &&
    result.historyRoundTrip.afterBack.hydrated === 1;
  result.historyRoundTrip.returnKind = result.historyRoundTrip.retainedOriginalGrid
    ? 'retained_grid'
    : result.historyRoundTrip.afterBack.hydrated === 1
      ? 'reconstructed_grid'
      : 'requires_grid_recovery';
  result.historyPresentation = {
    minimized: window.isMinimized(),
    focused: window.isFocused(),
    focusEvents: world.focusEvents,
  };
  assert.deepEqual(result.historyPresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
}

export async function membershipDiagnostics(world) {
  const { result, committed, finished, invoke } = world;
  result.stage = 'membership-profile-commit';
  await deadline(
    Promise.all([committed.promise, finished.promise]),
    5000,
    'membership profile commit',
  );
  const [helper, gridTemplate] = await Promise.all([
    engineScript('profile_post_membership_helper'),
    engineScript('profile_grid_script_template'),
  ]);
  const defaultGrid = gridTemplate
    .replaceAll('__PROFILE__', JSON.stringify('loading_fixture'))
    .replaceAll('__PROFILE_POST_MEMBERSHIP_HELPER__', helper);
  const diagnosticGrid = defaultGrid.replace(
    'const diagnosticMembership = false;',
    'const diagnosticMembership = true;',
  );
  const throwingGrid = diagnosticGrid.replace(
    'profilePostMembership(root, expectedProfile, observeMembership)',
    'profilePostMembership(root, expectedProfile, () => { throw new Error("PRIVATE_OBSERVER_CANARY"); })',
  );
  result.stage = 'membership-diagnostic-parity';
  const membershipProjection = JSON.parse(
    await invoke(
      'evaluate',
      {
        script: `(async()=>{
        ${helper}
        const cases=${JSON.stringify(membershipCases.map(([name]) => name))};
        const readDefaultGrid=()=>${defaultGrid};
        const readDiagnosticGrid=()=>${diagnosticGrid};
        const readThrowingGrid=()=>${throwingGrid};
        const mount=async()=>{
          const root=document.getElementById('membership-template').content.firstElementChild.cloneNode(true);
          document.querySelector('main').replaceWith(root);
          const images=Array.from(root.querySelectorAll('img'));
          await Promise.all(images.map(image=>image.decode()));
          return {root,images};
        };
        const outcomes=[];
        for(const name of cases){
          const {root,images}=await mount();
          const target=root.querySelector('#foreign-target');
          if(name.startsWith('three_'))root.querySelector('hr').remove();
          if(name==='three_wrong_tabs')root.querySelector('[role="tablist"]').setAttribute('role','group');
          if(name==='three_branched')root.querySelector('[data-wrapper="2"]').append(document.createElement('div'));
          if(name==='factory')root.querySelector('header').parentElement.append(document.createElement('aside'));
          if(name==='wrapper')root.querySelector('[data-wrapper="2"]').append(document.createElement('div'));
          if(name==='row')root.querySelector('.row').lastElementChild.remove();
          if(name==='action'||name.endsWith('_action'))target.append(document.createElement('button'));
          if(name==='image'){const image=target.querySelector('img');image.src=${JSON.stringify(tileImage(80))};await image.decode()}
          if(name==='neighbor_without_image')images[1].remove();
          if(name==='neighbor_two_images'){
            const copy=images[1].cloneNode();
            images[1].after(copy);
            await copy.decode();
          }
          if(name==='geometry'||name.endsWith('_geometry'))target.querySelector('img').style.width='180px';
          if(name.startsWith('crop_')){
            const image=name==='crop_neighbor_hidden'?images[2]:target.querySelector('img');
            const anchor=image.parentElement;
            image.style.cssText='position:relative;top:-50px;height:300px';
            if(name==='crop_anchor_hidden'||name==='crop_neighbor_hidden'||name==='crop_masked'||name==='crop_escaping_absolute')anchor.style.overflow='hidden';
            if(name==='crop_frame_clip'||name==='crop_partial_clip'){
              const frame=document.createElement('div');
              frame.style.cssText='width:200px;height:'+(name==='crop_partial_clip'?'180':'200')+'px;overflow:clip';
              image.before(frame);frame.append(image);
            }
            if(name==='crop_outer_clip')anchor.closest('.row').style.overflow='hidden';
            if(name==='crop_horizontal_spill'){anchor.style.overflow='hidden';image.style.width='220px'}
            if(name==='crop_masked')image.style.clipPath='inset(0)';
            if(name==='crop_escaping_absolute'){
              root.style.position='relative';
              const top=anchor.getBoundingClientRect().top-root.getBoundingClientRect().top-50;
              image.style.position='absolute';image.style.top=top+'px';image.style.left='0';
            }
          }
          const mediaRoute=name==='foreign_reel'||name.startsWith('reel_')?'reel':name==='foreign_tv'||name.startsWith('tv_')?'tv':null;
          if(mediaRoute)target.href=target.href.replace('/p/','/'+mediaRoute+'/');
          if(name.endsWith('_outside_collection')){
            const outside=document.createElement('aside');
            root.append(outside);
            outside.append(target.parentElement);
          }
          const before=root.outerHTML;
          const absent=profilePostMembership(root,'loading_fixture').evaluate(target);
          const codes=[];
          const collected=profilePostMembership(root,'loading_fixture',code=>codes.push(code)).evaluate(target);
          let thrown=0;
          const throwing=profilePostMembership(root,'loading_fixture',()=>{thrown++;throw new Error('PRIVATE_OBSERVER_CANARY')}).evaluate(target);
          const ordinary=JSON.parse(readDefaultGrid());
          const {membershipCandidates,membershipDiagnostics,...core}=JSON.parse(readDiagnosticGrid());
          const {membershipCandidates:ignoredCandidates,membershipDiagnostics:ignoredDiagnostics,...throwingCore}=JSON.parse(readThrowingGrid());
          const positions=[...ordinary.observations,...ordinary.unresolvedMembers].map(item=>item.position).sort((a,b)=>a-b);
          outcomes.push({name,equal:JSON.stringify(absent)===JSON.stringify(collected)&&JSON.stringify(collected)===JSON.stringify(throwing),accepted:absent.state==='verified',refused:absent.state!=='verified',decision:absent.state,codes,thrown,unchanged:root.outerHTML===before,completeImages:images.filter(image=>image.complete&&image.naturalWidth>0&&image.naturalHeight>0).length,wrappers:root.querySelectorAll('[data-wrapper]').length,compositeParts:root.querySelector('header').parentElement.children.length,
            candidates:membershipCandidates||[],aggregateReason:membershipDiagnostics?.[codes[0]]||0,
            gridAdmitted:ordinary.observations.some(item=>item.url==='https://www.instagram.com/p/LoadingFixtureOne/'),
            unresolved:ordinary.unresolvedMembers.map(item=>[item.shortcode,item.position,item.reason]),
            coverageIncomplete:ordinary.coverageIncomplete,
            sharedPositions:positions.every((position,index)=>position===index+1),
            verifiedCount:ordinary.postObservationCount,
            exactDefault:ordinary.kind==='grid'&&JSON.stringify(ordinary)===JSON.stringify(core),
            traceExceptionParity:JSON.stringify(ordinary)===JSON.stringify(throwingCore)});
        }
        const {root:promotionRoot}=await mount();
        const held=promotionRoot.querySelector('#foreign-target');
        held.querySelector('img').style.width='180px';
        const first=JSON.parse(readDefaultGrid());
        const later=held.closest('.row').cloneNode(true);
        later.querySelector('#foreign-target img').style.width='200px';
        promotionRoot.querySelector('#row-grid').append(later);
        await Promise.all(Array.from(later.querySelectorAll('img'),image=>image.decode()));
        const promoted=JSON.parse(readDefaultGrid());
        const {membershipCandidates:promotionCandidates,membershipDiagnostics:promotionDiagnostics,...promotionCore}=JSON.parse(readDiagnosticGrid());
        const {root:unknownRoot}=await mount();
        const unknown=document.createElement('a');
        unknown.href='/unsupported/UnknownFixture/';
        unknown.textContent='PRIVATE_UNRECOGNIZED_CANARY';
        unknown.style.cssText='display:block;width:200px;height:200px';
        unknownRoot.querySelector('#row-grid').append(unknown);
        const incomplete=JSON.parse(readDefaultGrid());
        return {outcomes,authority:{
          unresolvedFirst:first.unresolvedMembers.length===1&&first.unresolvedMembers[0].position===1,
          promotedVerified:promoted.unresolvedMembers.length===0&&promoted.postObservationCount===3&&
            promoted.observations.some(item=>item.position===1&&item.url==='https://www.instagram.com/p/LoadingFixtureOne/'),
          positionsStable:JSON.stringify(promoted.observations.map(item=>item.position))==='[1,2,3]',
          promotionParity:JSON.stringify(promoted)===JSON.stringify(promotionCore),
          unknownCoverage:incomplete.coverageIncomplete===true,
          unknownHasNoAuthority:incomplete.postObservationCount===3&&incomplete.unresolvedMembers.length===0
        }};
      })()`,
      },
      5,
    ),
  );
  result.membership = membershipProjection.outcomes;
  result.membershipAuthority = membershipProjection.authority;
  assert.deepEqual(result.membershipAuthority, {
    unresolvedFirst: true,
    promotedVerified: true,
    positionsStable: true,
    promotionParity: true,
    unknownCoverage: true,
    unknownHasNoAuthority: true,
  });
  assert.equal(result.membership.length, membershipCases.length);
  for (const [index, [name, code]] of membershipCases.entries()) {
    const observed = result.membership[index];
    assert.equal(observed.name, name);
    assert.equal(observed.equal, true);
    assert.equal(observed.decision, expectedMembershipState(code));
    assert.equal(observed.accepted, code === 'admitted');
    assert.equal(observed.gridAdmitted, code === 'admitted');
    assert.equal(observed.refused, code !== 'admitted');
    assert.deepEqual(observed.codes, [code]);
    assert(observed.codes.every((value) => membershipCodes.has(value)));
    assert.deepEqual(observed.candidates, expectedMembershipCandidates(name, code));
    assert.equal(observed.aggregateReason, 1);
    assert.equal(observed.exactDefault, true);
    assert.equal(observed.traceExceptionParity, true);
    assert.equal(observed.sharedPositions, true);
    assert.equal(observed.coverageIncomplete, code.startsWith('factory_'));
    assert.deepEqual(
      observed.unresolved,
      expectedMembershipState(code) === 'unresolved'
        ? [['LoadingFixtureOne', 1, 'grid_membership_unresolved']]
        : [],
    );
    assert.equal(observed.thrown, 1);
    assert.equal(observed.unchanged, true);
    assert.equal(observed.completeImages, 3);
    assert.equal(observed.wrappers, 4);
    assert.equal(
      observed.compositeParts,
      name.startsWith('three_') ? 3 : name === 'factory' ? 5 : 4,
    );
  }
  assert.doesNotMatch(
    JSON.stringify(result.membership),
    /PRIVATE|fixture_foreign|instagram|https|data:image|<|>/i,
  );
}

export async function scroll(world) {
  const { result, committed, finished, invoke, window } = world;
  result.stage = 'scroll-profile-commit';
  await deadline(
    Promise.all([committed.promise, finished.promise]),
    5000,
    'scroll profile commit',
  );
  const [template, routeGuard] = await Promise.all([
    engineScript('profile_scroll_script_template'),
    engineScript('profile_route_guard_helper'),
  ]);
  const scrollScript = template
    .replaceAll('__PROFILE__', JSON.stringify('loading_fixture'))
    .replaceAll('__VIEWPORT_FRACTION__', '0.85')
    .replaceAll('__PROFILE_ROUTE_GUARD_HELPER__', routeGuard);
  const scrollFacts = `(()=>({y:scrollY,viewport:innerHeight,height:document.scrollingElement.scrollHeight,sentinelTop:document.getElementById('sentinel').getBoundingClientRect().top,hydrated:document.querySelectorAll('#posts a[href="${post}"]').length,intersections:window.fixtureScrolling.intersections,frames:window.fixtureScrolling.frames}))()`;
  result.scrollBefore = JSON.parse(await invoke('evaluate', { script: scrollFacts }));
  assert.equal(result.scrollBefore.y, 0);
  assert(result.scrollBefore.sentinelTop >= result.scrollBefore.viewport);
  assert.equal(result.scrollBefore.hydrated, 0);
  result.stage = 'production-smooth-scroll';
  result.scrollAcknowledgement = await invoke('evaluate', { script: scrollScript });
  assert.equal(result.scrollAcknowledgement, 'scrolled');
  const target = Math.min(
    result.scrollBefore.height - result.scrollBefore.viewport,
    result.scrollBefore.y + result.scrollBefore.viewport * 0.85,
  );
  result.scrollTarget = target;
  result.stage = 'smooth-offset-and-hydration';
  try {
    await until(
      async () => {
        result.scrollAfter = JSON.parse(await invoke('evaluate', { script: scrollFacts }));
        return (
          Math.abs(result.scrollAfter.y - target) <= 2 &&
          result.scrollAfter.hydrated === 1 &&
          result.scrollAfter.intersections >= 1
        );
      },
      3000,
      'genuine minimized smooth scroll and hydration',
    );
  } finally {
    result.scrollPresentation = {
      minimized: window.isMinimized(),
      focused: window.isFocused(),
      focusEvents: world.focusEvents,
    };
  }
  assert(result.scrollAfter.y - result.scrollBefore.y > 1);
  assert.equal(result.scrollAfter.hydrated, 1);
  assert(result.scrollAfter.intersections >= 1);
  assert.deepEqual(result.scrollPresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
}
