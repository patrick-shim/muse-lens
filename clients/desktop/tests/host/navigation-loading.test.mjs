import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { chmod, lstat, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { dirname, join, sep } from 'node:path';
import { fileURLToPath, pathToFileURL } from 'node:url';
import { randomUUID, X509Certificate } from 'node:crypto';
import { EventEmitter, once } from 'node:events';
import { createServer } from 'node:https';

// Lines about the system around it, not about the app: services that a hosted Mac refuses, and
// those that a Linux without a desktop does not have.
const systemNoise = [
  /^(\d{4}-\d\d-\d\d [\d:.]+ Electron(?: Helper)?\[\d+:\d+\] XPC error for connection com\.apple\.backupd\.sandbox\.xpc: Connection invalid|\[\d+:\d{4}\/[\d.]+:ERROR:base\/process\/process_mac\.cc:\d+\] task_policy_set TASK_(?:CATEGORY|SUPPRESSION)_POLICY: .*)$/,
  /^\[\d+:\d{4}\/[\d.]+:(?:ERROR:dbus\/|WARNING:(?:media\/gpu\/vaapi|ui\/gl)\/|ERROR:(?:ui\/gl|gpu)\/).*$/,
  // The end of a program whose window has gone before it.
  /^\[\d+:\d{4}\/[\d.]+:FATAL:content\/child\/child_thread_impl\.cc:\d+\] Crashing because hung$/,
];

// Actual Electron only: no bootstrap, server, real Instagram, credentials or login.
// MUSELENS_NAVIGATION_LOADING_TEST_ROOT=/absolute/private-build-root node --test tests/navigation-loading.mjs
const sourceRoot = fileURLToPath(new URL('../../', import.meta.url));
const controlURL = 'app://muselens/index.html';
const profile = 'https://www.instagram.com/loading_fixture/';
const post = 'https://www.instagram.com/p/LoadingFixtureOne/';
const queriedPost = `${post}?img_index=2`;
const nextPost = 'https://www.instagram.com/p/LoadingFixtureTwo/';
const networkRateLimitCase = 'https-network-rate-limit';
const membershipNetworkCase = 'https-membership-ignore';
const hiddenViewMinimizedCase = 'minimized-hidden-native-view';
const coldInitializationCases = ['cold-persistent-virgin', 'cold-persistent-local-blank'];
const summaryCase = 'summarized-collaborators';
const summaryStamp = '2026-01-01T00:00:00.000Z';
const canonicalSummaryVariant = 'twoAuthors:collaboratorSummary';
const canonicalSummaryLocation = '/explore/locations/123456789/fixture-location/';
const canonicalSummaryLocationStyle = 'display:block;width:180px;height:18px;line-height:18px;font-size:12px';
const canonicalSummaryMarkup = `<script>
  const summaryNames = document.querySelector('.twoAuthorNames');
  const summaryOriginal = summaryNames.firstElementChild;
  const summaryCount = document.createElement('a');
  summaryCount.className = 'coauthors';
  summaryCount.href = '/p/LoadingFixtureOne/';
  summaryCount.textContent = '외 3명';
  summaryNames.replaceChildren(summaryOriginal, summaryCount);

  const summaryDetails = document.createElement('div');
  summaryDetails.style.cssText = 'width:291px;flex:none';
  summaryNames.before(summaryDetails);
  const summaryLocation = document.createElement('a');
  summaryLocation.id = 'summaryLocation';
  summaryLocation.href = '${canonicalSummaryLocation}';
  summaryLocation.textContent = 'Fixture location';
  summaryLocation.style.cssText = '${canonicalSummaryLocationStyle}';
  summaryDetails.append(summaryNames, summaryLocation);
  for (let index = 0; index < 2; index++) {
    const copy = summaryLocation.cloneNode(true);
    copy.id = 'summaryLocationCopy' + index;
    copy.hidden = true;
    copy.style.display = 'none';
    summaryDetails.append(copy);
  }
</script>`;
function collaboratorFixture(variant) {
  const accounts = ['fixture_original', 'loading_fixture', 'fixture_peer_one', 'fixture_peer_two'];
  if (variant === 'missing_selected') accounts[1] = 'fixture_other';
  if (variant === 'wrong_count') accounts.pop();
  const hiddenName = variant === 'hidden_name' ? accounts[3] : null;
  const postContent = `<div class="post" role="dialog" aria-label="Post"><article><header>
    <a href="/fixture_original/">fixture_original</a><a id="summary" href="/p/LoadingFixtureOne/">${variant === 'missing_selected' ? 'and 3 others' : '외 3명'}</a>
    <a id="location" href="/explore/locations/123456789/">Fixture location</a>
    </header><img class="fixturePhoto" alt="Fixture original"><div><a href="/fixture_original/p/LoadingFixtureOne/"><time datetime="${summaryStamp}">January 1</time></a></div></article></div>`;
  return `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${post}">
    <style>body{margin:0;background:#eee}main{min-height:520px}.post{position:absolute;top:20px;left:80px;width:640px;padding:12px;background:white}
    header{display:flex;align-items:center;gap:16px;height:48px}.fixturePhoto{display:block;width:360px;height:400px}
    .participants{position:fixed;z-index:2;left:180px;top:40px;width:420px;padding:16px;background:white}
    .fixtureOverlap{position:fixed;z-index:3;right:20px;top:36px;width:100px;height:40px;background:white}
    .participants header{justify-content:space-between}.participantList{height:126px;overflow:auto}
    .participant{display:flex;align-items:center;gap:12px;height:42px}</style>
    <main>${postContent}</main>
    <script>
    window.summaryFixture={opens:0,closes:0};
    function mountCollaborators(){
    document.querySelector('.fixturePhoto').src=URL.createObjectURL(new Blob(['<svg xmlns="http://www.w3.org/2000/svg" width="360" height="400"><rect width="360" height="400" fill="gray"/></svg>'],{type:'image/svg+xml'}));
    document.querySelector('#summary').addEventListener('click',event=>{
      event.preventDefault();window.summaryFixture.opens++;
      const delayFirstOpen=(${variant === 'delayed'}||${variant === 'late'})&&window.summaryFixture.opens===1;
      const openedAt=performance.now();
      const dialog=document.createElement('div');dialog.className='participants';dialog.setAttribute('role','dialog');
      dialog.innerHTML='<header><h2>공동 작업자</h2><button type="button" aria-label="닫기">닫기</button></header><div class="participantList">'+
        ${JSON.stringify(accounts)}.map(account=>'<div class="participant"><a href="/'+account+'/" aria-label="Avatar">●</a><a href="/'+account+'/"'+(account===${JSON.stringify(hiddenName)}?' aria-hidden="true"':'')+'>'+account+'</a><a href="/'+account+'/">Profile</a></div>').join('')+'</div>';
      const base=document.querySelector('.post');
      dialog.querySelector('button').addEventListener('click',()=>{window.summaryFixture.closes++;dialog.remove();base.removeAttribute('aria-hidden')});
      const showPopup=()=>{
        base.setAttribute('aria-hidden','true');document.body.append(dialog);
        if (${variant === 'transient_overlap' || variant === 'persistent_overlap'}) {
          const overlap=document.createElement('div');
          overlap.className='fixtureOverlap';overlap.setAttribute('role','dialog');overlap.textContent='Fixture overlap';
          document.body.append(overlap);
          if (${variant === 'transient_overlap'}) setTimeout(()=>{window.summaryOverlapCleared=true;overlap.remove()},300);
        }
        if(delayFirstOpen){
          const list=dialog.querySelector('.participantList'),name=list.lastElementChild.children[1].getBoundingClientRect();
          window.summaryFirstPopup={delayMs:Math.round(performance.now()-openedAt),width:innerWidth,height:innerHeight,
            clipped:name.height>0&&name.top>=list.getBoundingClientRect().bottom&&list.scrollTop===0};
        }
      };
      if(delayFirstOpen)setTimeout(showPopup,${variant === 'late' ? 2050 : 150});else showPopup();
    });
    }
    mountCollaborators();</script>`;
}
const loginRoute = 'https://www.instagram.com/accounts/login/';
const challengeRoute = 'https://www.instagram.com/challenge/';
const historyCases = [
  ['history-document-canonical', false, false],
  ['history-document-query', false, true],
  ['history-spa-canonical', true, false],
  ['history-spa-query', true, true],
];
const historyCase = (name) => historyCases.find(([candidate]) => candidate === name);
const blocker = 'https://www.instagram.com/loading-fixture-blocker.js';
const script = `(()=>({state:document.readyState,marker:window.loadingFixture,path:location.pathname}))()`;
const expectedFacts = { state: 'loading', marker: 'committed', path: '/loading_fixture/' };
const membershipCases = [
  ['four_wrappers', 'admitted'],
  ['three_parts', 'admitted'],
  ['three_wrong_tabs', 'factory_tabs_collection'],
  ['three_branched', 'wrapper_path'],
  ['factory', 'factory_composite'],
  ['wrapper', 'wrapper_path'],
  ['row', 'row_structure'],
  ['action', 'tile_action'],
  ['image', 'tile_image_ready'],
  ['neighbor_without_image', 'tile_image_count'],
  ['neighbor_two_images', 'tile_image_count'],
  ['geometry', 'tile_geometry'],
  ['crop_anchor_hidden', 'admitted'],
  ['crop_frame_clip', 'admitted'],
  ['crop_neighbor_hidden', 'admitted'],
  ['crop_unclipped', 'tile_geometry'],
  ['crop_outer_clip', 'tile_geometry'],
  ['crop_partial_clip', 'tile_geometry'],
  ['crop_horizontal_spill', 'tile_geometry'],
  ['crop_masked', 'tile_geometry'],
  ['crop_escaping_absolute', 'tile_geometry'],
  ['foreign_reel', 'admitted'],
  ['foreign_tv', 'admitted'],
  ['reel_action', 'tile_action'],
  ['tv_action', 'tile_action'],
  ['reel_geometry', 'tile_geometry'],
  ['tv_geometry', 'tile_geometry'],
  ['reel_outside_collection', 'candidate_collection'],
  ['tv_outside_collection', 'candidate_collection'],
];
const membershipCodes = new Set([
  'factory_header',
  'factory_composite',
  'factory_tabs_collection',
  'factory_selected',
  'factory_selected_route',
  'candidate_collection',
  'wrapper_grid',
  'wrapper_path',
  'wrapper_depth',
  'row_structure',
  'tile_cell',
  'tile_anchor',
  'tile_action',
  'tile_image_count',
  'tile_image_ready',
  'tile_geometry',
  'row_identity',
  'row_geometry',
  'row_spacing',
  'admitted',
]);
function expectedMembershipCandidates(name, reason) {
  if (reason.startsWith('factory_') || reason === 'candidate_collection') return [];
  const wrapper = reason === 'wrapper_path';
  const imageCount = reason === 'tile_image_count';
  const images = name === 'neighbor_without_image' ? 0 : 2;
  const geometry = reason === 'tile_geometry';
  const crop = name.startsWith('crop_');
  const horizontalSpill = name === 'crop_horizontal_spill';
  const detail = wrapper
    ? {
        held_index: 0,
        sibling_index: 1,
        sibling_children: 0,
        sibling_links: 0,
        sibling_post_links: 0,
        sibling_actions: 0,
        sibling_semantics: 0,
        held_left_delta: 0,
        sibling_left_delta: 0,
        held_top_delta: 0,
        sibling_top_delta: 20000,
        held_right_delta: 0,
        sibling_right_delta: 0,
        held_bottom_delta: 0,
        sibling_bottom_delta: 0,
        detail_capped: 0,
      }
    : geometry
      ? {
          geometry_mask: crop ? (horizontalSpill ? 56 : 40) : 16,
          anchor_width: 20000,
          anchor_height: 20000,
          image_left_delta: 0,
          cell_left_delta: 0,
          image_top_delta: crop ? -5000 : 0,
          cell_top_delta: 0,
          image_right_delta: crop ? (horizontalSpill ? 2000 : 0) : -2000,
          cell_right_delta: 0,
          image_bottom_delta: crop ? 5000 : 0,
          cell_bottom_delta: 0,
          detail_capped: 0,
        }
      : null;
  return [
    [
      'LoadingFixtureOne',
      reason,
      wrapper ? 3 : null,
      wrapper ? 2 : null,
      wrapper ? 'empty_div' : null,
      imageCount || geometry ? 0 : null,
      imageCount ? 1 : geometry ? 0 : null,
      imageCount ? images : null,
      imageCount ? images : null,
      detail,
    ],
  ];
}
function expectedMembershipState(reason) {
  return reason === 'admitted'
    ? 'verified'
    : reason.startsWith('factory_') || reason === 'candidate_collection'
      ? 'none'
      : 'unresolved';
}
const tileImage = (size) =>
  `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}"><rect width="${size}" height="${size}" fill="gray"/></svg>`)}`;

function deadline(promise, milliseconds, label) {
  let timer;
  return Promise.race([
    promise,
    new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error(label)), milliseconds);
    }),
  ]).finally(() => clearTimeout(timer));
}

function deferred() {
  let resolve;
  const promise = new Promise((accept) => (resolve = accept));
  return { promise, resolve };
}

async function until(predicate, milliseconds, label) {
  const started = performance.now();
  while (!(await predicate())) {
    if (performance.now() - started >= milliseconds) throw new Error(label);
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
}

async function electronCase({ app, BrowserWindow, protocol, session }) {
  const harness = process.env['MUSELENS_NAVIGATION_LOADING_HARNESS'];
  const caseName = process.env['MUSELENS_NAVIGATION_LOADING_CASE'];
  const networkRateLimit = caseName === networkRateLimitCase;
  const membershipNetwork = caseName === membershipNetworkCase;
  const coldInitialization = coldInitializationCases.includes(caseName);
  const networkFixture = networkRateLimit || membershipNetwork || coldInitialization;
  const historyVariant = historyCase(caseName);
  const directCase = ['direct-worklist', 'replacement-direct'].includes(caseName);
  const minimizedCase =
    !!historyVariant ||
    [
      'minimized',
      hiddenViewMinimizedCase,
      ...coldInitializationCases,
      'carousel-reload',
      'scroll',
      'split-next',
      'shared-canonical',
      summaryCase,
      'settlement',
      'direct-worklist',
      'replacement-direct',
      'http-rate-limit',
      networkRateLimitCase,
      membershipNetworkCase,
      'profile-commit',
    ].includes(caseName);
  assert(harness);
  assert(
    [
      'committed',
      'uncommitted',
      'anchor',
      'minimized',
      hiddenViewMinimizedCase,
      ...coldInitializationCases,
      'carousel-reload',
      'scroll',
      'membership-diagnostics',
      'split-next',
      'shared-canonical',
      summaryCase,
      'settlement',
      'direct-worklist',
      'replacement-direct',
      'http-rate-limit',
      networkRateLimitCase,
      membershipNetworkCase,
      'profile-commit',
      ...historyCases.map(([name]) => name),
    ].includes(caseName),
  );
  // Electron would open a window for it on the desktop of whoever runs this, and wait there.
  for (const event of ['uncaughtException', 'unhandledRejection'])
    process.on(event, (error) => {
      console.error(error);
      app.exit(3);
    });
  process.umask(0o077);
  app.setName('MuseLens isolated navigation loading check');
  app.setPath('userData', join(harness, 'userData'));
  app.setPath('sessionData', join(harness, 'sessionData'));
  app.setPath('crashDumps', join(harness, 'crashes'));
  app.setAppLogsPath(join(harness, 'logs'));
  if (minimizedCase)
    protocol.registerSchemesAsPrivileged([
      {
        scheme: 'app',
        privileges: { standard: true, secure: true, supportFetchAPI: true, corsEnabled: true },
      },
    ]);
  else app.setActivationPolicy?.('prohibited');
  // Bars that take room, as on Windows, would change the sizes that the cases expect.
  app.commandLine.appendSwitch('hide-scrollbars');
  app.commandLine.appendSwitch('disable-background-networking');
  app.commandLine.appendSwitch('disable-component-update');
  app.commandLine.appendSwitch('disable-sync');
  app.commandLine.appendSwitch('no-proxy-server');
  // The pages of the other cases come from memory, so they need to find nobody.
  if (!networkFixture) app.commandLine.appendSwitch('host-resolver-rules', 'MAP * ^NOTFOUND');
  if (networkFixture) {
    const port = Number(process.env['MUSELENS_NAVIGATION_LOADING_TLS_PORT']);
    assert(Number.isInteger(port) && port >= 1024 && port <= 65535);
    app.commandLine.appendSwitch(
      'host-resolver-rules',
      `MAP www.instagram.com 127.0.0.1:${port}, MAP * ^NOTFOUND`,
    );
    app.commandLine.appendSwitch('disable-quic');
  }

  let window, browser, contents, isolated, control;
  // Windows gives a minimized window no inside.
  const room = () => (process.platform === 'win32' ? window.getNormalBounds() : window.getContentBounds());
  let release;
  const result = { case: caseName, closed: false, stage: 'ready', navigationEvents: [] };
  const watchdog = setTimeout(async () => {
    result.failure = 'watchdog';
    await writeFile(join(harness, 'result.json'), JSON.stringify(result), { mode: 0o600 });
    app.exit(2);
  }, caseName === summaryCase ? 35_000 : 20_000);
  // This fixture owns shutdown: native window teardown must not quit Electron
  // before its bounded final evidence has finished writing.
  app.on('window-all-closed', () => undefined);
  try {
    await app.whenReady();
    if (!minimizedCase) app.dock?.hide();
    session.defaultSession.webRequest.onBeforeRequest(
      { urls: ['<all_urls>'] },
      (_details, callback) => callback({ cancel: true }),
    );
    result.stage = 'import';
    const { BrowserHost, NavigationRateLimitObserver, requestFrame } = await import(
      pathToFileURL(join(harness, 'browser.mjs')).href
    );
    isolated = coldInitialization
      ? session.fromPartition(`persist:navigation-loading-${randomUUID()}`)
      : session.fromPartition(`navigation-loading-${randomUUID()}`, { cache: false });
    result.stage = 'session';
    assert.equal(isolated.isPersistent(), coldInitialization);
    if (coldInitialization) {
      const path = isolated.getStoragePath();
      assert.equal(typeof path, 'string');
      assert(path.startsWith(join(harness, 'sessionData') + sep) ||
        path.startsWith(join(harness, 'userData') + sep));
      result.sessionPersistent = true;
      result.sessionStorageOwned = true;
    } else assert.equal(isolated.getStoragePath(), null);
    if (networkFixture) {
      const fingerprint = process.env['MUSELENS_NAVIGATION_LOADING_TLS_CERT'];
      assert.match(fingerprint, /^(?:[0-9A-F]{2}:){31}[0-9A-F]{2}$/);
      isolated.setCertificateVerifyProc(({ hostname, certificate }, done) => {
        let matched = false;
        try {
          matched =
            hostname === 'www.instagram.com' &&
            new X509Certificate(certificate.data).fingerprint256 === fingerprint;
        } catch {
          /* No other certificate is admitted by this fixture. */
        }
        done(matched ? 0 : -2);
      });
    }
    if (minimizedCase) {
      control = session.fromPartition(`navigation-minimized-control-${randomUUID()}`, {
        cache: false,
      });
      assert.equal(control.isPersistent(), false);
      control.webRequest.onBeforeRequest({ urls: ['<all_urls>'] }, (details, callback) =>
        callback({ cancel: details.url !== controlURL }),
      );
      await control.protocol.handle('app', (incoming) => {
        assert.equal(incoming.url, controlURL);
        return new Response(
          '<!doctype html><meta charset="utf-8"><title>Isolated control fixture</title><main>Isolated minimized startup check</main>',
          {
            headers: {
              'Content-Type': 'text/html; charset=utf-8',
              'Content-Security-Policy': "default-src 'none'",
              'Cache-Control': 'no-store',
            },
          },
        );
      });
    }
    // HTTPS fixtures use in-memory responses or the exact pinned loopback endpoint.
    let denied = 0,
      profileRequests = 0,
      postRequests = 0;
    isolated.webRequest.onBeforeRequest({ urls: ['<all_urls>'] }, (details, callback) => {
      if (networkFixture) {
        if (coldInitialization && details.url === 'about:blank') {
          callback({ cancel: false });
          return;
        }
        const permitted = (coldInitialization ? details.url === post :
          details.url === post || (membershipNetwork && /^https:\/\/www\.instagram\.com\/(?:p\/Membership(?:404|410|429|500|Login)\/|accounts\/login\/)$/.test(details.url))) && details.resourceType === 'mainFrame';
        if (coldInitialization && permitted) postRequests++;
        if (!permitted) denied++;
        callback({ cancel: !permitted });
        return;
      }
      const permitted =
        [
          profile,
          post,
          queriedPost,
          ...(directCase || caseName === 'http-rate-limit'
            ? [nextPost]
            : []),
          ...(['direct-worklist', 'profile-commit'].includes(caseName)
            ? [loginRoute, challengeRoute]
            : []),
          blocker,
          'about:blank',
          ...(caseName === 'membership-diagnostics' ? [tileImage(200), tileImage(80)] : []),
        ].includes(details.url) ||
        (['split-next', 'shared-canonical', summaryCase].includes(caseName) &&
          details.url.startsWith('blob:https://www.instagram.com/'));
      if (!permitted) denied++;
      callback({ cancel: !permitted });
    });
    const requested = deferred();
    const profileRequested = deferred();
    const held = deferred();
    let directHold = null;
    let directResource = null;
    let profileCommitRound = null;
    const profileCommitRounds = [];
    let released = false;
    release = () => {
      released = true;
      held.resolve();
      directHold?.resume.resolve();
      directResource?.resume.resolve();
      for (const round of profileCommitRounds) {
        round.headers.resolve();
        round.resources.resolve();
      }
    };
    const membershipTiles = ['LoadingFixtureOne', 'LoadingFixtureTwo', 'LoadingFixtureThree']
      .map(
        (code, index) =>
          `<div class="cell"><a class="tile" ${index === 0 ? 'id="foreign-target"' : ''} href="https://www.instagram.com/${index === 0 ? 'fixture_foreign/p' : 'p'}/${code}/"><img class="photo" src="${tileImage(200)}" alt="Private fixture marker"></a></div>`,
      )
      .join('');
    let desktopVariant = caseName === 'shared-canonical' ? 'twoAuthors:canonical' : 'carousel';
    let summaryVariant = caseName === summaryCase ? 'delayed' : 'valid';
    let redirectDirectPost = false;
    let redirectDirectRoute = null;
    let directResponse429 = false;
    let ownershipGridStatus = 200;
    let delayDirectTarget = false;
    const desktopFixture = ['split-next', 'shared-canonical'].includes(caseName)
      ? await readFile(join(sourceRoot, '../mac/Tests/Browser/desktop-post.html'), 'utf8')
      : '';
    const historyDestination = historyVariant?.[2] ? queriedPost : post;
    const html = historyVariant
      ? `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${profile}"><title>Owned history profile fixture</title><style>body{margin:0}main{min-height:3800px}header{height:64px}#sentinel{margin-top:1200px;height:150px}#sentinel a{display:block;width:240px;height:64px}dialog{position:fixed;inset:40px;width:400px;height:300px}</style><main><header><a href="${profile}">loading_fixture</a></header><div id="sentinel"></div></main><script>
      window.historyFixture={profileDocument:__PROFILE_DOCUMENT__,persisted:false};
      addEventListener('pageshow',event=>{window.historyFixture.persisted=event.persisted});
      const observer=new IntersectionObserver(entries=>{if(entries.some(entry=>entry.isIntersecting)){
        const anchor=document.createElement('a');anchor.href=${JSON.stringify(historyDestination)};anchor.textContent='Hydrated owned post';anchor.dataset.hydrated='original-grid';
        ${historyVariant[1] ? `anchor.addEventListener('click',event=>{event.preventDefault();history.pushState({fixture:'post'},'',anchor.href);document.querySelector('link[rel="canonical"]').href=anchor.href;const modal=document.createElement('dialog');modal.open=true;modal.innerHTML='<article data-document="spa"><header>loading_fixture</header><ol><li data-slide="${historyVariant[2] ? 2 : 1}">SPA carousel photo</li></ol></article>';document.body.append(modal)});addEventListener('popstate',()=>{if(location.pathname===${JSON.stringify(new URL(profile).pathname)}){document.querySelector('dialog')?.remove();document.querySelector('link[rel="canonical"]').href=${JSON.stringify(profile)}}});` : ''}
        document.getElementById('sentinel').append(anchor);observer.disconnect();
      }});observer.observe(document.getElementById('sentinel'));
      </script>`
      : caseName === 'membership-diagnostics'
        ? `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${profile}"><title>Membership diagnostics fixture</title><style>body{margin:0}main{width:700px}header{height:40px}.row{display:flex;gap:8px}.cell,.tile,.photo{display:block;width:200px;height:200px}.cell{flex:0 0 200px}</style><template id="membership-template"><main><div><header><a href="${profile}">loading_fixture</a><span>PRIVATE_DIAGNOSTIC_CANARY</span></header><div><div role="tablist"><a role="link" aria-selected="true" href="${profile}">Posts</a></div><div role="tabpanel"></div></div><hr><div id="collection"><div data-wrapper="1"><div data-wrapper="2"><div data-wrapper="3"><div data-wrapper="4"><div id="row-grid"><div class="row">${membershipTiles}</div></div></div></div></div></div></div></div></main></template><main id="current-fixture">Preparing membership fixture</main>`
        : caseName === 'scroll'
          ? `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${profile}"><title>Owned scrolling profile fixture</title><style>body{margin:0}main{min-height:3600px}header{height:64px}.spacer{height:740px}#sentinel{height:48px}</style><main><header><a href="${profile}">loading_fixture · 28 posts</a></header><div class="spacer"></div><div id="sentinel">Offscreen hydration sentinel</div><div id="posts"></div></main><script>
        window.fixtureScrolling={frames:0,intersections:0};
        const frame=()=>{window.fixtureScrolling.frames++;if(window.fixtureScrolling.frames<120)requestAnimationFrame(frame)};requestAnimationFrame(frame);
        const observer=new IntersectionObserver(entries=>{if(entries.some(entry=>entry.isIntersecting)){
          window.fixtureScrolling.intersections++;
          const anchor=document.createElement('a');anchor.href=${JSON.stringify(post)};anchor.textContent='Hydrated owned post';
          document.getElementById('posts').append(anchor);observer.disconnect();
        }});observer.observe(document.getElementById('sentinel'));
        </script>`
          : caseName === hiddenViewMinimizedCase
            ? '<!doctype html><meta charset="utf-8"><title>Hidden native view profile fixture</title><main data-fixture="hidden-ready">Fresh profile document</main>'
          : caseName === 'minimized'
            ? `<!doctype html><meta charset="utf-8"><title>Cold minimized profile fixture</title><main><div id="sentinel">Profile hydration sentinel</div><div id="posts"></div></main><script>
        window.fixtureRendering={frames:0,intersections:0};
        const frame=()=>{window.fixtureRendering.frames++;if(window.fixtureRendering.frames<12)requestAnimationFrame(frame)};
        requestAnimationFrame(frame);
        const observer=new IntersectionObserver(entries=>{if(entries.some(entry=>entry.isIntersecting)){
          window.fixtureRendering.intersections++;
          const anchor=document.createElement('a');anchor.href=${JSON.stringify(post)};anchor.textContent='Hydrated owned post';
          document.getElementById('posts').append(anchor);observer.disconnect();
        }});observer.observe(document.getElementById('sentinel'));
        </script>`
            : [
                  'anchor',
                  'carousel-reload',
                  'split-next',
                  'shared-canonical',
                  summaryCase,
                  'settlement',
                ].includes(caseName)
              ? `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${profile}"><title>Owned profile fixture</title><main><header><a href="${profile}">loading_fixture</a></header><p><a href="${caseName === 'carousel-reload' ? queriedPost : post}">Open owned fixture post</a></p></main>`
              : caseName === 'uncommitted'
                ? '<!doctype html><meta charset="utf-8"><title>Isolated profile fixture</title><main style="width:400px;height:200px">Committed profile</main>'
                : `<!doctype html><meta charset="utf-8"><title>Isolated loading fixture</title>
      <script>window.loadingFixture='committed'</script>
      <script src="${blocker}"></script><main>Loaded after the held script</main>`;
    const memoryResponse = async (incoming) => {
      assert.equal(incoming.method, 'GET');
      if (incoming.url === profile) {
        profileRequests++;
        profileRequested.resolve();
        if (caseName === 'direct-worklist')
          return new Response('<!doctype html><main>Ownership document fixture</main>', {
            status: ownershipGridStatus,
            headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
          });
        if (caseName === 'profile-commit') {
          const round = profileCommitRound;
          assert(round);
          round.requested.resolve();
          await round.headers.promise;
          if (round.kind === 'login' || round.kind === 'challenge')
            return Response.redirect(round.kind === 'login' ? loginRoute : challengeRoute, 302);
          return new Response(
            round.kind === 'rate_limited'
              ? '<!doctype html><html><head></head><body></body></html>'
              : `<!doctype html><meta charset="utf-8"><main>Fresh owned profile</main><script>window.loadingFixture='committed'</script>${round.kind === 'healthy' ? `<script src="${blocker}"></script>` : ''}`,
            {
              status: round.kind === 'rate_limited' ? 429 : 200,
              headers: {
                'Content-Type': 'text/html; charset=utf-8',
                'Content-Security-Policy': "default-src 'none'; script-src 'self' 'unsafe-inline'",
                'Cache-Control': 'no-store',
              },
            },
          );
        }
        if (caseName === 'uncommitted') await held.promise;
        return new Response(html.replaceAll('__PROFILE_DOCUMENT__', String(profileRequests)), {
          headers: {
            'Content-Type': 'text/html; charset=utf-8',
            'Content-Security-Policy': `default-src 'none'; script-src 'self' 'unsafe-inline'; ${historyVariant || ['scroll', 'membership-diagnostics'].includes(caseName) ? "style-src 'unsafe-inline'; " : ''}${caseName === 'membership-diagnostics' ? 'img-src data:; ' : ''}connect-src 'none'; frame-src 'none'; object-src 'none'`,
            'Cache-Control': 'no-store',
          },
        });
      }
      if (incoming.url === blocker) {
        if (caseName === 'direct-worklist' && directResource) {
          directResource.requested.resolve();
          await directResource.resume.promise;
          return new Response('window.ownershipFixtureResourceLoaded=true', {
            headers: { 'Content-Type': 'application/javascript', 'Cache-Control': 'no-store' },
          });
        }
        if (caseName === 'profile-commit') {
          const round = profileCommitRound;
          assert(round && round.kind === 'healthy');
          round.resourceRequested.resolve();
          await round.resources.promise;
          return new Response('window.loadingFixtureFinished=true', {
            headers: { 'Content-Type': 'application/javascript', 'Cache-Control': 'no-store' },
          });
        }
        requested.resolve();
        await held.promise;
        return new Response('window.loadingFixtureFinished=true', {
          headers: { 'Content-Type': 'application/javascript', 'Cache-Control': 'no-store' },
        });
      }
      if (
        ['direct-worklist', 'profile-commit'].includes(caseName) &&
        [loginRoute, challengeRoute].includes(incoming.url)
      )
        return new Response(
          incoming.url === loginRoute ? '<input name="username">' : '<main>Review required</main>',
          {
            headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
          },
        );
      if (
        incoming.url === post ||
        incoming.url === queriedPost ||
        ((directCase || caseName === 'http-rate-limit') &&
          incoming.url === nextPost)
      ) {
        postRequests++;
        if (caseName === 'profile-commit')
          return new Response('<!doctype html><html><head></head><body></body></html>', {
            status: 429,
            headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
          });
        if (caseName === 'http-rate-limit')
          return new Response('<!doctype html><html><head></head><body></body></html>', {
            status: incoming.url === nextPost ? 429 : 200,
            statusText: 'PRIVATE_RATE_STATUS_CANARY',
            headers: {
              'Content-Type': 'text/html; charset=utf-8',
              'X-Private-Fixture': 'PRIVATE_RATE_HEADER_CANARY',
              'Retry-After': '90',
              'Content-Security-Policy': "default-src 'none'",
              'Cache-Control': 'no-store',
            },
          });
        if (directCase) {
          if (incoming.url === nextPost && directHold && !directHold.taken) {
            directHold.taken = true;
            directHold.requested.resolve();
            await directHold.resume.promise;
          }
          if (incoming.url === nextPost && redirectDirectRoute)
            return Response.redirect(redirectDirectRoute, 302);
          if (incoming.url === nextPost && redirectDirectPost) return Response.redirect(post, 302);
          if (incoming.url === nextPost && directResponse429)
            return new Response('<!doctype html><html><head></head><body></body></html>', {
              status: 429,
              headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
            });
          if (incoming.url === nextPost && delayDirectTarget) {
            delayDirectTarget = false;
            result.replacementDelayedTargetResponses = 1;
            await new Promise((resolve) => setTimeout(resolve, 150));
          }
          const canonical = incoming.url === nextPost ? nextPost : post;
          return new Response(
            `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${canonical}"><title>Direct post fixture</title><main><article data-document="${postRequests}"><header><a href="${profile}">loading_fixture</a></header><ol><li data-slide="1">First carousel photo</li><li data-slide="2" hidden>Second carousel photo</li></ol><button>Next slide</button></article></main><script>
            document.querySelector('button').addEventListener('click',()=>{
              document.querySelector('[data-slide="1"]').hidden=true;
              document.querySelector('[data-slide="2"]').hidden=false;
              ${canonical === post ? "history.replaceState(history.state,'',location.pathname+'?img_index=2');" : ''}
            });
            </script>${incoming.url === nextPost && directResource
              ? `<script async src="${blocker}"></script>` : ''}`,
            {
              headers: {
                'Content-Type': 'text/html; charset=utf-8',
                'Content-Security-Policy': "default-src 'none'; script-src 'self' 'unsafe-inline'",
                'Cache-Control': 'no-store',
              },
            },
          );
        }
        if (['split-next', 'shared-canonical'].includes(caseName)) {
          const html = desktopFixture
            .replaceAll('__DESKTOP_KIND__', desktopVariant)
            .replaceAll('fixture_owner', 'loading_fixture')
            .replaceAll('FixtureOne', 'LoadingFixtureOne');
          const body = desktopVariant === canonicalSummaryVariant
            ? html.replace('</body>', `${canonicalSummaryMarkup}</body>`)
            : html;
          return new Response(body, {
            headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
          });
        }
        if (caseName === summaryCase)
          return new Response(collaboratorFixture(summaryVariant), {
            headers: {
              'Content-Type': 'text/html; charset=utf-8',
              'Content-Security-Policy': "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src blob:",
              'Cache-Control': 'no-store',
            },
          });
        if (caseName === 'carousel-reload' || historyVariant) {
          const activeSlide = incoming.url === queriedPost ? 2 : 1;
          return new Response(
            `<!doctype html><meta charset="utf-8"><title>Carousel fixture</title><main><article data-document="${postRequests}"><header><a href="${profile}">loading_fixture</a></header><ol><li data-slide="1" ${activeSlide === 1 ? '' : 'hidden'}>First carousel photo</li><li data-slide="2" ${activeSlide === 2 ? '' : 'hidden'}>Second carousel photo</li></ol></article></main>${historyVariant ? '<script>window.historyFixture={profileDocument:null,persisted:false};addEventListener("pageshow",event=>{window.historyFixture.persisted=event.persisted})</script>' : ''}`,
            {
              headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
            },
          );
        }
        return new Response(
          '<!doctype html><meta charset="utf-8"><title>Owned post fixture</title><main><article>Fixture post document</article></main>',
          {
            headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
          },
        );
      }
      throw new Error('unexpected fixture request');
    };
    if (!networkFixture) await isolated.protocol.handle('https', memoryResponse);
    window = new BrowserWindow({
      width: 1320,
      height: minimizedCase ? 900 : 960,
      // The cases need their full size, also on the small screen of a test computer.
      enableLargerThanScreen: true,
      show: false,
      focusable: minimizedCase,
      paintWhenInitiallyHidden: true,
      webPreferences: {
        session: control ?? isolated,
        sandbox: true,
        contextIsolation: true,
        nodeIntegration: false,
        backgroundThrottling: false,
      },
    });
    const patches = [];
    browser = new BrowserHost(window, isolated, (patch) => patches.push(patch));
    contents = browser.contents;
    result.stage = 'navigation';
    browser.setViewport({
      x: 0,
      y: 0,
      width: 1000,
      height: caseName === 'shared-canonical' ? 354 : 720,
      visible: true,
    });
    let focusEvents = 0;
    let hiddenViewObject, hiddenViewContents, hiddenViewBounds, hiddenViewDocument;
    window.on('focus', () => focusEvents++);
    if (minimizedCase) {
      for (const event of [
        'minimize',
        'restore',
        'maximize',
        'unmaximize',
        'hide',
        'show',
        'focus',
        'blur',
        'resize',
      ])
        window.on(event, () => browser.layout());
      result.stage = 'control-load';
      await window.loadURL(controlURL);
      assert.equal(contents.getURL(), '');
      result.stage = 'initial-minimize';
      window.showInactive();
      window.minimize();
      await app.dock?.hide();
      await until(
        () => window.isMinimized() && !window.isFocused(),
        3000,
        'initial native minimization',
      );
      await new Promise((resolve) => setTimeout(resolve, 100));
      if (caseName === hiddenViewMinimizedCase) {
        result.stage = 'route-presentation-hides-native-view';
        hiddenViewObject = browser.view;
        hiddenViewContents = browser.contents;
        hiddenViewBounds = browser.view.getBounds();
        hiddenViewDocument = browser.document;
        assert(hiddenViewBounds.width > 0 && hiddenViewBounds.height > 0);
        assert(window.contentView.children.includes(browser.view));
        assert.equal(browser.view.getVisible(), true);
        assert.equal(browser.setViewport({x:0,y:0,width:1000,height:720,visible:false}), true);
        assert.equal(browser.view.getVisible(), false);
        assert.deepEqual(browser.view.getBounds(), hiddenViewBounds);
        assert.equal(browser.contents, hiddenViewContents);
        assert.equal(browser.contents.getBackgroundThrottling(), false);
        result.hiddenViewRestored=false;
        window.on('restore',()=>{result.hiddenViewRestored=true});
      }
      result.beforeNavigationPresentation = {
        minimized: window.isMinimized(),
        visible: window.isVisible(),
        focused: window.isFocused(),
        anyFocusedWindow: BrowserWindow.getFocusedWindow() !== null,
        focusEvents,
        remoteURLEmpty: contents.getURL() === '',
      };
      assert.equal(result.beforeNavigationPresentation.minimized, true);
      assert.equal(result.beforeNavigationPresentation.focused, false);
      assert.equal(result.beforeNavigationPresentation.anyFocusedWindow, false);
      assert.equal(focusEvents, 0);
    }
    let coldView, coldContents, coldBounds, coldInitialDocument;
    let coldRestored = false;
    if (coldInitialization) {
      result.stage = 'cold-persistent-initial-document';
      result.initialURLEmpty = contents.getURL() === '';
      assert.equal(result.initialURLEmpty, true);
      coldView = browser.view;
      coldContents = contents;
      coldBounds = browser.view.getBounds();
      coldInitialDocument = browser.document;
      assert(coldBounds.width > 0 && coldBounds.height > 0);
      assert(window.contentView.children.includes(coldView));
      assert.equal(contents.getBackgroundThrottling(), false);
      window.on('restore', () => { coldRestored = true; });
      result.coldCommands = [];
      result.localBlankCommitted = false;
      if (caseName === 'cold-persistent-local-blank') {
        await deadline(contents.loadURL('about:blank'), 5000, 'owned local blank commit');
        result.blankAtLoadCompletion = {
          document: browser.document,
          localBlank: contents.getURL() === 'about:blank',
          frameLocalBlank: contents.mainFrame.url === 'about:blank',
          loading: contents.isLoadingMainFrame(),
        };
        await until(() => !contents.isLoadingMainFrame(), 1000, 'local blank native load settlement');
        assert.equal(contents.getURL(), 'about:blank');
        assert.equal(contents.mainFrame.url, 'about:blank');
        assert.equal(contents.isLoadingMainFrame(), false);
        assert.equal(browser.document, coldInitialDocument + 1);
        result.localBlankCommitted = true;
      }
      result.beforeOwnedNavigation = {
        document: browser.document,
        urlEmpty: contents.getURL() === '',
        localBlank: contents.getURL() === 'about:blank',
        profileRequests,
        minimized: window.isMinimized(),
        focused: window.isFocused(),
        focusEvents,
      };
      assert.equal(profileRequests, 0);
      assert.equal(browser.contents, coldContents);
      assert.equal(browser.view, coldView);
      assert.deepEqual(browser.view.getBounds(), coldBounds);
      assert.equal(window.isMinimized(), true);
      assert.equal(window.isFocused(), false);
      assert.equal(focusEvents, 0);
    }
    let id = 0;
    let generation = 1;
    const invoke = (
      op,
      args,
      timeout = 0.75,
      requestGeneration = generation,
      signal = new AbortController().signal,
    ) => {
      if (caseName === 'profile-commit') {
        result.profileCommands ??= [];
        result.profileCommands.push(op);
      }
      if (caseName === 'replacement-direct') {
        result.recoveryCommands ??= [];
        result.recoveryCommands.push({ op, generation: requestGeneration });
      }
      if (coldInitialization) result.coldCommands.push(op);
      return browser.handle(
        requestFrame({
          v: 1,
          type: 'request',
          id: ++id,
          generation: requestGeneration,
          op,
          args,
          timeout,
        }),
        signal,
      );
    };
    const statusScript =
      caseName !== 'committed'
        ? await readFile(join(sourceRoot, '../engine/assets/page_status_script.js'), 'utf8')
        : '';
    if (coldInitialization) {
      browser.beginInvocation();
      assert.equal(await invoke('begin', {profile: 'loading_fixture'}), 'ready');
      result.stage = 'cold-persistent-pre-entry-status';
      const started = performance.now();
      if (caseName === 'cold-persistent-virgin') {
        assert.equal(contents.getURL(), '');
        assert.equal(contents.mainFrame.url, '');
        assert.equal(contents.isLoadingMainFrame(), false);
        await assert.rejects(invoke('evaluate', {script: statusScript}), {code: 'navigation_failed'});
        assert.equal(browser.quarantined, false);
        const original = contents;
        const oldView = browser.view;
        assert.equal(await invoke('replace', {previous_generation: generation}, 2, generation + 1), 'replaced');
        generation++;
        contents = browser.contents;
        assert.notEqual(contents, original);
        assert.notEqual(browser.view, oldView);
        assert.equal(window.contentView.children.includes(oldView), false);
        assert.equal(contents.session, isolated);
        assert.equal(browser.quarantined, false);
        coldView = browser.view;
        coldContents = contents;
        assert.deepEqual(coldView.getBounds(), coldBounds);
        result.preEntryStatus = {code: 'navigation_failed', replacements: 1, quarantined: false};
      } else {
        const status = JSON.parse(await invoke('evaluate', {script: statusScript}));
        assert.equal(typeof status, 'object');
        assert.equal(contents.getURL(), 'about:blank');
        assert.equal(browser.quarantined, false);
        result.preEntryStatus = {code: 'accepted', replacements: 0, quarantined: false};
      }
      result.preEntryStatus.elapsedMs = Math.round(performance.now() - started);
      assert(result.preEntryStatus.elapsedMs < 750);
      result.beforeDirectPost = {
        generation, document: browser.document, urlEmpty: contents.getURL() === '',
        localBlank: contents.getURL() === 'about:blank', profileRequests, postRequests,
      };
      assert.equal(profileRequests, 0);
      assert.equal(postRequests, 0);
    }
    let rendererGone = 0;
    browser.contents.on('render-process-gone', () => rendererGone++);
    browser.contents.on('did-start-navigation', (details) => {
      if (details.isMainFrame)
        result.navigationEvents.push({ event: 'start', requestedProfile: details.url === profile });
    });
    browser.contents.on('did-fail-load', (_event, code, _description, url, main) => {
      if (main)
        result.navigationEvents.push({ event: 'fail', code, requestedProfile: url === profile });
    });
    const committed = deferred();
    browser.contents.on('did-navigate', (_event, url) => {
      result.navigationEvents.push({ event: 'commit', requestedProfile: url === profile });
      if (url === (coldInitialization ? post : profile)) committed.resolve();
    });
    const finished = deferred();
    browser.contents.once('did-finish-load', () => finished.resolve());
    if (!coldInitialization) {
      result.initialURLEmpty = browser.contents.getURL() === '';
      assert.equal(result.initialURLEmpty, true);
    }
    if (!coldInitialization) {
      browser.beginInvocation();
      assert.equal(await invoke('begin', { profile: 'loading_fixture' }), 'ready');
    }
    const navigationStartedAt = Date.now();
    let initialNavigationAcknowledged = false;
    const initialNavigation = invoke(
      'navigate',
      {
        url:
          caseName === 'replacement-direct'
            ? nextPost
            : networkFixture ||
                directCase ||
                ['http-rate-limit', 'profile-commit'].includes(caseName)
              ? post
              : profile,
      },
      caseName === 'uncommitted' || networkFixture || caseName === hiddenViewMinimizedCase ? 5 : 0.75,
    ).then((value) => {
      initialNavigationAcknowledged = true;
      return value;
    });
    if (caseName !== 'uncommitted') assert.equal(await initialNavigation, 'started');
    if (coldInitialization) {
      result.stage = 'cold-persistent-direct-post-commit';
      await deadline(Promise.all([committed.promise, finished.promise]), 5000, 'cold persistent direct post commit');
      result.postAtLoadCompletion = {
        document: browser.document,
        requestedPost: contents.getURL() === post,
        frameRequestedPost: contents.mainFrame.url === post,
        loading: contents.isLoadingMainFrame(),
        httpStatus: browser.response?.status ?? null,
      };
      await until(() => !contents.isLoadingMainFrame(), 1000, 'post native load settlement');
      assert.equal(initialNavigationAcknowledged, true);
      assert.equal(browser.document, result.beforeDirectPost.document + 1);
      assert.equal(contents.getURL(), post);
      assert.equal(contents.mainFrame.url, post);
      assert.equal(contents.isLoadingMainFrame(), false);
      assert.equal(contents.mainFrame.isDestroyed(), false);
      assert.equal(contents.mainFrame.detached, false);
      assert.equal(browser.response?.status, 200);
      assert.equal(browser.contents, coldContents);
      assert.equal(browser.view, coldView);
      assert.deepEqual(browser.view.getBounds(), coldBounds);
      assert(window.contentView.children.includes(coldView));
      result.coldInitialization = {
        acknowledged: true,
        document: browser.document,
        httpStatus: browser.response.status,
        contentsRetained: browser.contents === coldContents,
        viewRetained: browser.view === coldView,
        boundsRetained: true,
        nativeViewVisible: browser.view.getVisible(),
        profileRequests,
        postRequests,
        network: browser.rateLimitObserver?.pending(post) ?? null,
        minimized: window.isMinimized(),
        focused: window.isFocused(),
        anyFocusedWindow: BrowserWindow.getFocusedWindow() !== null,
        focusEvents,
        restored: coldRestored,
      };
      assert.equal(profileRequests, 0);
      assert.equal(postRequests, 1);
      assert.equal(denied, 0);
      assert.equal(result.coldInitialization.network?.requestObserved, true);
      assert.equal(result.coldInitialization.network?.responseObserved, true);
      assert.equal(window.isMinimized(), true);
      assert.equal(window.isFocused(), false);
      assert.equal(focusEvents, 0);
      assert.equal(coldRestored, false);
      assert.equal(await invoke('close', {}), 'closed');
      assert.deepEqual(result.coldCommands, caseName === 'cold-persistent-virgin'
        ? ['begin', 'evaluate', 'replace', 'navigate', 'close']
        : ['begin', 'evaluate', 'navigate', 'close']);
    } else if (membershipNetwork) {
      const probe = await readFile(join(sourceRoot, '../mac/Browser/BrowserProbe.js'), 'utf8');
      const unavailable = 'ownership_document_unavailable';
      const binding = (url, entry = 'membership_check') => ({url, profile:'loading_fixture', entry});
      const read = (url, script, entry) => invoke('evaluate', {script, ownership_document:binding(url, entry)}, 2);
      await until(() => contents.getURL() === post && !contents.isLoadingMainFrame(), 3000, 'membership healthy commit');
      result.membershipBindings = [];
      for (const status of [200,404,410]) {
        const url = status === 200 ? post : `https://www.instagram.com/p/Membership${status}/`;
        if (status !== 200) assert.equal(await invoke('navigate',{url},5),'started');
        await until(() => contents.getURL() === url && !contents.isLoadingMainFrame(),3000,'membership exact document');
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
            assert.match(observed,/^(?:membership_(?:unverified|unavailable|refusal_(?:authentication|ambiguous|busy|not_visible|scope_mismatch|context_changed|missing_main|missing_metadata|missing_exact_marker|generic_error_surface))|login|challenge|restricted)$/);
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
          await check('rate_limit_remains_global','restricted','<h2>Try again later</h2>');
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
        await until(()=>!contents.isLoadingMainFrame(),3000,'membership rejected document');
        assert.equal(await read(url,"window.forbiddenMembershipDecision=true;'unexpected'"),unavailable);
        assert.equal(await invoke('evaluate',{script:'window.forbiddenMembershipDecision===true'}),'false');
        if (status === 429) assert.equal(JSON.parse(await invoke('evaluate',{script:statusScript})).state,'rate_limited');
      }
      const redirect='https://www.instagram.com/p/MembershipLogin/';
      await assert.rejects(invoke('navigate',{url:redirect},5),{code:'post_route_refused'});
      await until(()=>!contents.isLoadingMainFrame(),3000,'membership login redirect');
      assert.equal(JSON.parse(await invoke('evaluate',{script:statusScript})).state,'login');
      assert.equal(await read(redirect,"'unexpected'"),unavailable);
      result.membershipPresentation={minimized:window.isMinimized(),focused:window.isFocused(),focusEvents};
      assert.equal(await invoke('close',{}),'closed');
    } else if (networkRateLimit) {
      result.stage = 'loopback-https-429';
      await until(
        () => contents.getURL() === post && !contents.isLoadingMainFrame(),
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
        focusEvents,
      };
      assert.equal(await invoke('close', {}), 'closed');
    } else if (caseName === 'profile-commit') {
      const freshRound = (kind) => {
        const round = {
          kind,
          requested: deferred(),
          headers: deferred(),
          resourceRequested: deferred(),
          resources: deferred(),
        };
        profileCommitRound = round;
        profileCommitRounds.push(round);
        return round;
      };
      const readStatus = async () => JSON.parse(await invoke('evaluate', { script: statusScript }));
      const presentation = () => ({
        minimized: window.isMinimized(),
        focused: window.isFocused(),
        focusEvents,
      });
      const prior = await readStatus();
      assert.equal(prior.state, 'rate_limited');
      result.retainedRestriction = prior.state;
      const before = profileRequests;
      const round = freshRound('healthy');
      let acknowledged = false;
      const navigating = invoke('navigate', { url: profile }, 5).then((value) => {
        acknowledged = true;
        return value;
      });
      await deadline(round.requested.promise, 2000, 'held profile request');
      await new Promise((resolve) => setTimeout(resolve, 75));
      assert.equal(acknowledged, false);
      assert.equal(contents.getURL(), post);
      await assert.rejects(invoke('evaluate', { script: statusScript }), { code: 'busy' });
      result.profileHeld = { acknowledged, retainedRoute: contents.getURL() === post };
      round.headers.resolve();
      assert.equal(await deadline(navigating, 3000, 'fresh profile commit'), 'started');
      await deadline(round.resourceRequested.promise, 2000, 'held profile subresource');
      const fresh = await readStatus();
      result.profileFresh = {
        state: fresh.state,
        loading: fresh.ready === 'loading',
        routeMatches: fresh.origin + fresh.path === profile,
        nativeLoading: contents.isLoadingMainFrame(),
        requests: profileRequests - before,
      };
      assert.deepEqual(result.profileFresh, {
        state: 'ok',
        loading: true,
        routeMatches: true,
        nativeLoading: true,
        requests: 1,
      });
      round.resources.resolve();
      await until(() => !contents.isLoadingMainFrame(), 2000, 'profile subresource completion');
      result.profileRedirects = [];
      for (const kind of ['rate_limited', 'login', 'challenge']) {
        const response = freshRound(kind);
        const navigation = invoke('navigate', { url: profile }, 5);
        await deadline(response.requested.promise, 2000, 'fresh restricted profile request');
        response.headers.resolve();
        assert.equal(
          await deadline(navigation, 3000, 'fresh restricted document commit'),
          'started',
        );
        await until(() => !contents.isLoadingMainFrame(), 2000, 'restricted document completion');
        const observed = await readStatus();
        assert.equal(observed.state, kind);
        result.profileRedirects.push({ expected: kind, state: observed.state });
      }
      result.profileFailures = [];
      for (const kind of ['timeout', 'cancelled', 'stale_context']) {
        const response = freshRound('empty');
        const signal = new AbortController();
        const navigation = invoke(
          'navigate',
          { url: profile },
          0.35,
          generation,
          signal.signal,
        ).then(
          (value) => ({ accepted: true, value }),
          (error) => ({ accepted: false, code: error.code }),
        );
        await deadline(response.requested.promise, 2000, 'uncommitted refusal request');
        // Cancelled so early, a page of Windows may have no program that tells its end.
        if (kind === 'cancelled') {
          result.neverBegan = contents.getOSProcessId() === 0 ? 1 : 0;
          signal.abort();
        }
        if (kind === 'stale_context') {
          browser.invocation++;
          response.headers.resolve();
        }
        const outcome = await deadline(navigation, 4000, 'uncommitted refusal');
        assert.equal(outcome.accepted, false);
        assert.equal(outcome.code, kind === 'cancelled' ? 'cancelled' : 'timeout');
        result.profileFailures.push({ kind, code: outcome.code });
        response.headers.resolve();
        if (kind !== 'stale_context') {
          const previous = generation++;
          assert.equal(await invoke('replace', { previous_generation: previous }), 'replaced');
          contents = browser.contents;
          contents.on('render-process-gone', () => rendererGone++);
        }
      }
      result.profilePresentation = presentation();
      assert.equal(postRequests, 1);
      result.profileCommitRequests = profileRequests;
      assert.equal(await invoke('close', {}), 'closed');
    } else if (caseName === 'http-rate-limit') {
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
        () => contents.getURL() === post && !contents.isLoadingMainFrame(),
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
      result.stage = 'empty-http429-status';
      assert.equal(await invoke('navigate', { url: nextPost }), 'started');
      await until(
        () => contents.getURL() === nextPost && !contents.isLoadingMainFrame(),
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
      assert.equal(postRequests, 2);
      assert.equal(await invoke('navigate', { url: nextPost }), 'started');
      assert.equal(await invoke('close', {}), 'closed');
      assert.deepEqual(browser.rateLimitResponse(), { source: 'unknown' });
      assert.equal(postRequests, 3);
      await browser.endInvocation();
      assert.equal(browser.rateLimitResponse(), null);
      result.ratePresentation = {
        minimized: window.isMinimized(),
        focused: window.isFocused(),
        focusEvents,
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
    } else if (caseName === 'direct-worklist') {
      result.stage = 'direct-prior-post';
      const ownershipDocument = (url, entry = 'direct', selected = 'loading_fixture') => ({
        url,
        entry,
        profile: selected,
      });
      const ownershipUnavailable = 'ownership_document_unavailable';
      const readOwnership = (binding, script = "'closed_fixture_result'", signal) =>
        invoke('evaluate', { script, ownership_document: binding }, 0.75, generation, signal);
      await until(
        () => contents.getURL() === post && !contents.isLoadingMainFrame(),
        3000,
        'direct prior post commit',
      );
      const originalContents = contents;
      const originalBounds = browser.view.getBounds();
      const carouselState = `(()=>({document:Number(document.querySelector('article').dataset.document),activeSlides:Array.from(document.querySelectorAll('[data-slide]')).filter(el=>!el.hidden&&el.getClientRects().length>0).map(el=>Number(el.dataset.slide)),query:location.search,y:scrollY,width:innerWidth,height:innerHeight}))()`;
      const observe = async () => JSON.parse(await invoke('evaluate', { script: carouselState }));
      const advance = () =>
        invoke('evaluate', {
          script: "document.querySelector('button').click();'clicked'",
        });
      assert.equal(await advance(), 'clicked');
      result.directPrior = await observe();
      assert.equal(result.directPrior.query, '?img_index=2');
      assert.deepEqual(result.directPrior.activeSlides, [2]);
      result.stage = 'direct-minimized-resize';
      window.setSize(1100, 780);
      browser.layout();
      assert.deepEqual(browser.view.getBounds(), originalBounds);
      assert(originalBounds.width > 0 && originalBounds.height > 0);

      result.directEntryRequests = [];
      const navigateNext = async () => {
        const before = postRequests;
        assert.equal(await invoke('navigate', { url: nextPost }), 'started');
        assert.equal(contents.getURL(), nextPost);
        await until(() => !contents.isLoadingMainFrame(), 2000, 'direct post fixture settled');
        const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
        assert.equal(status.origin + status.path, nextPost);
        assert.notEqual(status.ready, 'loading');
        assert.equal(status.hasArticle, true);
        result.directEntryRequests.push(postRequests - before);
        assert.equal(postRequests - before, 1);
        return observe();
      };
      result.stage = 'direct-next-post';
      result.directNext = await navigateNext();
      result.stage = 'ownership-document-direct';
      assert.equal(await readOwnership(ownershipDocument(nextPost)), 'closed_fixture_result');
      assert.equal(
        await readOwnership(ownershipDocument(nextPost, 'direct', 'foreign_fixture'),
          "window.refusedOwnershipRead=true;'unexpected'"),
        ownershipUnavailable,
      );
      assert.equal(await invoke('evaluate', { script: 'window.refusedOwnershipRead===true' }), 'false');
      for (const binding of [
        ownershipDocument(`${nextPost}?img_index=2`),
        ownershipDocument(nextPost, 'other'),
        { ...ownershipDocument(nextPost), diagnostic: true },
      ]) assert.throws(() => readOwnership(binding), { code: 'protocol' });
      const ownershipAbort = new AbortController();
      ownershipAbort.abort();
      await assert.rejects(readOwnership(ownershipDocument(nextPost), "'unexpected'", ownershipAbort.signal), {
        code: 'cancelled',
      });
      assert.equal(await readOwnership(ownershipDocument(nextPost), `new Promise(resolve=>{
        history.pushState({},'',${JSON.stringify(post)});
        history.pushState({},'',${JSON.stringify(nextPost)});
        setTimeout(()=>resolve('unexpected'),100);
      })`), ownershipUnavailable, 'same-document departure and return invalidate the current read');
      assert.equal(result.directNext.query, '');
      assert.deepEqual(result.directNext.activeSlides, [1]);
      assert(result.directNext.document > result.directPrior.document);
      assert.equal(await advance(), 'clicked');
      const retained = await observe();
      assert.equal(retained.query, '');
      assert.deepEqual(retained.activeSlides, [2]);
      result.stage = 'direct-retained-carousel-reset';
      result.directReset = await navigateNext();
      assert(result.directReset.document > retained.document);
      assert.equal(result.directReset.query, '');
      assert.deepEqual(result.directReset.activeSlides, [1]);

      result.stage = 'direct-fresh-ack-waits-for-commit';
      directHold = { requested: deferred(), resume: deferred(), taken: false };
      let delayedSettled = false;
      const beforeDelayed = postRequests;
      const delayed = invoke('navigate', { url: nextPost }, 3).finally(() => {
        delayedSettled = true;
      });
      await deadline(directHold.requested.promise, 1000, 'held direct response requested');
      contents.emit('did-finish-load');
      await new Promise((resolve) => setTimeout(resolve, 25));
      assert.equal(
        delayedSettled,
        false,
        'old-document finish cannot acknowledge fresh navigation',
      );
      await assert.rejects(readOwnership(ownershipDocument(nextPost)), { code: 'busy' });
      directHold.resume.resolve();
      assert.equal(await delayed, 'started');
      directHold = null;
      await until(() => !contents.isLoadingMainFrame(), 2000, 'delayed direct fixture settled');
      const afterDelayed = await observe();
      assert(afterDelayed.document > result.directReset.document);
      assert.deepEqual(afterDelayed.activeSlides, [1]);
      assert.equal(postRequests - beforeDelayed, 1);
      result.directDelayedOldFinishRefused = true;

      result.stage = 'direct-fresh-commit-before-subresource';
      directResource = { requested: deferred(), resume: deferred() };
      const beforeHeldResource = postRequests;
      const navigationWithResource = invoke('navigate', { url: nextPost }, 3);
      await deadline(directResource.requested.promise, 1500, 'post subresource request');
      assert.equal(
        await deadline(navigationWithResource, 1500, 'post ACK before subresource release'),
        'started',
      );
      await until(
        async () => {
          const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
          return status.ready === 'interactive' &&
            status.origin + status.path === nextPost && status.hasArticle;
        },
        1500,
        'interactive post with pending subresource',
      );
      assert.equal(contents.isLoadingMainFrame(), true);
      assert.equal(await readOwnership(ownershipDocument(nextPost)), 'closed_fixture_result');
      assert.equal(await invoke('evaluate', {
        script: 'window.ownershipFixtureResourceLoaded===true',
      }), 'false');
      assert.equal(postRequests - beforeHeldResource, 1);
      directResource.resume.resolve();
      await until(() => !contents.isLoadingMainFrame(), 2000, 'post subresource completion');
      directResource = null;
      const afterHeldResource = await observe();
      assert(afterHeldResource.document > afterDelayed.document);
      assert.deepEqual(afterHeldResource.activeSlides, [1]);
      result.directInteractiveOwnership = true;

      result.stage = 'direct-stale-generation-refusal';
      const beforeRefusal = postRequests;
      await assert.rejects(invoke('navigate', { url: nextPost }, 0.75, generation + 1), {
        code: 'stale_session',
      });
      assert.equal(postRequests, beforeRefusal);
      assert.deepEqual(await observe(), afterHeldResource);
      result.directStaleRefused = true;

      result.stage = 'direct-wrong-final-route';
      redirectDirectPost = true;
      await assert.rejects(invoke('navigate', { url: nextPost }), { code: 'post_route_refused' });
      assert.equal(contents.getURL(), post);
      assert.equal(browser.quarantined, false);
      const wrongStatus = JSON.parse(await invoke('evaluate', { script: statusScript }));
      result.directWrongRouteMatches = wrongStatus.origin + wrongStatus.path === nextPost;
      assert.equal(result.directWrongRouteMatches, false);
      result.directProfileRequests = profileRequests;
      result.directSameContents =
        contents === originalContents && browser.contents === originalContents;
      result.directGeneration = generation;
      result.directBounds = browser.view.getBounds();
      result.directPresentation = {
        minimized: window.isMinimized(),
        focused: window.isFocused(),
        focusEvents,
      };
      assert.equal(profileRequests, 0);
      assert(result.navigationEvents.every((event) => !event.requestedProfile));
      assert.equal(result.directSameContents, true);
      assert.equal(generation, 1);
      assert.deepEqual(result.directBounds, originalBounds);
      for (const facts of [result.directPrior, result.directNext, result.directReset]) {
        assert.equal(facts.y, 0);
        assert.equal(facts.width, originalBounds.width);
        assert.equal(facts.height, originalBounds.height);
      }
      assert.deepEqual(result.directPresentation, {
        minimized: true,
        focused: false,
        focusEvents: 0,
      });

      result.stage = 'direct-redirect-status-classification';
      redirectDirectPost = false;
      result.directRedirectStates = [];
      for (const [route, state] of [
        [loginRoute, 'login'],
        [challengeRoute, 'challenge'],
      ]) {
        redirectDirectRoute = route;
        await assert.rejects(invoke('navigate', { url: nextPost }), { code: 'post_route_refused' });
        const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
        assert.equal(contents.getURL(), route);
        assert.equal(status.state, state);
        assert.equal(await readOwnership(ownershipDocument(nextPost)), ownershipUnavailable);
        assert.equal(browser.quarantined, false);
        result.directRedirectStates.push(state);
      }
      redirectDirectRoute = null;
      result.stage = 'direct-completed-rate-limit';
      directResponse429 = true;
      const beforeRateLimit = postRequests;
      assert.equal(await invoke('navigate', { url: nextPost }), 'started');
      await until(() => !contents.isLoadingMainFrame(), 2000, 'HTTP429 fixture settled');
      const limited = JSON.parse(await invoke('evaluate', { script: statusScript }));
      assert.equal(limited.state, 'rate_limited');
      assert.equal(limited.reason, 'rate_limit_response');
      assert.equal(postRequests - beforeRateLimit, 1);
      result.directRateLimit = limited.state;
      assert.equal(await readOwnership(ownershipDocument(nextPost)), ownershipUnavailable);
      directResponse429 = false;

      result.stage = 'ownership-document-profile-grid';
      ownershipGridStatus = 403;
      assert.equal(await invoke('navigate', { url: profile }), 'started');
      await until(() => !contents.isLoadingMainFrame(), 2000, 'ownership profile failure settled');
      assert.equal(await invoke('evaluate', { script: "document.querySelector('main')!==null" }), 'true');
      assert.equal(await readOwnership(ownershipDocument(profile, 'profile_grid')), ownershipUnavailable);
      assert.throws(() => readOwnership(ownershipDocument(nextPost, 'profile_grid')), { code: 'protocol' });
      assert.throws(() => readOwnership(ownershipDocument(profile, 'profile_grid', 'foreign_fixture')), { code: 'protocol' });
      ownershipGridStatus = 200;

      result.stage = 'ownership-document-profile-link';
      assert.equal(await invoke('navigate', { url: profile }), 'started');
      await until(() => !contents.isLoadingMainFrame(), 2000, 'ownership profile ready');
      assert.equal(await readOwnership(ownershipDocument(profile, 'profile_grid')), 'closed_fixture_result');
      const beforeProfileLink = postRequests;
      assert.equal(await invoke('evaluate', {
        script: `history.pushState({},'',${JSON.stringify(nextPost)});'moved'`,
      }), 'moved');
      assert.equal(await readOwnership(ownershipDocument(nextPost)), ownershipUnavailable);
      assert.equal(await readOwnership(ownershipDocument(nextPost, 'profile_link')), 'closed_fixture_result');
      assert.equal(postRequests, beforeProfileLink);
      assert.equal(profileRequests, 2);
      result.ownershipDocument = true;

      result.stage = 'direct-cancelled-unknown-ack';
      directHold = { requested: deferred(), resume: deferred(), taken: false };
      const abort = new AbortController();
      const cancelled = invoke('navigate', { url: nextPost }, 3, generation, abort.signal);
      await deadline(directHold.requested.promise, 1000, 'cancelled direct request dispatched');
      assert.throws(() => browser.beginInvocation(), { code: 'busy' });
      const beforeBusy = postRequests;
      await assert.rejects(invoke('navigate', { url: post }), { code: 'busy' });
      assert.equal(postRequests, beforeBusy);
      abort.abort();
      await assert.rejects(cancelled, { code: 'cancelled' });
      directHold.resume.resolve();
      directHold = null;
      result.directCancelledRefused = true;

      result.stage = 'direct-old-view-events-and-timeout';
      const retiredContents = contents;
      assert.equal(
        await invoke('replace', { previous_generation: generation }, 0.75, generation + 1),
        'replaced',
      );
      generation++;
      contents = browser.contents;
      contents.on('render-process-gone', () => rendererGone++);
      assert.equal(await readOwnership(ownershipDocument(nextPost)), ownershipUnavailable);
      directHold = { requested: deferred(), resume: deferred(), taken: false };
      let timedSettled = false;
      const timed = invoke('navigate', { url: nextPost }, 0.15).finally(() => {
        timedSettled = true;
      });
      await deadline(directHold.requested.promise, 1000, 'timed direct request dispatched');
      retiredContents.emit('did-navigate', {}, nextPost, 200);
      retiredContents.emit('did-finish-load');
      await new Promise((resolve) => setTimeout(resolve, 25));
      assert.equal(timedSettled, false, 'retired-view events cannot acknowledge current request');
      await assert.rejects(timed, { code: 'timeout' });
      directHold.resume.resolve();
      directHold = null;
      result.directOldViewEventsRefused = true;
      result.directTimeoutRefused = true;
    } else if (caseName === 'replacement-direct') {
      result.stage = 'replacement-direct-initial-target';
      await until(
        () => contents.getURL() === nextPost && !contents.isLoadingMainFrame(),
        3000,
        'initial exact target commit',
      );
      const oldContents = contents;
      result.stage = 'replacement-direct-read-timeout';
      await assert.rejects(invoke('evaluate', { script: 'new Promise(()=>{})' }, 0.1), {
        code: 'timeout',
      });
      assert.equal(browser.quarantined, false);
      assert.equal(rendererGone, 1);
      result.stage = 'replacement-direct-guarded-replace';
      assert.equal(await invoke('replace', { previous_generation: 1 }, 0.75, 2), 'replaced');
      generation = 2;
      contents = browser.contents;
      contents.on('render-process-gone', () => rendererGone++);
      result.replacementInitiallyUnloaded = contents.getURL() === '';
      assert.equal(result.replacementInitiallyUnloaded, true);
      result.replacementDirectBounds = browser.view.getBounds();
      assert(result.replacementDirectBounds.width > 0 && result.replacementDirectBounds.height > 0);
      const afterReplacement = result.recoveryCommands.length;

      // A new view has no loaded document. Its first engine request must load
      // the same exact target; evaluating status here can never establish readiness.
      result.stage = 'replacement-direct-first-load';
      let targetCommitted = false;
      contents.once('did-navigate', (_event, url) => {
        if (url === nextPost) targetCommitted = true;
      });
      result.replacementDirectReadiness = { firstLoad: [] };
      const ready = async (phase) => {
        const expires = performance.now() + 3000;
        let stable = 0;
        while (stable < 2) {
          const remaining = (expires - performance.now()) / 1000;
          assert(remaining >= 0.1, 'replacement readiness absolute deadline expired');
          if (phase === 'firstLoad' && result.replacementDirectReadiness.firstLoad.length === 0) {
            result.replacementFirstRead = {
              beforeCommit: !targetCommitted,
            };
          }
          const status = JSON.parse(
            await invoke('evaluate', { script: statusScript }, Math.min(0.75, remaining)),
          );
          const sample = {
            routeMatches: status.origin + status.path === nextPost,
            loading: status.ready === 'loading',
            hasMain: status.hasMain,
            hasArticle: status.hasArticle,
          };
          result.replacementDirectReadiness[phase].push(sample);
          stable =
            sample.routeMatches && !sample.loading && (sample.hasMain || sample.hasArticle)
              ? stable + 1
              : 0;
          if (stable < 2) await new Promise((resolve) => setTimeout(resolve, 25));
        }
      };
      delayDirectTarget = true;
      assert.equal(await invoke('navigate', { url: nextPost }), 'started');
      // Canonical-post ACK now binds the fresh document; the first status read
      // therefore follows its commit, without a second canonical request.
      await ready('firstLoad');
      assert.equal(result.replacementFirstRead.beforeCommit, false);
      assert.equal(result.replacementDelayedTargetResponses, 1);
      result.replacementDirectState = JSON.parse(
        await invoke('evaluate', {
          script: `(()=>({document:Number(document.querySelector('article').dataset.document),activeSlides:Array.from(document.querySelectorAll('[data-slide]')).filter(el=>!el.hidden&&el.getClientRects().length>0).map(el=>Number(el.dataset.slide)),query:location.search,fixtureOwnerMatches:document.querySelector('article>header>a')?.href===${JSON.stringify(profile)},canonicalMatches:document.querySelector('link[rel="canonical"]')?.href===${JSON.stringify(nextPost)},width:innerWidth,height:innerHeight,y:scrollY}))()`,
        }),
      );
      result.replacementDirectCommands = result.recoveryCommands.slice(afterReplacement);
      const commands = result.replacementDirectCommands;
      assert.equal(commands[0].op, 'navigate');
      assert(commands.slice(1).every((command) => command.op === 'evaluate'));
      assert.equal(commands.filter((command) => command.op === 'navigate').length, 1);
      assert.equal(commands.filter((command) => command.op === 'reload').length, 0);
      assert(commands.every((command) => command.generation === 2));
      const state = result.replacementDirectState;
      assert.equal(state.document, 2);
      assert.deepEqual(state.activeSlides, [1]);
      assert.equal(state.query, '');
      assert.equal(state.fixtureOwnerMatches, true);
      assert.equal(state.canonicalMatches, true);
      assert.equal(state.width, result.replacementDirectBounds.width);
      assert.equal(state.height, result.replacementDirectBounds.height);
      assert.equal(state.y, 0);
      assert.equal(profileRequests, 0);
      result.replacementDirectProfileRequests = profileRequests;
      await until(() => oldContents.isDestroyed(), 1000, 'old target contents destruction');
      result.replacementOldContentsDestroyed = oldContents.isDestroyed();
      result.replacementDirectPresentation = {
        minimized: window.isMinimized(),
        focused: window.isFocused(),
        focusEvents,
      };
      assert.deepEqual(result.replacementDirectPresentation, {
        minimized: true,
        focused: false,
        focusEvents: 0,
      });
    } else if (caseName === 'settlement') {
      result.stage = 'settlement-first-profile';
      await deadline(
        Promise.all([committed.promise, finished.promise]),
        5000,
        'settlement profile commit',
      );
      const oldContents = contents;
      result.stage = 'settlement-timed-out-read';
      try {
        await invoke('evaluate', { script: 'new Promise(()=>{})' }, 0.1);
        assert.fail('the deliberately unacknowledged read must time out');
      } catch (error) {
        result.readFault = error.code;
        assert.equal(error.code, 'timeout');
      }
      result.settledQuarantine = browser.quarantined;
      assert.equal(
        result.settledQuarantine,
        false,
        'renderer termination must settle the original quarantine',
      );
      result.rendererGoneBeforeDeadRead = rendererGone;
      assert.equal(rendererGone, 1);
      result.stage = 'settlement-dead-frame-refusal';
      try {
        await invoke('evaluate', { script: "'must_not_execute'" }, 0.5);
        assert.fail('the terminated frame must refuse execution');
      } catch (error) {
        result.deadReadFault = error.code;
        assert.equal(error.code, 'navigation_failed');
      }
      assert.equal(rendererGone, 1, 'a known dead frame must not trigger another renderer crash');
      assert.equal(browser.quarantined, false);
      result.stage = 'settlement-guarded-replace';
      assert.equal(await invoke('replace', { previous_generation: 1 }, 0.75, 2), 'replaced');
      generation = 2;
      contents = browser.contents;
      contents.on('render-process-gone', () => rendererGone++);
      result.replacementViewBounds = browser.view.getBounds();
      result.oldContentsDestroyedImmediately = oldContents.isDestroyed();
      await until(() => oldContents.isDestroyed(), 1000, 'terminated old contents destruction');
      result.oldContentsDestroyed = oldContents.isDestroyed();
      assert.equal(result.oldContentsDestroyed, true);
      const profileCommitted = deferred(),
        profileFinished = deferred();
      contents.once('did-navigate', (_event, url) => {
        if (url === profile) profileCommitted.resolve();
      });
      contents.once('did-finish-load', () => profileFinished.resolve());
      assert.equal(await invoke('navigate', { url: profile }), 'started');
      await deadline(
        Promise.all([profileCommitted.promise, profileFinished.promise]),
        5000,
        'replacement profile commit',
      );
      result.stage = 'settlement-fresh-profile-readiness';
      result.replacementViewport = JSON.parse(
        await invoke('evaluate', {
          script: 'JSON.stringify({width:innerWidth,height:innerHeight})',
        }),
      );
      result.replacementReadiness = [];
      for (let index = 0; index < 2; index++) {
        const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
        result.replacementReadiness.push({
          exactProfile: status.origin + status.path === profile,
          ready: status.ready !== 'loading',
          hasMain: status.hasMain,
        });
      }
      assert(
        result.replacementReadiness.every(
          (facts) => facts.exactProfile && facts.ready && facts.hasMain,
        ),
      );
      const [template, routeGuard, membership] = await Promise.all([
        readFile(
          join(sourceRoot, '../engine/assets/profile_post_anchor_script_template.js'),
          'utf8',
        ),
        readFile(join(sourceRoot, '../engine/assets/profile_route_guard_helper.js'), 'utf8'),
        readFile(
          join(sourceRoot, '../engine/assets/profile_post_membership_helper.js'),
          'utf8',
        ),
      ]);
      const anchorScript = (click) =>
        template
          .replaceAll('__PROFILE__', JSON.stringify('loading_fixture'))
          .replaceAll('__SHORTCODE__', JSON.stringify('LoadingFixtureOne'))
          .replaceAll('__PROFILE_ROUTE_GUARD_HELPER__', routeGuard)
          .replaceAll('__PROFILE_POST_MEMBERSHIP_HELPER__', membership)
          .replaceAll('__SHOULD_CLICK__', String(click));
      result.stage = 'settlement-fresh-owned-anchor';
      assert.equal(await invoke('evaluate', { script: anchorScript(false) }), 'found');
      result.anchorAcknowledgement = await invoke('evaluate', { script: anchorScript(true) });
      assert.equal(result.anchorAcknowledgement, 'clicked');
      await until(
        () => contents.getURL() === post && !contents.isLoadingMainFrame(),
        3000,
        'replacement owned anchor navigation',
      );
      const final = JSON.parse(await invoke('evaluate', { script: statusScript }));
      result.replacementPost = {
        exactPost: final.origin + final.path === post,
        ready: final.ready !== 'loading',
        hasArticle: final.hasArticle,
      };
      assert.deepEqual(result.replacementPost, { exactPost: true, ready: true, hasArticle: true });
      result.settlementPresentation = {
        minimized: window.isMinimized(),
        focused: window.isFocused(),
        focusEvents,
      };
      assert.deepEqual(result.settlementPresentation, {
        minimized: true,
        focused: false,
        focusEvents: 0,
      });
    } else if (historyVariant) {
      result.stage = 'history-profile-commit';
      await deadline(
        Promise.all([committed.promise, finished.promise]),
        5000,
        'history profile commit',
      );
      const [template, routeGuard, membership, historyTemplate] = await Promise.all([
        readFile(
          join(sourceRoot, '../engine/assets/profile_post_anchor_script_template.js'),
          'utf8',
        ),
        readFile(join(sourceRoot, '../engine/assets/profile_route_guard_helper.js'), 'utf8'),
        readFile(
          join(sourceRoot, '../engine/assets/profile_post_membership_helper.js'),
          'utf8',
        ),
        readFile(
          join(sourceRoot, '../engine/assets/profile_history_back_script_template.js'),
          'utf8',
        ),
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
        const entries = contents.navigationHistory.getAllEntries();
        return {
          ...page,
          count: entries.length,
          index: contents.navigationHistory.getActiveIndex(),
          entries: entries.map((entry) => category(entry.url)),
          profileRequests,
          postRequests,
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
        () => contents.getURL() === historyDestination && !contents.isLoadingMainFrame(),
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
          contents.navigationHistory.getActiveIndex() < previousIndex &&
          !contents.isLoadingMainFrame(),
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
        focusEvents,
      };
      assert.deepEqual(result.historyPresentation, {
        minimized: true,
        focused: false,
        focusEvents: 0,
      });
    } else if (caseName === 'membership-diagnostics') {
      result.stage = 'membership-profile-commit';
      await deadline(
        Promise.all([committed.promise, finished.promise]),
        5000,
        'membership profile commit',
      );
      const [helper, gridTemplate] = await Promise.all([
        readFile(
          join(sourceRoot, '../engine/assets/profile_post_membership_helper.js'),
          'utf8',
        ),
        readFile(
          join(sourceRoot, '../engine/assets/profile_grid_script_template.js'),
          'utf8',
        ),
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
    } else if (caseName === 'scroll') {
      result.stage = 'scroll-profile-commit';
      await deadline(
        Promise.all([committed.promise, finished.promise]),
        5000,
        'scroll profile commit',
      );
      const [template, routeGuard] = await Promise.all([
        readFile(
          join(sourceRoot, '../engine/assets/profile_scroll_script_template.js'),
          'utf8',
        ),
        readFile(join(sourceRoot, '../engine/assets/profile_route_guard_helper.js'), 'utf8'),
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
          focusEvents,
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
    } else if (caseName === hiddenViewMinimizedCase) {
      result.stage = 'hidden-native-view-fresh-profile';
      await deadline(Promise.all([committed.promise,finished.promise]),5000,'hidden native view fresh profile commit');
      assert.equal(initialNavigationAcknowledged,true);
      assert(browser.document > hiddenViewDocument);
      assert.equal(browser.response?.status,200);
      assert.equal(browser.contents,hiddenViewContents);
      assert.equal(browser.view,hiddenViewObject);
      assert(window.contentView.children.includes(browser.view));
      assert.equal(browser.view.getVisible(),false);
      assert.deepEqual(browser.view.getBounds(),hiddenViewBounds);
      const presentation=()=>({minimized:window.isMinimized(),focused:window.isFocused(),anyFocusedWindow:BrowserWindow.getFocusedWindow()!==null,focusEvents});
      result.hiddenViewPresentation=[presentation()];
      result.hiddenViewReadiness=[];
      for(let index=0;index<2;index++) {
        const status=JSON.parse(await invoke('evaluate',{script:statusScript}));
        result.hiddenViewReadiness.push({route_matches:status.origin+status.path===profile,document_loading:status.ready==='loading',has_main:status.hasMain});
      }
      assert(result.hiddenViewReadiness.every(status=>status.route_matches&&!status.document_loading&&status.has_main));
      const committedDocument=browser.document;
      result.stage='route-presentation-shows-retained-native-view';
      const accepted=browser.setViewport({x:0,y:0,width:1000,height:Math.min(720,room().height),visible:true});
      result.shownView={accepted,visible:browser.view.getVisible(),bounds:browser.view.getBounds(),expected:hiddenViewBounds,content:window.getContentBounds()};
      assert.equal(accepted,true);
      assert.equal(browser.view.getVisible(),true);
      assert.deepEqual(browser.view.getBounds(),hiddenViewBounds);
      assert.equal(browser.contents,hiddenViewContents);
      assert.equal(browser.view,hiddenViewObject);
      assert(window.contentView.children.includes(browser.view));
      assert.equal(browser.document,committedDocument);
      assert.equal(browser.contents.getURL(),profile);
      assert.equal(await invoke('evaluate',{script:"document.querySelector('main')?.dataset.fixture==='hidden-ready'"}),'true');
      result.hiddenViewPresentation.push(presentation());
      for(const current of result.hiddenViewPresentation)
        assert.deepEqual(current,{minimized:true,focused:false,anyFocusedWindow:false,focusEvents:0});
      assert.equal(result.hiddenViewRestored,false);
      result.hiddenView={acknowledged:true,document_changed:true,contents_retained:true,view_retained:true,bounds_retained:true,view_shown:true,profile_requests:profileRequests,post_requests:postRequests};
      assert.equal(profileRequests,1);
      assert.equal(postRequests,0);
      assert.equal(await invoke('close',{}),'closed');
    } else if (caseName === 'minimized') {
      result.stage = 'first-minimized-profile';
      await deadline(
        Promise.all([committed.promise, finished.promise]),
        5000,
        'first minimized profile commit',
      );
      result.profileReadiness = [];
      for (let index = 0; index < 2; index++) {
        const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
        result.profileReadiness.push({
          route_matches: status.origin + status.path === profile,
          document_loading: status.ready === 'loading',
          has_main: status.hasMain,
        });
      }
      assert(
        result.profileReadiness.every(
          (status) => status.route_matches && !status.document_loading && status.has_main,
        ),
      );
      result.stage = 'minimized-hydration';
      const renderingScript = `(()=>({frames:window.fixtureRendering.frames,intersections:window.fixtureRendering.intersections,hydrated:document.querySelectorAll('#posts a[href="${post}"]').length,visibility:document.visibilityState}))()`;
      await until(
        async () => {
          result.rendering = JSON.parse(await invoke('evaluate', { script: renderingScript }));
          return (
            result.rendering.frames >= 2 &&
            result.rendering.intersections >= 1 &&
            result.rendering.hydrated === 1
          );
        },
        5000,
        'genuine minimized animation and hydration',
      );
      result.afterNavigationPresentation = {
        minimized: window.isMinimized(),
        visible: window.isVisible(),
        focused: window.isFocused(),
        anyFocusedWindow: BrowserWindow.getFocusedWindow() !== null,
        focusEvents,
      };
      assert.equal(result.afterNavigationPresentation.minimized, true);
      assert.equal(result.afterNavigationPresentation.focused, false);
      assert.equal(result.afterNavigationPresentation.anyFocusedWindow, false);
      assert.equal(focusEvents, 0);
    } else if (['anchor', 'carousel-reload', 'split-next', 'shared-canonical', summaryCase].includes(caseName)) {
      await deadline(Promise.all([committed.promise, finished.promise]), 5000, 'profile commit');
      const [template, routeGuard, membership] = await Promise.all([
        readFile(
          join(sourceRoot, '../engine/assets/profile_post_anchor_script_template.js'),
          'utf8',
        ),
        readFile(join(sourceRoot, '../engine/assets/profile_route_guard_helper.js'), 'utf8'),
        readFile(
          join(sourceRoot, '../engine/assets/profile_post_membership_helper.js'),
          'utf8',
        ),
      ]);
      // Assemble the exact Rust scripts::anchor template with its maintained
      // ownership/membership helpers; preserve native DOM click and hit testing.
      const anchorScript = (click) =>
        template
          .replaceAll('__PROFILE__', JSON.stringify('loading_fixture'))
          .replaceAll('__SHORTCODE__', JSON.stringify('LoadingFixtureOne'))
          .replaceAll('__PROFILE_ROUTE_GUARD_HELPER__', routeGuard)
          .replaceAll('__PROFILE_POST_MEMBERSHIP_HELPER__', membership)
          .replaceAll('__SHOULD_CLICK__', String(click));
      if (caseName === 'split-next')
        browser.setViewport({ x: 0, y: 0, width: 1000, height: 234, visible: true });
      if (caseName === 'shared-canonical')
        browser.setViewport({ x: 0, y: 0, width: 1000, height: 354, visible: true });
      result.stage = 'anchor-read';
      result.anchorRead = await invoke('evaluate', { script: anchorScript(false) });
      assert.equal(result.anchorRead, 'found');
      if (caseName === summaryCase) {
        result.stage = 'summary-collaborators-minimized-viewport';
        const retainedView = browser.view;
        const retainedBounds = retainedView.getBounds();
        const nativeWidth = room().width;
        const profileFrame = contents.mainFrame;
        const viewportScript = 'JSON.stringify({width:innerWidth,height:innerHeight})';
        const viewport = JSON.parse(await invoke('evaluate', { script: viewportScript }));
        assert.deepEqual(viewport, { width: retainedBounds.width, height: retainedBounds.height });
        // The screen of a test computer may have made the window smaller already.
        // Windows keeps the size of a minimized window.
        if (process.platform !== 'win32') {
          window.setSize(Math.min(1100, nativeWidth - 100), 600);
          await until(() => room().width < nativeWidth, 1500, 'minimized resize');
        }
        assert.deepEqual(browser.view.getBounds(), retainedBounds, 'a resize alone moves nothing while minimized');
        assert.equal(browser.setViewport({ x: 0, y: 0, width: 900, height: 354, visible: true }), true);
        assert.equal(browser.view, retainedView);
        assert.equal(contents.mainFrame, profileFrame);
        assert.equal(contents.getURL(), profile);
        // A freshly reported slot applies even while minimized.
        const resized = { width: 900, height: 354 };
        assert.deepEqual(browser.view.getBounds(), { x: 0, y: 0, ...resized });
        await until(async () => JSON.parse(await invoke('evaluate', { script: viewportScript })).width === resized.width, 1500, 'minimized slot');
        assert.deepEqual(JSON.parse(await invoke('evaluate', { script: viewportScript })), resized);
        assert(window.isMinimized() && !window.isFocused() && focusEvents === 0);
        result.summaryEntryViewport = resized;
      }
      const postCommitted = deferred(),
        postFinished = deferred();
      const clickedDestination = caseName === 'carousel-reload' ? queriedPost : post;
      contents.once('did-navigate', (_event, url) => {
        if (url === clickedDestination) postCommitted.resolve();
      });
      contents.once('did-finish-load', () => postFinished.resolve());
      const previousFrame = contents.mainFrame;
      result.stage = 'anchor-click';
      const started = performance.now();
      try {
        result.anchorAcknowledgement = await invoke('evaluate', { script: anchorScript(true) });
      } catch (error) {
        assert(['timeout', 'navigation_failed', 'cancelled', 'stale_session'].includes(error.code));
        result.anchorAcknowledgementFault = error.code;
      }
      result.anchorMilliseconds = Math.round(performance.now() - started);
      result.previousFrameDestroyedAfterAcknowledgement = previousFrame.isDestroyed();
      result.sameMainFrameAfterAcknowledgement = previousFrame === contents.mainFrame;
      result.stage = 'post-commit';
      await deadline(
        Promise.all([postCommitted.promise, postFinished.promise]),
        5000,
        'post commit',
      );
      result.stage = 'post-status';
      result.postReadiness = [];
      for (let index = 0; index < 2; index++) {
        const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
        result.postReadiness.push({
          route_matches: status.origin + status.path === post,
          document_loading: status.ready === 'loading',
          has_main: status.hasMain,
          has_article: status.hasArticle,
        });
      }
      result.postRequests = postRequests;
      result.previousFrameDestroyedAfterCommit = previousFrame.isDestroyed();
      assert.equal(result.anchorAcknowledgement, 'clicked');
      assert.equal(result.anchorAcknowledgementFault, undefined);
      assert.equal(postRequests, 1);
      assert(
        result.postReadiness.every(
          (status) =>
            status.route_matches &&
            !status.document_loading &&
            status.has_main &&
            (['split-next', 'shared-canonical'].includes(caseName) || status.has_article),
        ),
      );
      if (caseName === summaryCase) {
        const probe = await readFile(join(sourceRoot, '../mac/Browser/BrowserProbe.js'), 'utf8');
        const selected = 'loading_fixture', shortcode = 'LoadingFixtureOne';
        const args = [shortcode, selected].map((value) => JSON.stringify(value)).join(',');
        const association = { v: 1, profile: selected, shortcode, original_author: 'fixture_original', published_at_utc: summaryStamp };
        const loadProbe = async (stage) => {
          result.stage = `${stage}-decode`;
          await until(async () => (await invoke('evaluate', {
            script: "document.querySelector('.fixturePhoto')?.naturalWidth===360?'ready':'pending'",
          })) === 'ready', 1500, 'decoded collaborator fixture original');
          result.stage = `${stage}-probe`;
          await invoke('evaluate', { script: `${probe}\ntrue` });
        };
        const publication = async (allow, proof = null) => JSON.parse(await invoke('evaluate', {
          script: `InstagramProbe.transportPublication(${args},${allow},${JSON.stringify(proof)})`,
        }));
        const resolve = async (code = shortcode, diagnose, deadlineOverride) => {
          const inputs = diagnose === undefined ? [code, selected] : [code, selected, diagnose];
          const serialized = inputs.map((value) => JSON.stringify(value));
          if (diagnose === 'managed')
            serialized.push(deadlineOverride ?? 'muselensBrowserOperationDeadlineUnixMs');
          return JSON.parse(await invoke('evaluate', {
            script: `InstagramProbe.transportResolveCollaborators(${serialized.join(',')})`,
          }, 7));
        };
        const counts = async () => JSON.parse(await invoke('evaluate', {
          script: `JSON.stringify({...window.summaryFixture,popup:!!document.querySelector('.participants'),retained:document.querySelector('article')===window.summaryArticle})`,
        }));
        const summaryInspection = async () => JSON.parse(await invoke('evaluate', {
          script: `(()=>{const article=document.querySelector('article'),before=article.outerHTML;
            const observed=InstagramProbe.snapshot().diagnostics.scopeSemanticSummaryRefusal;
            const refusal=Number.isSafeInteger(observed)&&observed>=0&&observed<=100?observed:null;
            return JSON.stringify({refusal,unchanged:article.outerHTML===before});})()`,
        }));
        const mediaProof = async (proof) => JSON.parse(await invoke('evaluate', {
          script: `(()=>{const reply=JSON.parse(InstagramProbe.transportMedia(${args},true,${JSON.stringify(proof)},true));
            return JSON.stringify({photo:reply.kind==='photo',owner:reply.owners?.length===1&&reply.owners[0]===${JSON.stringify(selected)},
              source:reply.url===document.querySelector('.fixturePhoto').currentSrc,
              invalidOwner:reply.kind==='photo'&&reply.signature==='invalid-owner'&&reply.url==='about:blank'&&
                reply.owners?.length===1&&reply.owners[0]==='fixture_original'&&reply.next===false&&reply.nextCount===0});})()`,
        }));
        const deniedMedia = { photo: true, owner: false, source: false, invalidOwner: true };
        const closedPublication = ({ kind, reason } = {}) => ({
          kind: ['wrong_owner', 'wrong_page', 'loading', 'publication', 'collaborator_summary'].includes(kind)
            ? kind : 'other',
          reason: ['missing_post_owner', 'owner_conflict', 'association_invalid', 'missing_publication_timestamp'].includes(reason)
            ? reason : 'none',
        });
        await loadProbe('summary-collaborators-initial');
        result.stage = 'summary-collaborators-retain-article';
        await invoke('evaluate', { script: "window.summaryArticle=document.querySelector('article');true" });
        result.stage = 'summary-collaborators-inspect-admitted';
        result.summaryInspectAdmitted = await summaryInspection();
        assert.deepEqual(result.summaryInspectAdmitted, { refusal: 1, unchanged: true });
        assert.deepEqual(await counts(), { opens: 0, closes: 0, popup: false, retained: true });
        result.stage = 'summary-collaborators-direct-refusal';
        const direct = await publication(false);
        result.summaryDirect = closedPublication(direct);
        assert.equal(direct.kind, 'wrong_owner');
        result.stage = 'summary-collaborators-offer';
        const offer = await publication(true);
        result.summaryOffer = closedPublication(offer);
        assert.deepEqual(offer, { kind: 'collaborator_summary' });
        result.stage = 'summary-collaborators-unproved-media';
        assert.deepEqual(await mediaProof(null), deniedMedia);
        result.stage = 'summary-collaborators-foreign-route';
        assert.deepEqual(await resolve('ForeignFixture'), { kind: 'wrong_page' });
        result.stage = 'summary-collaborators-before-open';
        assert.deepEqual(await counts(), { opens: 0, closes: 0, popup: false, retained: true });
        result.stage = 'summary-collaborators-unrelated-header-link';
        await invoke('evaluate', { script: "document.querySelector('#location').href='/explore/tags/fixture/';true" });
        result.summaryInspectRefused = await summaryInspection();
        assert.deepEqual(result.summaryInspectRefused, { refusal: 24, unchanged: true });
        assert.deepEqual(await counts(), { opens: 0, closes: 0, popup: false, retained: true });
        assert.notEqual((await publication(true)).kind, 'collaborator_summary');
        assert.deepEqual(await resolve(), { kind: 'missing' });
        assert.deepEqual(await counts(), { opens: 0, closes: 0, popup: false, retained: true });
        const audioAttribution = '/reels/audio/123456789012345/';
        const audioHref = JSON.stringify(audioAttribution);
        const assertAttributionRefused = async () => {
          assert.notEqual((await publication(true)).kind, 'collaborator_summary');
          assert.deepEqual(await resolve(), { kind: 'missing' });
          assert.deepEqual(await counts(), { opens: 0, closes: 0, popup: false, retained: true });
        };
        result.stage = 'summary-collaborators-audio-query';
        await invoke('evaluate', {
          script: `document.querySelector('#location').href=${audioHref}+'?fixture=1';true`,
        });
        await assertAttributionRefused();
        result.stage = 'summary-collaborators-two-attributions';
        await invoke('evaluate', {
          script: `(()=>{const audio=document.querySelector('#location');audio.href=${audioHref};audio.textContent='Fixture audio';
            const location=document.createElement('a');location.id='extra-attribution';location.href='/explore/locations/123456789/';
            location.textContent='Fixture location';audio.after(location);return true;})()`,
        });
        await assertAttributionRefused();
        await invoke('evaluate', { script: "document.querySelector('#extra-attribution').remove();true" });
        result.stage = 'summary-collaborators-audio-admitted';
        result.summaryInspectAudio = await summaryInspection();
        assert.deepEqual(result.summaryInspectAudio, { refusal: 1, unchanged: true });
        assert.deepEqual(await publication(true), { kind: 'collaborator_summary' });
        assert.deepEqual(await counts(), { opens: 0, closes: 0, popup: false, retained: true });
        result.stage = 'summary-collaborators-managed-first-open';
        const managed = await resolve(shortcode, 'managed');
        assert.deepEqual(managed, { kind: 'association', association, diagnostics: { stage: 'resolved', popup: 1 } });
        assert.deepEqual(await counts(), { opens: 1, closes: 1, popup: false, retained: true });
        const { delayMs, clipped, ...popupViewport } = JSON.parse(await invoke('evaluate', {
          script: 'JSON.stringify(window.summaryFirstPopup)',
        }));
        assert(delayMs >= 149 && delayMs < 1800);
        assert.equal(clipped, true);
        assert.deepEqual(popupViewport, result.summaryEntryViewport);
        assert(window.isMinimized() && !window.isFocused() && focusEvents === 0);
        result.stage = 'summary-collaborators-inspect-open-popup';
        assert.equal(await invoke('evaluate', {
          script: `(()=>{const summary=document.querySelector('#summary');
            if(!summary||document.querySelector('article')!==window.summaryArticle||document.querySelector('.participants'))return false;
            summary.click();return true;})()`,
        }), 'true');
        const openPopup = { opens: 2, closes: 1, popup: true, retained: true };
        assert.deepEqual(await counts(), openPopup);
        result.summaryPopupInspection = JSON.parse(await invoke('evaluate', {
          script: `(()=>{const before=document.body.outerHTML,diagnostics=InstagramProbe.snapshot().diagnostics;
            const fields=['PopupRefusal','CloseRefusal','ParticipantRefusal','Profiles','RenderedNames','HitNames'];
            const facts=Object.fromEntries(fields.map(key=>{const value=diagnostics['scopeCollaborator'+key];
              return [key,Number.isSafeInteger(value)&&value>=0&&value<=100?value:null];}));
            const list=document.querySelector('.participantList'),name=list.lastElementChild.children[1].getBoundingClientRect();
            return JSON.stringify({...facts,clipped:name.height>0&&name.top>=list.getBoundingClientRect().bottom&&list.scrollTop===0,
              baseHidden:document.querySelector('.post').getAttribute('aria-hidden')==='true',unchanged:document.body.outerHTML===before});})()`,
        }));
        assert.deepEqual(result.summaryPopupInspection, {
          PopupRefusal: 1, CloseRefusal: 1, ParticipantRefusal: 1,
          Profiles: 4, RenderedNames: 4, HitNames: 3, clipped: true, baseHidden: true, unchanged: true,
        });
        assert.deepEqual(await counts(), openPopup);
        assert.equal(await invoke('evaluate', {
          script: `(()=>{const close=document.querySelector('.participants button');if(!close)return false;close.click();
            return !document.querySelector('.post').hasAttribute('aria-hidden');})()`,
        }), 'true');
        assert.deepEqual(await counts(), { opens: 2, closes: 2, popup: false, retained: true });
        result.stage = 'summary-collaborators-resolve';
        const resolved = await resolve();
        assert.deepEqual(resolved, { kind: 'association', association });
        const closedPopup = { opens: 3, closes: 3, popup: false, retained: true };
        assert.deepEqual(await counts(), closedPopup);
        assert.deepEqual(managed.association, resolved.association);
        result.stage = 'summary-collaborators-retained-proof';
        assert.deepEqual(await publication(true, resolved.association), {
          kind: 'publication', owners: [selected], candidates: [{ source: 'permalink_time', timestamp: summaryStamp }],
        });
        assert.deepEqual(await mediaProof(resolved.association), { photo: true, owner: true, source: true, invalidOwner: false });
        result.stage = 'summary-collaborators-stale-proof';
        await invoke('evaluate', { script: "document.querySelector('time').dateTime='2025-01-01T00:00:00.000Z';true" });
        assert.notEqual((await publication(true, resolved.association)).kind, 'publication');
        assert.deepEqual(await mediaProof(resolved.association), deniedMedia);
        assert.deepEqual(await counts(), closedPopup);

        for (const variant of ['missing_selected', 'wrong_count', 'hidden_name']) {
          result.stage = `summary-collaborators-${variant}`;
          summaryVariant = variant;
          assert.equal(await invoke('reload', { url: post }, 3), 'reload_scheduled');
          await loadProbe(`summary-collaborators-${variant}`);
          result.stage = `summary-collaborators-${variant}-offer`;
          await invoke('evaluate', { script: "window.summaryArticle=document.querySelector('article');true" });
          const negativeOffer = await publication(true);
          result.summaryNegativeOffer = closedPublication(negativeOffer);
          assert.deepEqual(negativeOffer, { kind: 'collaborator_summary' });
          result.stage = `summary-collaborators-${variant}-refusal`;
          if (variant === 'wrong_count' || variant === 'missing_selected') {
            assert.deepEqual(await resolve(shortcode, 'managed'), {
              kind: 'missing', diagnostics: { stage: 'participants_refused', popup: 1 },
            });
          } else {
            assert.deepEqual(await resolve(), { kind: 'missing' });
          }
          assert.deepEqual(await counts(), { opens: 1, closes: 1, popup: false, retained: true });
          assert.deepEqual(await mediaProof(null), deniedMedia);
        }
        assert.equal(postRequests, 4);
        assert(window.isMinimized() && !window.isFocused() && focusEvents === 0);
        result.summaryQualified = true;

        await browser.endInvocation();

        result.stage = 'summary-collaborators-bounded-open-window';
        browser.beginInvocation();
        assert.equal(await invoke('begin', { profile: selected }), 'ready');
        const loadSummaryVariant = async (variant) => {
          summaryVariant = variant;
          if (contents.getURL() === post) {
            assert.equal(await invoke('reload', { url: post }, 3), 'reload_scheduled');
          } else {
            assert.equal(await invoke('navigate', { url: post }, 3), 'started');
          }
          await loadProbe(`summary-collaborators-window-${variant}`);
          await invoke('evaluate', { script: "window.summaryArticle=document.querySelector('article');true" });
          assert.deepEqual(await publication(true), { kind: 'collaborator_summary' });
        };
        const openedOnce = { opens: 1, closes: 1, popup: false, retained: true };
        result.summaryOpenWindow = [];
        for (const variant of ['late', 'transient_overlap']) {
          await loadSummaryVariant(variant);
          result.stage = `summary-collaborators-window-${variant}-resolve`;
          const proved = await resolve(shortcode, 'managed');
          assert.deepEqual(proved, {
            kind: 'association', association, diagnostics: { stage: 'resolved', popup: 1 },
          });
          assert.deepEqual(await counts(), openedOnce);
          assert.deepEqual(await publication(true, proved.association), {
            kind: 'publication', owners: [selected], candidates: [{ source: 'permalink_time', timestamp: summaryStamp }],
          });
          if (variant === 'late') {
            const { delayMs } = await contents.executeJavaScript('window.summaryFirstPopup', false);
            assert(delayMs > 1800 && delayMs < 4000);
          } else {
            assert.equal(await contents.executeJavaScript('window.summaryOverlapCleared', false), true);
          }
          result.summaryOpenWindow.push({ variant, stage: proved.diagnostics.stage });
        }
        await loadSummaryVariant('persistent_overlap');
        result.stage = 'summary-collaborators-window-persistent-overlap';
        const ambiguous = await resolve(shortcode, 'managed');
        assert.deepEqual(ambiguous, {
          kind: 'missing', diagnostics: { stage: 'popup_not_recognized', popup: 4 },
        });
        assert.deepEqual(await counts(), { opens: 1, closes: 0, popup: true, retained: true });
        assert.equal(await contents.executeJavaScript("document.querySelectorAll('.participants,.fixtureOverlap').length", false), 2);
        result.summaryOpenWindow.push({ variant: 'persistent_overlap', stage: ambiguous.diagnostics.stage });

        await loadSummaryVariant('late');
        result.stage = 'summary-collaborators-window-short-deadline';
        const expiredWhileOpening = await resolve(shortcode, 'managed', 'Date.now()+1800');
        assert.equal(expiredWhileOpening.kind, 'missing');
        assert(['preclose_deadline', 'popup_not_recognized'].includes(expiredWhileOpening.diagnostics.stage));
        assert.equal(expiredWhileOpening.diagnostics.popup, 4);
        assert.deepEqual(await counts(), { opens: 1, closes: 0, popup: false, retained: true });
        await until(async () => (await counts()).popup, 3000, 'late collaborator popup after deadline');
        assert.deepEqual(await counts(), { opens: 1, closes: 0, popup: true, retained: true });
        const lateAttach = await contents.executeJavaScript('window.summaryFirstPopup', false);
        assert(lateAttach.delayMs > 1800);
        result.summaryOpenWindow.push({ variant: 'short_deadline', stage: expiredWhileOpening.diagnostics.stage });

        await loadSummaryVariant('valid');
        result.stage = 'summary-collaborators-window-already-expired';
        const alreadyExpired = await resolve(shortcode, 'managed', 'Date.now()-1');
        assert.deepEqual(alreadyExpired, {
          kind: 'missing', diagnostics: { stage: 'preclose_deadline', popup: 0 },
        });
        assert.deepEqual(await counts(), { opens: 0, closes: 0, popup: false, retained: true });
        result.summaryOpenWindow.push({ variant: 'already_expired', stage: alreadyExpired.diagnostics.stage });
        assert(window.isMinimized() && !window.isFocused() && focusEvents === 0);
      } else if (caseName === 'shared-canonical') {
        const probe = await readFile(join(sourceRoot, '../mac/Browser/BrowserProbe.js'), 'utf8');
        const decoded = () =>
          until(
            async () =>
              (await invoke('evaluate', {
                script:
                  "Array.from(document.images).every(image=>image.complete&&image.naturalWidth>=100)?'decoded':'pending'",
              })) === 'decoded',
            1500,
            'shared fixture decode',
          );
        await decoded();
        // Existing Rust/semantic capture evidence owns acquisition/lifetime of
        // this private capability. This case isolates fresh canonical use.
        const association = {
          v: 1,
          profile: 'loading_fixture',
          shortcode: 'LoadingFixtureOne',
          original_author: 'fixture_original',
          published_at_utc: '2026-01-01T00:00:00.000Z',
        };
        result.associationProvided = true;
        const reloadShared = async (variant) => {
          desktopVariant = variant;
          assert.equal(await invoke('reload', { url: post }, 3), 'reload_scheduled');
          await decoded();
          await invoke('evaluate', { script: `${probe}\ntrue` });
        };
        const shortcode = 'LoadingFixtureOne';
        const probeArguments = (tuple, selected, code, allow) =>
          [code, selected, allow, tuple].map((value) => JSON.stringify(value)).join(',');
        const readPublication = async (selected, allow = false, tuple = null) =>
          JSON.parse(
            await invoke('evaluate', {
              script: `${probe}\nwindow.InstagramProbe.transportPublication(${probeArguments(tuple, selected, shortcode, allow)});`,
            }),
          );
        const mediaFacts = async (
          tuple = association,
          selected = 'loading_fixture',
          code = shortcode,
          allow = true,
        ) =>
          JSON.parse(
            await invoke('evaluate', {
              script: `(()=>{
            const media=JSON.parse(InstagramProbe.transportMedia(${probeArguments(tuple, selected, code, allow)},true));
            const row=document.querySelector('.authorRow');
            return {kind:media.kind,reason:media.reason||'none',diagnostic:media.diagnostic?.reason||'none',next:media.next===true,
              selectedOwnerOnly:Array.isArray(media.owners)&&media.owners.length===1&&media.owners[0]===${JSON.stringify(selected)},
              signaturePresent:typeof media.signature==='string'&&media.signature.length>0,
              fixtureSource:typeof media.url==='string'&&media.url.startsWith('blob:https://www.instagram.com/'),
              articles:document.querySelectorAll('article').length,
              names:row.querySelectorAll('a[href]').length,avatars:row.querySelectorAll('img').length,
              rowHeight:Math.round(row.getBoundingClientRect().height),
              countActions:document.querySelectorAll('.coauthors').length,y:Math.round(scrollY),viewport:innerHeight};
          })()`,
            }),
          );
        const manualFacts = async () =>
          JSON.parse(
            await invoke('evaluate', {
              script: `(()=>{
                const snapshot=InstagramProbe.snapshot();
                return {blocked:!!snapshot.blockReason,count:snapshot.media.length};
              })()`,
            }),
          );
        const advanceShared = async (tuple, selected, allow = true) => {
          const args = probeArguments(tuple, selected, shortcode, allow);
          const nextArgs = [shortcode, selected].map((value) => JSON.stringify(value)).join(',');
          const next = await invoke('evaluate', {
            script: `(()=>{
              const media=JSON.parse(InstagramProbe.transportMedia(${args}));
              window.sharedFirstSource=media.url;
              return InstagramProbe.transportNext(${nextArgs},media.signature,${String(allow)},${JSON.stringify(tuple)});
            })()`,
          });
          assert.equal(next, 'clicked');
          await until(
            async () => {
              const facts = await mediaFacts(tuple, selected);
              return facts.kind === 'photo' && facts.next === false && facts.selectedOwnerOnly;
            },
            1500,
            'shared final slide',
          );
          const final = JSON.parse(
            await invoke('evaluate', {
              script: `(()=>{
                const media=JSON.parse(InstagramProbe.transportMedia(${args}));
                return {photo:media.kind==='photo',next:media.next===true,sourceChanged:media.url!==window.sharedFirstSource,
                  selectedOwnerOnly:media.owners?.length===1&&media.owners[0]===${JSON.stringify(selected)},clicks:window.desktopClicks};
              })()`,
            }),
          );
          assert.deepEqual(final, {
            photo: true,
            next: false,
            sourceChanged: true,
            selectedOwnerOnly: true,
            clicks: 1,
          });
          return { next, final };
        };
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
        assert.deepEqual(await readPublication('loading_fixture', true, association), {
          kind: 'publication',
          owners: ['loading_fixture'],
          candidates: [{ source: 'permalink_time', timestamp: association.published_at_utc }],
        });
        assert.equal((await readPublication('loading_fixture')).kind, 'loading');
        const sharedAdvance = await advanceShared(association, 'loading_fixture');
        result.sharedNext = sharedAdvance.next;
        result.sharedFinal = sharedAdvance.final;
        result.sharedRefusals = [];
        for (const [name, variant] of [
          ['third_author', 'twoAuthors:thirdAuthor'],
          ['foreign_selected', 'twoAuthors:foreignSelected'],
          ['wrong_original', 'twoAuthors:wrongOriginal'],
          ['swapped_authors', 'twoAuthors:swappedAuthors'],
          ['wrong_publication', 'twoAuthors:wrongTime'],
          ['covered_names', 'twoAuthors:coveredNames'],
          ['hidden_selected', 'twoAuthors:hiddenSelected'],
          ['ambiguous_cards', 'twoAuthors:competingCards'],
        ]) {
          result.stage = `shared-refusal-${name}`;
          await reloadShared(variant);
          const facts = await mediaFacts();
          result.sharedRefusals.push({
            name,
            refused: facts.kind === 'loading',
            reason: facts.reason,
            diagnostic: facts.diagnostic,
          });
          assert.equal(facts.kind, 'loading', name);
        }
        await reloadShared('twoAuthors:canonical');
        for (const [name, tuple, selected, code, allow] of [
          ['no_tuple', null, 'loading_fixture', 'LoadingFixtureOne', true],
          ['manual_default', association, 'loading_fixture', 'LoadingFixtureOne', false],
          ['wrong_selected', association, 'other_selected', 'LoadingFixtureOne', true],
          [
            'wrong_profile',
            { ...association, profile: 'other_selected' },
            'loading_fixture',
            'LoadingFixtureOne',
            true,
          ],
          [
            'wrong_original',
            { ...association, original_author: 'other_original' },
            'loading_fixture',
            'LoadingFixtureOne',
            true,
          ],
          [
            'self_original',
            { ...association, original_author: 'loading_fixture' },
            'loading_fixture',
            'LoadingFixtureOne',
            true,
          ],
          [
            'wrong_shortcode',
            { ...association, shortcode: 'OtherCode' },
            'loading_fixture',
            'LoadingFixtureOne',
            true,
          ],
          ['wrong_route', association, 'loading_fixture', 'OtherCode', true],
          [
            'stale_time',
            { ...association, published_at_utc: '2025-01-01T00:00:00.000Z' },
            'loading_fixture',
            'LoadingFixtureOne',
            true,
          ],
          [
            'invalid_version',
            { ...association, v: 2 },
            'loading_fixture',
            'LoadingFixtureOne',
            true,
          ],
        ]) {
          result.stage = `shared-refusal-${name}`;
          const facts = await mediaFacts(tuple, selected, code, allow);
          const expectedKind = name === 'wrong_route' ? 'wrong_page' : 'loading';
          result.sharedRefusals.push({
            name,
            refused: facts.kind === expectedKind,
            kind: facts.kind,
            reason: facts.reason,
            diagnostic: facts.diagnostic,
          });
          assert.equal(facts.kind, expectedKind, name);
        }
        result.sharedManual = await manualFacts();
        assert.deepEqual(result.sharedManual, { blocked: true, count: 0 });
        // Original-author identity is independent of the managed coauthor flag.
        result.primaryProofs = [];
        for (const [name, variant, selected, links, avatars, rowHeight] of [
          ['primary_pair', 'twoAuthors:canonical', 'fixture_original', 2, 2, 60],
          ['sponsored_primary', 'sponsored:canonical', 'loading_fixture', 3, 1, 111],
        ]) {
          result.stage = `shared-positive-${name}`;
          await reloadShared(variant);
          const facts = await mediaFacts(null, selected);
          assert.equal(facts.kind, 'photo', JSON.stringify(facts));
          assert.equal(facts.selectedOwnerOnly, true);
          assert.equal(facts.fixtureSource, true);
          assert.equal(facts.signaturePresent, true);
          assert.equal(facts.next, true);
          assert.equal(facts.articles, 0);
          assert.equal(facts.names, links);
          assert.equal(facts.avatars, avatars);
          assert.equal(facts.rowHeight, rowHeight);
          const direct = await mediaFacts(null, selected, shortcode, false);
          assert.equal(direct.kind, 'photo');
          assert.equal(direct.fixtureSource, true);
          assert.equal(direct.selectedOwnerOnly, true);
          const publication = await readPublication(selected);
          assert.equal(publication.kind, 'publication');
          assert.deepEqual(publication.owners, [selected]);
          assert.equal(publication.candidates.length, 1);
          assert.deepEqual(await manualFacts(), { blocked: true, count: 0 });
          result.primaryProofs.push({
            name,
            strictPublication: true,
            ...(await advanceShared(null, selected, false)),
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
            const read=()=>JSON.parse(InstagramProbe.transportMedia(code,owner,false,null,true));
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
            const stale=InstagramProbe.transportNext(code,owner,oldNext.signature,false,null),staleClicks=clicks;
            const fresh=InstagramProbe.transportNext(code,owner,freshNext.signature,false,null);
            const wrong=JSON.parse(InstagramProbe.transportMedia(code,'loading_fixture',false,null,true));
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
          const facts = await mediaFacts(null, selected, shortcode, false);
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
          const primary = await mediaFacts(null, 'fixture_original', shortcode, false);
          const retained = await mediaFacts();
          assert.equal(primary.kind, positive ? 'photo' : 'loading', `${name}: primary`);
          assert.equal(retained.kind, positive ? 'photo' : 'loading', `${name}: retained`);
          assert.equal(primary.fixtureSource, positive, name);
          assert.equal(retained.fixtureSource, positive, name);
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
            assert.equal((await mediaFacts(null, 'loading_fixture')).kind, 'loading', name);
            assert.equal(
              (await mediaFacts(association, 'loading_fixture', shortcode, false)).kind,
              'loading',
              name,
            );
            assert.equal(
              (await mediaFacts({ ...association, published_at_utc: '2025-01-01T00:00:00.000Z' }))
                .kind,
              'loading',
              name,
            );
            const noTupleNext = await invoke('evaluate', {
              script: `(()=>{
                const media=JSON.parse(InstagramProbe.transportMedia(${probeArguments(association, 'loading_fixture', shortcode, true)}));
                return InstagramProbe.transportNext(${JSON.stringify(shortcode)},'loading_fixture',media.signature,true,null);
              })()`,
            });
            assert.equal(noTupleNext, 'missing', name);
            result.sharedMetadata.push({
              name,
              diagnostic,
              ...(await advanceShared(association, 'loading_fixture')),
            });
          } else {
            if (name === 'unproven_pair') assert.equal(diagnostic.refusal & 64, 64, name);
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
          const primary = await mediaFacts(null, 'fixture_original', shortcode, false);
          const retained = await mediaFacts();
          assert.equal(primary.kind, positive ? 'photo' : 'loading', `${name}: primary`);
          assert.equal(retained.kind, positive ? 'photo' : 'loading', `${name}: retained`);
          assert.equal(primary.fixtureSource, positive, name);
          assert.equal(retained.fixtureSource, positive, name);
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
            assert.equal((await mediaFacts(null, 'loading_fixture')).kind, 'loading', name);
            assert.equal(
              (await mediaFacts({ ...association, published_at_utc: '2025-01-01T00:00:00.000Z' }))
                .kind,
              'loading',
              name,
            );
            await advanceShared(association, 'loading_fixture');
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
              const media=JSON.parse(InstagramProbe.transportMedia(${JSON.stringify(shortcode)},'fixture_original',true,null,true));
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
              const before=InstagramProbe.transportMedia(${JSON.stringify(shortcode)},${JSON.stringify(selected)},true,null,true);
              const snapshot=InstagramProbe.snapshot();
              const after=InstagramProbe.transportMedia(${JSON.stringify(shortcode)},${JSON.stringify(selected)},true,null,true);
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

        result.stage = 'shared-summary-canonical-reload';
        const previousRequests = postRequests;
        await reloadShared(canonicalSummaryVariant);
        assert.equal(contents.getURL(), post);
        assert.equal(postRequests, previousRequests + 1);
        const summaryShape = JSON.parse(await invoke('evaluate', {
          script: `(()=>{
            const row = document.querySelector('.authorRow');
            const links = Array.from(row.querySelectorAll('a[href]'));
            const d = InstagramProbe.snapshot().diagnostics;
            return { links: links.length, rendered: links.filter(link => link.getClientRects().length > 0).length,
              original: row.querySelector('.twoAuthorNames a').textContent === 'fixture_original',
              summary: row.querySelector('.coauthors').textContent === '외 3명',
              hiddenNeutral: d.scopeSplitHiddenLinks === 2 && d.scopeSplitHiddenMask === 4,
              noConflicts: d.scopeSplitConflictMask === 0 };
          })()`,
        }));
        assert.deepEqual(summaryShape, {
          links: 5, rendered: 3, original: true, summary: true, hiddenNeutral: true, noConflicts: true,
        });

        result.stage = 'shared-summary-retained-and-original';
        const selected = 'loading_fixture';
        const original = 'fixture_original';
        const selectedMedia = await mediaFacts();
        result.summarySelected = selectedMedia;
        assert.equal(selectedMedia.viewport, 354);
        assert.equal(selectedMedia.y, 0);
        assert.equal(selectedMedia.articles, 0);
        assert.equal(selectedMedia.avatars, 2);
        assert.equal(selectedMedia.countActions, 1);
        assert.equal(selectedMedia.kind, 'photo');
        assert.equal(selectedMedia.selectedOwnerOnly, true);
        assert.equal(selectedMedia.fixtureSource, true);
        assert.equal(selectedMedia.next, true);
        assert.equal(await invoke('evaluate', {
          script: `(()=>{
            const media = JSON.parse(InstagramProbe.transportMedia(${probeArguments(association, selected, shortcode, true)}));
            return media.url === document.querySelector('#desktopPhoto').currentSrc && window.desktopClicks === 0;
          })()`,
        }), 'true');
        result.stage = 'shared-summary-selected-publication';
        assert.deepEqual(await readPublication(selected, true, association), {
          kind: 'publication',
          owners: [selected],
          candidates: [{ source: 'permalink_time', timestamp: association.published_at_utc }],
        });
        result.stage = 'shared-summary-original-media';
        const originalMedia = await mediaFacts(null, original, shortcode, false);
        result.summaryOriginal = originalMedia;
        assert.equal(originalMedia.kind, 'photo');
        assert.equal(originalMedia.selectedOwnerOnly, true);
        assert.equal(originalMedia.fixtureSource, true);
        assert.equal(originalMedia.next, true);
        result.stage = 'shared-summary-original-publication';
        const originalPublication = await readPublication(original);
        assert.equal(originalPublication.kind, 'publication');
        assert.deepEqual(originalPublication.owners, [original]);
        assert.equal(originalPublication.candidates.length, 1);
        const [originalTime] = originalPublication.candidates;
        assert.equal(originalTime.source, 'permalink_time');
        assert.equal(new Date(originalTime.timestamp).toISOString(), association.published_at_utc);

        const setAttribute = (selector, attribute, value) => invoke('evaluate', {
          script: `document.querySelector(${JSON.stringify(selector)}).setAttribute(${JSON.stringify(attribute)}, ${JSON.stringify(value)});true`,
        });
        await setAttribute('#summaryLocation', 'style', 'display:none');
        const bareSummary = await mediaFacts();
        assert(bareSummary.kind === 'photo' && bareSummary.selectedOwnerOnly && bareSummary.fixtureSource);
        await setAttribute('#summaryLocation', 'style', canonicalSummaryLocationStyle);

        const refuseSummary = async (name, tuple) => {
          result.stage = `shared-summary-refusal-${name}`;
          const media = await mediaFacts(tuple);
          assert.equal(media.selectedOwnerOnly, false, name);
          assert.equal(media.fixtureSource, false, name);
          assert.equal(media.next, false, name);
          assert.notEqual((await readPublication(selected, true, tuple)).kind, 'publication', name);
        };
        await refuseSummary('no_tuple', null);
        await refuseSummary('wrong_original', { ...association, original_author: 'foreign_owner' });
        await refuseSummary('stale_tuple', { ...association, published_at_utc: '2025-01-01T00:00:00.000Z' });
        for (const [name, selector, attribute, changed, restore] of [
          ['changed_time', '.permalink time', 'datetime', '2026-01-02T00:00:00Z', '2026-01-01T00:00:00Z'],
          ['unknown_attribution', '#summaryLocation', 'href', '/explore/unknown/123456789/', canonicalSummaryLocation],
          ['foreign_attribution', '#summaryLocation', 'href', 'https://example.com/explore/locations/123456789/', canonicalSummaryLocation],
          ['unrelated_hidden_link', '#summaryLocationCopy1', 'href', '/unrelated_owner/', canonicalSummaryLocation],
        ]) {
          await setAttribute(selector, attribute, changed);
          await refuseSummary(name, association);
          await setAttribute(selector, attribute, restore);
        }

        const countGeometryLimits = {
          GeometryMask: [0, 127],
          TextGeometryMask: [0, 511],
          NameWidth: [0, 2048], NameHeight: [0, 2048],
          ActionWidth: [0, 2048], ActionHeight: [0, 2048],
          Gap: [-2048, 2048], CenterDelta: [-2048, 2048],
          NameFragments: [0, 65], ActionFragments: [0, 65],
        };
        const countGeometryKeys = Object.keys(countGeometryLimits);
        const inflatedAction = 'width:132px;flex:none';
        const setCountGeometry = (style, bare = false, wrapped = false) => invoke('evaluate', {
          script: `(()=>{
            const action = document.querySelector('.coauthors');
            action.style.cssText = ${JSON.stringify(style)};
            action.replaceChildren('외 3명');
            if (${wrapped}) action.replaceChildren('외', document.createElement('br'), '3명');
            document.querySelector('#summaryLocation').style.cssText = ${JSON.stringify(
              bare ? 'display:none' : canonicalSummaryLocationStyle,
            )};
            return true;
          })()`,
        });
        const countGeometrySnapshot = async () => JSON.parse(await invoke('evaluate', {
          script: `(()=>{
            const row = document.querySelector('.authorRow'), before = row.outerHTML, y = scrollY;
            const facts = InstagramProbe.snapshot().diagnostics;
            const fields = Object.fromEntries(${JSON.stringify(countGeometryKeys)}.flatMap(key => {
              const name = 'scopeSplitCount' + key;
              return Object.hasOwn(facts, name) ? [[key, facts[name]]] : [];
            }));
            return { refusal: facts.scopeSplitCountRefusal, fields,
              preserved: row.outerHTML === before && scrollY === y && window.desktopClicks === 0 };
          })()`,
        }));
        result.stage = 'shared-summary-geometry-admitted';
        assert.deepEqual(await countGeometrySnapshot(), { refusal: 0, fields: {}, preserved: true });
        assert.deepEqual(await mediaFacts(), selectedMedia);
        result.sharedCountGeometry = [];
        for (const [name, style, bare, wrapped, boxBit, textBit] of [
          ['inflated_action', inflatedAction, false, false, 8, 0],
          ['separated_text', 'margin-left:44px', false, false, 32, 32],
          ['stacked_text', 'position:relative;top:22px', true, false, 64, 64],
          ['wrapped_text', 'width:28px;flex:none;white-space:normal;line-height:26px', true, true, 8, 256],
        ]) {
          result.stage = `shared-summary-geometry-${name}`;
          await setCountGeometry(style, bare, wrapped);
          const before = await mediaFacts();
          const snapshot = await countGeometrySnapshot();
          result.sharedCountGeometry.push({ name, ...snapshot });
          assert.equal(before.kind, 'loading', name);
          assert.equal(before.selectedOwnerOnly, false, name);
          assert.equal(before.fixtureSource, false, name);
          assert.equal(before.next, false, name);
          assert.deepEqual(await mediaFacts(), before, name);
          assert.equal(snapshot.refusal, 3, name);
          assert.equal(snapshot.preserved, true, name);
          assert.deepEqual(Object.keys(snapshot.fields).sort(), countGeometryKeys.toSorted(), name);
          for (const [field, [minimum, maximum]] of Object.entries(countGeometryLimits)) {
            const value = snapshot.fields[field];
            assert(Number.isSafeInteger(value) && value >= minimum && value <= maximum, field);
          }
          const { GeometryMask, TextGeometryMask, ActionFragments, NameFragments, ActionWidth } = snapshot.fields;
          assert.equal(GeometryMask & boxBit, boxBit, name);
          assert.equal(textBit === 0 ? TextGeometryMask : TextGeometryMask & textBit, textBit, name);
          assert(NameFragments > 0 && NameFragments < 65, name);
          assert(ActionFragments >= (wrapped ? 2 : 1) && ActionFragments < 65, name);
          if (name === 'inflated_action') assert.equal(ActionWidth, 132);
        }
        await setCountGeometry('');
        assert.deepEqual(await countGeometrySnapshot(), { refusal: 0, fields: {}, preserved: true });
        assert.deepEqual(await mediaFacts(), selectedMedia);

        const setSummaryGap = async (gap, { width = 37, top = 0, bare = false, wrapped = false } = {}) => {
          await setCountGeometry('', bare);
          return JSON.parse(await invoke('evaluate', {
            script: `(()=>{
              const name = document.querySelector('.twoAuthorNames a');
              const action = document.querySelector('.coauthors');
              const setVisibleWidth = (link, width) => {
                link.style.cssText = 'display:inline-block;flex:none;line-height:20px;transform-origin:left center';
                const measured = link.getBoundingClientRect().width;
                link.style.width = measured + 'px';
                link.style.transform = 'scaleX(' + width / measured + ')';
              };
              const bounds = node => node.getBoundingClientRect();
              const textBounds = node => {
                const range = document.createRange();
                range.selectNodeContents(node);
                return { bounds: range.getBoundingClientRect(), fragments: range.getClientRects().length };
              };
              setVisibleWidth(name, 65);
              setVisibleWidth(action, ${width});
              action.style.marginLeft = (${gap} - (bounds(action).left - bounds(name).right)) + 'px';
              action.style.position = 'relative';
              action.style.top = ${top} + 'px';
              if (${wrapped}) action.replaceChildren('외', document.createElement('br'), '3명');
              const centerDelta = (a, b) => (b.top + b.bottom - a.top - a.bottom) / 2;
              const nameBox = bounds(name), actionBox = bounds(action);
              const { bounds: nameText } = textBounds(name);
              const { bounds: actionText, fragments: countFragments } = textBounds(action);
              return {
                boxGap: Math.round(actionBox.left - nameBox.right),
                textGap: Math.round(actionText.left - nameText.right),
                boxCenterDelta: Math.round(centerDelta(nameBox, actionBox)),
                textCenterDelta: Math.round(centerDelta(nameText, actionText)),
                nameWidth: Math.round(nameBox.width),
                countWidth: Math.round(actionBox.width),
                countTextWidth: Math.round(actionText.width),
                countFragments,
              };
            })()`,
          }));
        };
        const assertAdmittedGap = async () => {
          const geometry = await setSummaryGap(35);
          result.summaryGapMeasurement = geometry;
          const { boxGap, textGap, boxCenterDelta, textCenterDelta, nameWidth, countWidth, countTextWidth } = geometry;
          assert.deepEqual({ boxGap, textGap, nameWidth, countWidth, countTextWidth }, {
            boxGap: 35, textGap: 35, nameWidth: 65, countWidth: 37, countTextWidth: 37,
          });
          assert(Math.abs(boxCenterDelta) <= 4 && Math.abs(textCenterDelta) <= 4);
          assert.deepEqual(await countGeometrySnapshot(), { refusal: 0, fields: {}, preserved: true });
          assert.deepEqual(await mediaFacts(), selectedMedia);
          assert.deepEqual(await mediaFacts(null, original, shortcode, false), originalMedia);
          return geometry;
        };
        result.stage = 'shared-summary-observed-gap';
        result.sharedSummaryGap = await assertAdmittedGap();
        const worklistOwnership = async () => JSON.parse(await invoke('evaluate', {
          script: `(() => {
            const shortcode = ${JSON.stringify(shortcode)}, selected = ${JSON.stringify(selected)};
            const original = ${JSON.stringify(original)}, root = document.querySelector('main');
            const before = [root.outerHTML, location.href, scrollX, scrollY, window.desktopClicks];
            const direct = JSON.parse(InstagramProbe.transportWorklistMedia(shortcode, selected));
            const plain = JSON.parse(InstagramProbe.transportMedia(shortcode, selected, false, null, true));
            const primary = JSON.parse(InstagramProbe.transportWorklistMedia(shortcode, original));
            const wrongPage = JSON.parse(InstagramProbe.transportWorklistMedia('WrongFixture', selected));
            return JSON.stringify({
              handoff: direct.kind === 'loading' && direct.reason === 'missing_post_owner' && Object.keys(direct).length === 2,
              ordinaryRefusal: plain.kind === 'photo' && plain.signature === 'invalid-owner' &&
                plain.url === 'about:blank' && plain.owners?.length === 1 && plain.owners[0] === original,
              ordinaryNotReady: plain.kind === 'loading' && plain.diagnostic?.reason === 'media_not_ready',
              primaryAdmitted: primary.kind === 'photo' && primary.owners?.length === 1 &&
                primary.owners[0] === original && primary.url === document.querySelector('#desktopPhoto').currentSrc,
              wrongPage: wrongPage.kind === 'wrong_page' && Object.keys(wrongPage).length === 1,
              preserved: [root.outerHTML, location.href, scrollX, scrollY, window.desktopClicks]
                .every((value, index) => value === before[index]),
            });
          })()`,
        }));
        result.sharedWorklistOwnership = await worklistOwnership();
        assert.deepEqual(result.sharedWorklistOwnership, {
          handoff: true, ordinaryRefusal: true, ordinaryNotReady: false,
          primaryAdmitted: true, wrongPage: true, preserved: true,
        });
        result.stage = 'shared-summary-ownership-skip-guard';
        const readOwnershipSkip = () => invoke('evaluate', {
          script: `${probe}\nwindow.InstagramProbe.transportOwnershipSkipCheck(${JSON.stringify(shortcode)},${JSON.stringify(selected)},false);`,
          ownership_document: { url: post, profile: selected, entry: 'direct' },
        });
        assert.equal(await readOwnershipSkip(), 'unavailable');
        assert.equal(await invoke('evaluate', { script: `(()=>{
          const link = document.createElement('a');
          link.id = 'ownershipInboxFixture';
          link.href = '/direct/inbox/';
          link.textContent = 'Messages';
          link.style.cssText = 'position:fixed;top:0;left:0;display:block;width:72px;height:24px';
          document.body.append(link);
          return 'ready';
        })()` }), 'ready');
        result.sharedOwnershipSkip = await readOwnershipSkip();
        assert.equal(result.sharedOwnershipSkip, 'possible_collaborator');
        assert.equal(await invoke('evaluate', {
          script: "document.querySelector('#ownershipInboxFixture').remove();window.desktopClicks",
        }), '0');
        assert.equal(contents.getURL(), post);
        result.stage = 'shared-summary-worklist-unready';
        const photoStyle = await invoke('evaluate', {
          script: `document.querySelector('#desktopPhoto').getAttribute('style') ?? ''`,
        });
        await setAttribute('#desktopPhoto', 'style', `${photoStyle};visibility:hidden`);
        result.sharedWorklistUnready = await worklistOwnership();
        assert.deepEqual(result.sharedWorklistUnready, {
          handoff: true, ordinaryRefusal: false, ordinaryNotReady: true,
          primaryAdmitted: false, wrongPage: true, preserved: true,
        });
        await setAttribute('#desktopPhoto', 'style', photoStyle);
        assert.deepEqual(await readPublication(selected, true, association), {
          kind: 'publication',
          owners: [selected],
          candidates: [{ source: 'permalink_time', timestamp: association.published_at_utc }],
        });
        assert.deepEqual(await readPublication(original), originalPublication);
        for (const [name, gap, options] of [
          ['over_count_width', 38, {}],
          ['over_maximum_gap', 49, { width: 58 }],
          ['bare_count', 35, { bare: true }],
          ['displaced_center', 35, { top: 6 }],
          ['wrapped_count', 35, { wrapped: true }],
        ]) {
          result.stage = `shared-summary-gap-${name}`;
          const geometry = await setSummaryGap(gap, options);
          result.summaryGapMeasurement = geometry;
          assert.equal(geometry.boxGap, gap, name);
          if (name === 'over_count_width') assert(geometry.textGap > geometry.countTextWidth);
          if (name === 'over_maximum_gap') assert(geometry.countTextWidth > geometry.textGap && geometry.textGap > 48);
          if (name === 'displaced_center') assert(Math.abs(geometry.textCenterDelta) > 4);
          if (name === 'wrapped_count') assert(geometry.countFragments > 1);
          await refuseSummary(name, association);
          const direct = await worklistOwnership();
          assert.equal(direct.handoff, false, name);
          assert.equal(direct.preserved, true, name);
        }
        result.stage = 'shared-summary-observed-gap-restored';
        await assertAdmittedGap();
        await refuseSummary('observed_gap_wrong_owner', { ...association, original_author: 'foreign_owner' });
        await setAttribute('#summaryLocation', 'href', 'https://example.com/explore/locations/123456789/');
        await refuseSummary('observed_gap_foreign_attribution', association);
        assert.equal((await worklistOwnership()).handoff, false);
        await setAttribute('#summaryLocation', 'href', canonicalSummaryLocation);
        await setAttribute('.permalink time', 'datetime', 'invalid-time');
        assert.equal((await worklistOwnership()).handoff, false);
        await setAttribute('.permalink time', 'datetime', '2026-01-01T00:00:00Z');
        await assertAdmittedGap();
        result.stage = 'shared-summary-observed-gap-audio';
        await setAttribute('#summaryLocation', 'href', '/reels/audio/123456789/');
        result.sharedSummaryAudioGap = await assertAdmittedGap();
        assert.deepEqual(await worklistOwnership(), result.sharedWorklistOwnership);
        assert.deepEqual(await readPublication(selected, true, association), {
          kind: 'publication',
          owners: [selected],
          candidates: [{ source: 'permalink_time', timestamp: association.published_at_utc }],
        });

        result.stage = 'shared-summary-reveal-preserves-visible-glyphs';
        result.sharedSummaryReveal = JSON.parse(await invoke('evaluate', {
          script: `(()=>{
            const args = [${probeArguments(association, selected, shortcode, true)}];
            const row = document.querySelector('.authorRow');
            const name = row.querySelector('.twoAuthorNames a');
            const action = row.querySelector('.coauthors');
            const attribution = row.querySelector('#summaryLocation');
            const next = document.querySelector('.left .next');
            const oldStyle = next.getAttribute('style');
            const rect = node => node.getBoundingClientRect();
            const viewport = Math.min(innerHeight, document.documentElement.clientHeight || innerHeight);
            const textRects = [name, action].map(link => {
              const range = document.createRange();
              range.selectNodeContents(link);
              return range.getBoundingClientRect();
            });
            // Put Next beyond the viewport so the minimum reveal clips the
            // first glyph box while the existing author boxes still intersect.
            const proposed = Math.floor(Math.min(...textRects.map(box => box.top))) + 2;
            const targetTop = viewport + proposed - 16;
            next.style.top = (parseFloat(getComputedStyle(next).top) + targetTop - rect(next).top) + 'px';
            const control = rect(next);
            const delta = Math.ceil(control.top - viewport + 16);
            const before = { x: scrollX, y: scrollY, route: location.href, markup: document.body.outerHTML };
            const authorBoxes = [row, name, action, attribution, ...row.querySelectorAll('img')].map(rect);
            const current = JSON.parse(InstagramProbe.transportMedia(...args));
            const scrollTo = window.scrollTo;
            let scrolls = 0;
            window.scrollTo = (...options) => { scrolls++; return scrollTo.apply(window, options); };
            try {
              const acknowledgement = InstagramProbe.transportPrepareMedia(...args);
              return {
                delta,
                offscreenControl: control.top >= viewport && control.height >= 16,
                nextOnlyRefusal: current.kind === 'loading' && current.reason === 'carousel_control_not_visible',
                originalTextVisible: textRects.every(box => box.top >= 0 && box.bottom <= viewport),
                projectedTextClips: textRects.some(box => box.top < delta && box.bottom > delta),
                projectedBoxesVisible: authorBoxes.every(box => box.bottom - delta > 1 && box.top - delta < viewport - 1),
                acknowledgement,
                scrolls,
                clicks: window.desktopClicks,
                preserved: scrollX === before.x && scrollY === before.y && location.href === before.route &&
                  document.body.outerHTML === before.markup,
              };
            } finally {
              window.scrollTo = scrollTo;
              if (oldStyle === null) next.removeAttribute('style');
              else next.setAttribute('style', oldStyle);
            }
          })()`,
        }));
        assert(result.sharedSummaryReveal.delta >= 16);
        assert.deepEqual(result.sharedSummaryReveal, {
          delta: result.sharedSummaryReveal.delta,
          offscreenControl: true, nextOnlyRefusal: true, originalTextVisible: true,
          projectedTextClips: true, projectedBoxesVisible: true,
          acknowledgement: 'not_visible', scrolls: 0, clicks: 0, preserved: true,
        });

        result.stage = 'shared-summary-authorized-next';
        const deniedNext = await invoke('evaluate', {
          script: `(()=>{
            const args = [${JSON.stringify(shortcode)}, ${JSON.stringify(selected)}];
            const media = JSON.parse(InstagramProbe.transportMedia(...args, true, ${JSON.stringify(association)}));
            const outcome = InstagramProbe.transportNext(...args, media.signature, true, null);
            return outcome !== 'clicked' && window.desktopClicks === 0;
          })()`,
        });
        assert.equal(deniedNext, 'true');
        result.sharedSummary = {
          summaryShape,
          viewport: selectedMedia.viewport,
          ...(await advanceShared(association, selected)),
        };
        result.sharedPresentation = {
          minimized: window.isMinimized(),
          focused: window.isFocused(),
          focusEvents,
        };
        assert.deepEqual(result.sharedPresentation, {
          minimized: true,
          focused: false,
          focusEvents: 0,
        });
      } else if (caseName === 'split-next') {
        const probe = await readFile(join(sourceRoot, '../mac/Browser/BrowserProbe.js'), 'utf8');
        const scenarios = [
          { name: 'split-infeasible', height: 234, variant: 'carousel', expected: 'not_visible' },
          {
            name: 'split-feasible',
            height: 300,
            variant: 'twoAuthors:canonical',
            expected: 'revealed',
          },
          { name: 'article', height: 234, variant: 'carousel', expected: 'revealed' },
          { name: 'fixed-navigation', height: 300, variant: 'edge:carousel', expected: 'revealed' },
          {
            name: 'fixed-generic-cover',
            height: 300,
            variant: 'edge:fixedOpaqueCover',
            expected: 'not_visible',
          },
        ];
        result.preparation = [];
        for (const [index, scenario] of scenarios.entries()) {
          result.stage = scenario.name;
          const selected =
            scenario.name === 'split-feasible' ? 'fixture_original' : 'loading_fixture';
          if (index > 0) {
            desktopVariant = scenario.variant;
            browser.setViewport({
              x: 0,
              y: 0,
              width: 1000,
              height: scenario.height,
              visible: true,
            });
            assert.equal(await invoke('reload', { url: post }, 3), 'reload_scheduled');
          }
          await until(
            async () =>
              (await invoke('evaluate', {
                script:
                  "Array.from(document.images).every(image=>image.complete&&image.naturalWidth>=100)?'decoded':'pending'",
              })) === 'decoded',
            1500,
            'real fixture image decode',
          );
          if (scenario.name === 'article')
            await invoke('evaluate', {
              script: `(()=>{
              const card=document.querySelector('.card'),article=document.createElement('article');
              article.className=card.className;card.replaceWith(article);article.append(...card.childNodes);
              const row=article.querySelector('.authorRow'),header=document.createElement('header');
              header.className=row.className;row.replaceWith(header);header.append(...row.childNodes);
              for(const image of article.querySelectorAll('.comments img'))image.remove();
              return 'semantic-article';
            })()`,
            });
          await invoke('evaluate', {
            script: `${probe}\n(()=>{
            window.preparationProof={document,card:document.querySelector('.card'),row:document.querySelector('.authorRow'),name:document.querySelector('.authorRow a'),photo:document.querySelector('#desktopPhoto'),source:document.querySelector('#desktopPhoto').currentSrc};
            window.preparationScrolls=0;const original=window.scrollTo.bind(window);
            window.scrollTo=(...args)=>{window.preparationScrolls++;original(...args)};
            return 'installed';
          })()`,
          });
          result.photoOnlyProbeExports = JSON.parse(await invoke('evaluate', {
            script: 'JSON.stringify({media:typeof InstagramProbe.transportMedia==="function",next:typeof InstagramProbe.transportNext==="function",ownership:typeof InstagramProbe.transportProfileOwnershipHealth==="function",removed_actions:!Object.hasOwn(InstagramProbe,"transportLike")&&!Object.hasOwn(InstagramProbe,"transportAccount")})',
          }));
          assert.deepEqual(result.photoOnlyProbeExports,{media:true,next:true,ownership:true,removed_actions:true});
          if (scenario.name === 'article') {
            result.scopedPublication = JSON.parse(
              await invoke('evaluate', {
                script: `(()=>{
                  const article=document.querySelector('article'),code='LoadingFixtureOne',owner='loading_fixture';
                  const actualTime=article.querySelector('time[datetime]'),actualStamp=actualTime.getAttribute('datetime');
                  const wrongStamp='2020-01-01T00:00:00Z';
                  const read=(coauthors=false,expected=owner,shortcode=code)=>
                    JSON.parse(InstagramProbe.transportPublication(shortcode,expected,coauthors,null));
                  const same=(reply,source,timestamp)=>reply.kind==='publication'&&reply.owners.length===1&&
                    reply.owners[0]===owner&&reply.candidates.length===1&&
                    reply.candidates[0].source===source&&reply.candidates[0].timestamp===timestamp;
                  const appendTime=(root,href,hidden=false)=>{
                    const anchor=document.createElement('a'),time=document.createElement('time');
                    anchor.href=href;anchor.hidden=hidden;time.dateTime=wrongStamp;time.textContent='Publication fixture';
                    anchor.append(time);root.append(anchor);return anchor;
                  };
                  const original=article.outerHTML,meta=document.createElement('meta');
                  meta.setAttribute('property','article:published_time');meta.content=actualStamp;document.head.append(meta);
                  actualTime.hidden=true;
                  const directStructured=same(read(),'structured_meta',actualStamp);
                  const noProfileHeadFallback=read(true).reason==='missing_publication_timestamp';
                  actualTime.removeAttribute('hidden');
                  const background=document.createElement('article'),header=document.createElement('header');
                  header.innerHTML='<a href="/foreign_owner/">foreign_owner</a>';
                  background.style.cssText='position:absolute;left:0;top:0;width:160px;height:60px';
                  background.append(header);
                  appendTime(background,'/foreign_owner/p/OtherFixture/');
                  const dialog=document.createElement('div');dialog.setAttribute('role','dialog');
                  article.before(background,dialog);dialog.append(article);
                  meta.content=wrongStamp;
                  const hidden=appendTime(article,'/foreign_owner/p/'+code+'/',true);
                  const nested=document.createElement('article');article.append(nested);
                  appendTime(nested,'/foreign_owner/p/'+code+'/');
                  const modalScoped=document.querySelector('article')===background&&
                    same(read(true),'permalink_time',actualStamp);
                  const wrongRoute=read(true,owner,'OtherFixture').kind==='wrong_page';
                  const wrongExpectedOwner=read(true,'foreign_owner').kind==='wrong_owner';
                  const directCandidates=read().candidates;
                  const directConflict=directCandidates?.length===2&&directCandidates[0].source==='permalink_time'&&
                    directCandidates[0].timestamp===actualStamp&&directCandidates[1].source==='structured_meta'&&directCandidates[1].timestamp===wrongStamp;
                  const foreign=appendTime(article,'/foreign_owner/p/'+code+'/');
                  const foreignRefused=read(true).kind==='wrong_owner';
                  foreign.textContent='Foreign owner permalink';
                  const foreignUntimedRefused=read(true).kind==='wrong_owner';
                  foreign.remove();hidden.remove();nested.remove();dialog.replaceWith(article);background.remove();meta.remove();
                  return JSON.stringify({directStructured,noProfileHeadFallback,modalScoped,wrongRoute,wrongExpectedOwner,directConflict,foreignRefused,foreignUntimedRefused,restored:article.outerHTML===original});
                })()`,
              }),
            );
            assert(
              Object.values(result.scopedPublication).every((value) => value === true),
              JSON.stringify(result.scopedPublication),
            );
            result.stage = 'semantic-missing-author-ownership-skip';
            result.semanticMissingAuthor = JSON.parse(await invoke('evaluate', {
              ownership_document: { url: post, profile: selected, entry: 'direct' },
              script: `${probe}\n(async()=>{
                const article=document.querySelector('article'), header=article.querySelector('header');
                const permalink=article.querySelector('.permalink'), photo=article.querySelector('#desktopPhoto');
                const time=permalink.querySelector('time'), datetime=time.getAttribute('datetime');
                const original={header:[...header.childNodes],href:permalink.getAttribute('href'),
                  permalinkStyle:permalink.getAttribute('style'),style:photo.getAttribute('style')};
                const inbox=document.createElement('a');
                inbox.href='/direct/inbox/';inbox.textContent='Messages';
                inbox.style.cssText='position:fixed;top:0;left:0;display:block;width:72px;height:24px';
                const read=(stable=false)=>InstagramProbe.transportOwnershipSkipCheck('LoadingFixtureOne','loading_fixture',false,stable);
                const snapshot=()=>[article.outerHTML,location.href,scrollX,scrollY,window.desktopClicks];
                const unchanged=before=>snapshot().every((value,index)=>value===before[index]);
                try{
                  header.textContent='Author unavailable';
                  permalink.setAttribute('href',location.pathname);
                  permalink.style.cssText='position:absolute;top:64px;right:32px;width:180px;height:24px';
                  const signedOut=read();
                  document.body.append(inbox);
                  const before=snapshot();
                  const missing=await read(true);
                  const media=JSON.parse(InstagramProbe.transportMedia('LoadingFixtureOne','loading_fixture'));
                  const publication=JSON.parse(InstagramProbe.transportPublication('LoadingFixtureOne','loading_fixture'));
                  const preserved=unchanged(before);
                  const competing=permalink.cloneNode(true);competing.href='/p/OtherFixture/';permalink.after(competing);
                  const foreignPost=read();competing.remove();
                  permalink.setAttribute('href','/p/OtherFixture/');
                  const wrongPermalink=read();permalink.setAttribute('href',location.pathname);
                  header.setAttribute('aria-busy','true');const busy=read();header.removeAttribute('aria-busy');
                  time.setAttribute('datetime','invalid');const invalidTime=read();time.setAttribute('datetime',datetime);
                  time.setAttribute('aria-busy','true');const busyTime=read();time.removeAttribute('aria-busy');
                  const replacement=time.cloneNode(true), pendingReplacement=read(true);
                  time.replaceWith(replacement);const replacementStillQualifies=read();
                  const replaced=await pendingReplacement;replacement.replaceWith(time);
                  photo.style.visibility='hidden';const noReadyContent=read();
                  if(original.style===null)photo.removeAttribute('style');else photo.setAttribute('style',original.style);
                  const author=document.createElement('a');author.href='/foreign_fixture/';author.textContent='Foreign fixture';
                  const secondAuthor=author.cloneNode(true);secondAuthor.href='/second_fixture/';
                  const changing=read(true);header.append(author,secondAuthor);
                  const ambiguous=read(), changed=await changing;author.remove();secondAuthor.remove();
                  header.textContent='외 3명';const summary=read();
                  header.textContent='Loading';const skeleton=read();
                  header.textContent='Author unavailable';
                  const duplicate=article.cloneNode(true);article.after(duplicate);
                  const competingArticle=read();duplicate.remove();
                  return JSON.stringify({signedOut,missing,preserved,foreignPost,wrongPermalink,busy,noReadyContent,
                    invalidTime,busyTime,replacementStillQualifies,replaced,ambiguous,changed,summary,skeleton,
                    competingArticle,mediaRefused:media.kind==='loading',
                    publicationRefused:publication.kind==='loading'});
                }finally{
                  inbox.remove();header.replaceChildren(...original.header);permalink.setAttribute('href',original.href);
                  if(original.permalinkStyle===null)permalink.removeAttribute('style');
                  else permalink.setAttribute('style',original.permalinkStyle);
                  if(original.style===null)photo.removeAttribute('style');else photo.setAttribute('style',original.style);
                }
              })()`,
            }, 2));
            assert.deepEqual(result.semanticMissingAuthor, {
              signedOut: 'unavailable', missing: 'owner_missing', preserved: true,
              foreignPost: 'unavailable', wrongPermalink: 'unavailable', busy: 'unavailable',
              invalidTime: 'unavailable', busyTime: 'unavailable',
              replacementStillQualifies: 'owner_missing', replaced: 'unavailable',
              noReadyContent: 'unavailable', ambiguous: 'unavailable', changed: 'unavailable',
              summary: 'unavailable', skeleton: 'unavailable', competingArticle: 'unavailable',
              mediaRefused: true, publicationRefused: true,
            });
            result.semanticDiagnostics = JSON.parse(
              await invoke('evaluate', {
                script: `(()=>{
                const article=document.querySelector('article'),header=article.querySelector('header'),name=header.querySelector('a'),image=header.querySelector('img');
                const originalDOM=article.outerHTML,avatar=document.createElement('a'),metadata=document.createElement('a'),hidden=name.cloneNode(true);
                avatar.href=name.href;image.before(avatar);avatar.append(image);
                metadata.href='/reels/audio/123456789/';metadata.textContent='Audio';header.append(metadata);
                hidden.style.display='none';header.append(hidden);
                const observe=()=>{
                  const before=InstagramProbe.transportMedia('LoadingFixtureOne','loading_fixture',false,null,true),dom=article.outerHTML;
                  const snapshot=InstagramProbe.snapshot(),after=InstagramProbe.transportMedia('LoadingFixtureOne','loading_fixture',false,null,true);
                  const counts=Object.fromEntries(Object.entries(snapshot.diagnostics).filter(([key])=>key.startsWith('scopeSemantic')));
                  return {counts,unchanged:before===after&&dom===article.outerHTML,blocked:!!snapshot.blockReason,media:snapshot.media.length};
                };
                const duplicate=observe(),foreign=document.createElement('a');foreign.href='/foreign_owner/';foreign.textContent='foreign_owner';header.append(foreign);
                const conflict=observe();foreign.remove();
                const prefixed=document.createElement('a');prefixed.href='/foreign_owner/p/LoadingFixtureOne/';prefixed.style.display='none';article.append(prefixed);
                const rawOwner=observe();prefixed.remove();
                const overflow=document.createElement('div');for(let index=0;index<513;index++){const copy=metadata.cloneNode(true);copy.style.display='none';overflow.append(copy)}article.append(overflow);
                const capped=observe();overflow.remove();
                const originalQuery=article.querySelectorAll.bind(article);
                article.querySelectorAll=selector=>{if(selector==='header')throw new Error('observational failure');return originalQuery(selector)};
                let failed;try{failed=observe()}finally{delete article.querySelectorAll}
                avatar.before(image);avatar.remove();metadata.remove();hidden.remove();
                return JSON.stringify({duplicate,conflict,rawOwner,capped,failed,restored:article.outerHTML===originalDOM});
              })()`,
              }),
            );
            const semantic = result.semanticDiagnostics;
            assert.equal(semantic.restored, true);
            for (const entry of [
              semantic.duplicate,
              semantic.conflict,
              semantic.rawOwner,
              semantic.capped,
              semantic.failed,
            ]) {
              assert.equal(entry.unchanged, true);
              assert.equal(entry.counts.scopeSemanticAttempted, 1);
              assert.equal(Object.keys(entry.counts).length, 10);
              assert.equal(
                entry.counts.scopeSemanticSummaryRefusal,
                entry === semantic.conflict ? 3 : 4,
              );
              assert(
                Object.values(entry.counts).every(
                  (value) => Number.isSafeInteger(value) && value >= 0 && value <= 513,
                ),
              );
            }
            assert.deepEqual(semantic.duplicate.counts, {
              scopeSemanticAttempted: 1,
              scopeSemanticHeaderCount: 1,
              scopeSemanticRenderedLinks: 3,
              scopeSemanticProfileTargets: 1,
              scopeSemanticTextProfileLinks: 1,
              scopeSemanticAvatarLinks: 1,
              scopeSemanticImages: 1,
              scopeSemanticPrefixedOwners: 1,
              scopeSemanticCapped: 0,
              scopeSemanticSummaryRefusal: 4,
            });
            assert.equal(semantic.duplicate.blocked, false);
            assert.equal(semantic.duplicate.media, 1);
            assert.equal(semantic.conflict.counts.scopeSemanticRenderedLinks, 4);
            assert.equal(semantic.conflict.counts.scopeSemanticProfileTargets, 2);
            assert.equal(semantic.conflict.counts.scopeSemanticTextProfileLinks, 2);
            assert.equal(semantic.conflict.blocked, true);
            assert.equal(semantic.conflict.media, 0);
            assert.equal(semantic.rawOwner.counts.scopeSemanticPrefixedOwners, 2);
            assert.equal(semantic.capped.counts.scopeSemanticCapped, 1);
            assert.equal(semantic.failed.counts.scopeSemanticCapped, 1);
          }
          const facts = `(()=>{
            const snapshot=InstagramProbe.snapshot(),media=JSON.parse(InstagramProbe.transportMedia('LoadingFixtureOne',${JSON.stringify(selected)},false,null,true));
            const proof=window.preparationProof,row=document.querySelector('.authorRow').getBoundingClientRect();
            return {y:scrollY,viewport:innerHeight,layoutViewport:document.documentElement.clientHeight,rowTop:Math.round(row.top),rowBottom:Math.round(row.bottom),candidateCount:snapshot.media.length,splitAccepted:snapshot.diagnostics.scopeSplitAccepted,kind:media.kind,reason:media.reason||'none',diagnosticReason:media.diagnostic?.reason||'none',next:media.next===true,proofSame:document===proof.document&&document.querySelector('.card')===proof.card&&document.querySelector('.authorRow')===proof.row&&document.querySelector('.authorRow a')===proof.name&&document.querySelector('#desktopPhoto')===proof.photo&&proof.photo.currentSrc===proof.source,scrolls:window.preparationScrolls,clicks:window.desktopClicks};
          })()`;
          const observed = {
            name: scenario.name,
            before: JSON.parse(await invoke('evaluate', { script: facts })),
          };
          result.preparation.push(observed);
          assert.equal(observed.before.viewport, scenario.height);
          assert.equal(observed.before.y, 0);
          assert.equal(observed.before.candidateCount, scenario.name === 'split-feasible' ? 0 : 1);
          assert.equal(observed.before.reason, 'carousel_control_not_visible');
          observed.acknowledgement = await invoke('evaluate', {
            script: `InstagramProbe.transportPrepareMedia('LoadingFixtureOne',${JSON.stringify(selected)},false,null)`,
          });
          observed.after = JSON.parse(await invoke('evaluate', { script: facts }));
          assert.equal(observed.acknowledgement, scenario.expected);
          assert.equal(observed.after.proofSame, true);
          assert.equal(observed.after.candidateCount, scenario.name === 'split-feasible' ? 0 : 1);
          assert.equal(observed.after.clicks, 0);
          if (scenario.expected === 'not_visible') {
            assert.equal(observed.after.y, 0, 'refused reveal must preserve the original offset');
            assert.equal(observed.after.scrolls, 0);
            assert.equal(observed.after.reason, 'carousel_control_not_visible');
          } else {
            assert(observed.after.y > 0);
            assert.equal(observed.after.scrolls, 1);
            assert.equal(observed.after.kind, 'photo');
            assert.equal(observed.after.next, true);
            if (scenario.name !== 'article') {
              assert(observed.after.rowBottom > 1);
              assert(observed.after.y < 80, 'split reveal uses a bounded edge adjustment');
              assert.equal(
                observed.after.splitAccepted,
                scenario.name === 'split-feasible' ? 0 : 1,
              );
            } else {
              assert(observed.after.rowBottom < 0);
              assert.equal(observed.after.splitAccepted, 0);
            }
          }
        }
        result.preparationPresentation = {
          hidden: !window.isVisible(),
          minimized: window.isMinimized(),
          focused: window.isFocused(),
          anyFocusedWindow: BrowserWindow.getFocusedWindow() !== null,
          focusEvents,
        };
        assert.deepEqual(result.preparationPresentation, {
          hidden: true,
          minimized: true,
          focused: false,
          anyFocusedWindow: false,
          focusEvents: 0,
        });
      } else if (caseName === 'carousel-reload') {
        const carouselState = `(()=>({document:Number(document.querySelector('article').dataset.document),activeSlides:Array.from(document.querySelectorAll('[data-slide]')).filter(el=>!el.hidden&&el.getClientRects().length>0).map(el=>Number(el.dataset.slide)),query:location.search}))()`;
        result.beforeReload = JSON.parse(await invoke('evaluate', { script: carouselState }));
        assert.deepEqual(result.beforeReload, {
          document: 1,
          activeSlides: [2],
          query: '?img_index=2',
        });
        assert.equal(contents.getURL(), queriedPost);
        const canonicalCommitted = deferred(),
          canonicalFinished = deferred();
        contents.once('did-navigate', (_event, url) => {
          if (url === post) canonicalCommitted.resolve();
        });
        contents.once('did-finish-load', () => canonicalFinished.resolve());
        result.stage = 'canonical-carousel-reload';
        try {
          result.reloadAcknowledgement = await invoke('reload', { url: post }, 3);
        } catch (error) {
          result.postRequests = postRequests;
          result.rendererGone = rendererGone;
          result.reloadFault = error.code;
          result.reloadPresentation = {
            minimized: window.isMinimized(),
            focused: window.isFocused(),
            focusEvents,
          };
          throw error;
        }
        assert.equal(result.reloadAcknowledgement, 'reload_scheduled');
        await deadline(
          Promise.all([canonicalCommitted.promise, canonicalFinished.promise]),
          5000,
          'canonical carousel commit',
        );
        result.stage = 'canonical-carousel-readiness';
        result.afterReloadReadiness = [];
        for (let index = 0; index < 2; index++) {
          const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
          result.afterReloadReadiness.push({
            route_matches: status.origin + status.path === post,
            document_loading: status.ready === 'loading',
            has_main: status.hasMain,
            has_article: status.hasArticle,
          });
        }
        result.afterReload = JSON.parse(await invoke('evaluate', { script: carouselState }));
        result.postRequests = postRequests;
        result.reloadPresentation = {
          minimized: window.isMinimized(),
          focused: window.isFocused(),
          focusEvents,
        };
        assert.deepEqual(result.afterReload, { document: 2, activeSlides: [1], query: '' });
        assert.equal(contents.getURL(), post);
        assert(
          result.afterReloadReadiness.every(
            (status) =>
              status.route_matches &&
              !status.document_loading &&
              status.has_main &&
              status.has_article,
          ),
        );
        assert.equal(postRequests, 2);
        assert.equal(window.isMinimized(), true);
        assert.equal(window.isFocused(), false);
        assert.equal(focusEvents, 0);
      }
    } else if (caseName === 'uncommitted') {
      const observe = async () => {
        const started = performance.now();
        const status = JSON.parse(await invoke('evaluate', { script: statusScript }));
        const routeMatches = status.origin + status.path === profile;
        return {
          milliseconds: Math.round(performance.now() - started),
          route_matches: routeMatches,
          document_loading: status.ready === 'loading',
          has_main: status.hasMain,
          has_article: status.hasArticle,
          admitted: routeMatches && status.ready !== 'loading' && status.hasMain,
          native_loading: browser.contents.isLoadingMainFrame(),
          contents_url_empty: browser.contents.getURL() === '',
          profile_response_held: !released,
        };
      };
      await deadline(profileRequested.promise, 5000, 'profile request callback');
      result.profileRequestObserved = true;
      result.stage = 'held-status';
      await new Promise((resolve) => setTimeout(resolve, 75));
      assert.equal(initialNavigationAcknowledged, false);
      await assert.rejects(invoke('evaluate', { script: statusScript }), { code: 'busy' });
      assert.equal(released, false);
      assert.equal(
        result.navigationEvents.some((event) => event.event === 'commit'),
        false,
      );
      result.uncommittedAcknowledged = initialNavigationAcknowledged;
      result.uncommittedReadRefused = true;
      result.stage = 'release-profile';
      release();
      assert.equal(await deadline(initialNavigation, 5000, 'profile acknowledgment'), 'started');
      await deadline(Promise.all([committed.promise, finished.promise]), 5000, 'profile commit');
      result.stage = 'committed-status';
      result.afterCommit = [await observe(), await observe()];
      for (const status of result.afterCommit) {
        assert.equal(status.route_matches, true);
        assert.equal(status.document_loading, false);
        assert.equal(status.has_main, true);
        assert.equal(status.admitted, true);
      }
    } else {
      await deadline(Promise.all([committed.promise, requested.promise]), 5000, 'fixture commit');
      assert.equal(browser.contents.getURL(), profile);
      assert.equal(browser.contents.isLoadingMainFrame(), true);
      assert.equal(released, false);
      assert.equal(window.isVisible(), false);
      assert.equal(window.isFocused(), false);
      assert.equal(
        patches.some((patch) => patch.loading === true),
        true,
      );

      // Public main-frame execution reads the exact committed, parser-blocked document.
      const frameStarted = performance.now();
      result.stage = 'frame-read';
      const readFrame = async () => {
        const read = await browser.contents.mainFrame.executeJavaScript(script, false);
        // Committed, but a slow computer has not parsed the first part yet.
        return read?.marker === expectedFacts.marker ? read : (await new Promise((next) => setTimeout(next, 20)), readFrame());
      };
      const frame = await deadline(readFrame(), 750, 'main frame execution');
      result.frameMilliseconds = Math.round(performance.now() - frameStarted);
      assert.deepEqual(frame, expectedFacts);
      assert.equal(browser.contents.isLoadingMainFrame(), true);
      assert.equal(released, false);

      const started = performance.now();
      result.stage = 'adapter-read';
      try {
        result.adapter = JSON.parse(await invoke('evaluate', { script }));
        result.adapterOutcome = 'ready';
      } catch (error) {
        // Keep only the adapter's closed fault code, never an exception chain.
        assert(['timeout', 'navigation_failed', 'cancelled', 'stale_session'].includes(error.code));
        result.adapterOutcome = error.code;
      }
      result.adapterMilliseconds = Math.round(performance.now() - started);
      result.frame = frame;
      result.resourceHeldThroughEvaluation = !released;
    }
    result.rendererGone = rendererGone;
    result.deniedRequests = denied;
    result.electron = process.versions.electron;
    result.chromium = process.versions.chrome;
    result.windowHidden = !window.isVisible() && !window.isFocused();
  } catch (error) {
    if (coldInitialization && error instanceof assert.AssertionError) {
      const line = /navigation-loading\.mjs:(\d+):/.exec(error.stack ?? '');
      result.coldAssertion = {
        sourceLine: line ? Number(line[1]) : null,
        actual: ['boolean', 'number'].includes(typeof error.actual) ? error.actual : null,
        expected: ['boolean', 'number'].includes(typeof error.expected) ? error.expected : null,
      };
    }
    if (caseName === 'direct-worklist' && contents && !contents.isDestroyed())
      result.directFailureContext = {
        loading: contents.isLoadingMainFrame(),
        initialRoute: contents.getURL() === post,
        nextRoute: contents.getURL() === nextPost,
        document: browser?.document,
        generation: browser?.generation,
        open: browser?.open,
      };
    if (['timeout', 'navigation_failed', 'cancelled', 'stale_session'].includes(error.code))
      result.adapterFault = error.code;
    result.failure = error instanceof assert.AssertionError ? 'assertion' : 'fixture';
  } finally {
    result.failedStage = result.failure ? result.stage : undefined;
    result.stage = 'cleanup';
    release?.();
    if (browser) {
      await browser.endInvocation();
      if (coldInitialization) result.observerReleased = !contents.debugger.isAttached() &&
        contents.debugger.listenerCount('message') === 0 &&
        contents.debugger.listenerCount('detach') === 0;
      browser.dispose();
    }
    if (window && !window.isDestroyed()) window.destroy();
    if (isolated) {
      await deadline(isolated.closeAllConnections(), 2000, 'connection cleanup');
      if (networkFixture) isolated.setCertificateVerifyProc(null);
      else isolated.protocol.unhandle('https');
      isolated.webRequest.onBeforeRequest(null);
    }
    if (control) {
      await deadline(control.closeAllConnections(), 2000, 'control connection cleanup');
      control.protocol.unhandle('app');
      control.webRequest.onBeforeRequest(null);
    }
    result.closed = (!window || window.isDestroyed()) && (!contents || contents.isDestroyed());
    result.stage = 'closed';
    await writeFile(join(harness, 'result.json'), JSON.stringify(result), { mode: 0o600 });
    clearTimeout(watchdog);
    app.exit(result.failure ? 1 : 0);
  }
}

if (process.versions.electron) {
  const electron = await import('electron');
  // Electron emits ready only after its entry module finishes evaluating.
  void electronCase(electron);
} else {
  const { test: run } = await import('node:test');
  const { assertPrivate } = await import('./system.mjs');
  // Real windows: macOS and Windows have a desktop. On Linux a test server for windows and a
  // window manager have to be there, so it is asked for:
  //   MUSELENS_NAVIGATION_LOADING=1 xvfb-run -a sh -c 'openbox & node --test tests/host/navigation-loading.test.mjs'
  const linux = process.platform === 'linux';
  const test = !linux || process.env['MUSELENS_NAVIGATION_LOADING'] ? run : run.skip;
  // Windows has it only as a part of Git.
  const openssl = process.platform === 'win32' ? join(process.env['ProgramFiles'], 'Git', 'usr', 'bin', 'openssl.exe') : '/usr/bin/openssl';
  async function runCase(t, caseName) {
    const parent = await realpath(
      process.env['MUSELENS_NAVIGATION_LOADING_TEST_ROOT'] ?? homedir(),
    );
    const harness = await realpath(
      await mkdtemp(join(parent, 'muselens-navigation-loading-test-')),
    );
    await chmod(harness, 0o700);
    let child, closed, loopback;
    try {
      const info = await lstat(harness);
      assert(info.isDirectory() && !info.isSymbolicLink());
      assertPrivate(info);
      const { build } = await import('esbuild');
      const compiled = await build({
        stdin: {
          contents:
            "export { BrowserHost } from './src/host/browser.ts'; export { NavigationRateLimitObserver } from './src/host/rate-limit-response.ts'; export { request as requestFrame } from './src/host/protocol.ts';",
          resolveDir: sourceRoot,
          sourcefile: 'navigation-loading-entry.ts',
          loader: 'ts',
        },
        outfile: join(harness, 'browser.mjs'),
        bundle: true,
        platform: 'node',
        format: 'esm',
        target: 'node24',
        external: ['electron'],
        logLevel: 'silent',
      });
      assert.equal(compiled.warnings.length, 0);
      for (const name of ['userData', 'sessionData', 'crashes', 'logs', 'tmp'])
        await mkdir(join(harness, name), { mode: 0o700 });
      await mkdir(join(harness, 'sessionData', 'Shared Dictionary', 'cache'), {
        mode: 0o700,
        recursive: true,
      });
      const environment = {
        ...process.env,
        MUSELENS_NAVIGATION_LOADING_HARNESS: harness,
        MUSELENS_NAVIGATION_LOADING_CASE: caseName,
        TMPDIR: join(harness, 'tmp'),
      };
      delete environment.ELECTRON_RUN_AS_NODE;
      delete environment.NODE_OPTIONS;
      let loopbackRequests = 0;
      if ([networkRateLimitCase,membershipNetworkCase,...coldInitializationCases].includes(caseName)) {
        const key = join(harness, 'loopback-key.pem');
        const cert = join(harness, 'loopback-cert.pem');
        const config = join(harness, 'loopback-openssl.cnf');
        await writeFile(
          config,
          '[req]\ndistinguished_name=dn\nx509_extensions=server\n[dn]\nCN=www.instagram.com\n[server]\nsubjectAltName=DNS:www.instagram.com\n',
          { mode: 0o600 },
        );
        execFileSync(
          openssl,
          [
            'req',
            '-batch',
            '-x509',
            '-nodes',
            '-newkey',
            'rsa:2048',
            '-sha256',
            '-days',
            '1',
            '-subj',
            '/CN=www.instagram.com',
            '-config',
            config,
            '-keyout',
            key,
            '-out',
            cert,
          ],
          { timeout: 5000, stdio: ['ignore', 'pipe', 'pipe'] },
        );
        const certBytes = await readFile(cert);
        loopback = createServer({ key: await readFile(key), cert: certBytes }, (request, response) => {
          loopbackRequests++;
          if (
            request.method !== 'GET' ||
            request.headers.host !== 'www.instagram.com' ||
            (coldInitializationCases.includes(caseName) ? request.url !== new URL(post).pathname :
              caseName === networkRateLimitCase ? request.url !== new URL(post).pathname :
              ![new URL(post).pathname,'/p/Membership404/','/p/Membership410/','/p/Membership429/','/p/Membership500/','/p/MembershipLogin/','/accounts/login/'].includes(request.url))
          ) {
            response.writeHead(404).end();
            return;
          }
          if (coldInitializationCases.includes(caseName)) {
            response.writeHead(200, {
              'Cache-Control': 'no-store',
              'Content-Security-Policy': "default-src 'none'",
              'Content-Type': 'text/html; charset=utf-8',
            }).end('<!doctype html><meta charset="utf-8"><title>Cold profile fixture</title><main>Isolated persistent profile</main>');
            return;
          }
          if (caseName === membershipNetworkCase) {
            if (request.url === '/p/MembershipLogin/') {
              response.writeHead(302,{'Location':'/accounts/login/','Cache-Control':'no-store'}).end();return;
            }
            const status = request.url === new URL(post).pathname || request.url === '/accounts/login/' ? 200 : Number(/Membership(\d+)/.exec(request.url)[1]);
            const canonical=`https://www.instagram.com${request.url}`;
            response.writeHead(status,{'Cache-Control':'no-store','Content-Type':'text/html; charset=utf-8',
              'Content-Security-Policy':"default-src 'none'; style-src 'unsafe-inline'"}).end(
              request.url === '/accounts/login/' ? '<!doctype html><main><input type="password"></main>' :
              `<!doctype html>${status===200 ? `<link rel="canonical" href="${canonical}">` : ''}<style>nav,main,article,header,a,time{display:block;min-height:24px}article{height:300px}</style><nav><a href="/direct/inbox/">Inbox</a></nav><main>${status===200 ? `<article><header><a href="/loading_fixture/">loading_fixture</a></header><a href="${canonical}"><time datetime="2026-01-01T00:00:00.000Z">January 1</time></a></article>` : status===429 ? 'Try again later' : 'Sorry, this page is unavailable.'}</main>`);
            return;
          }
          response
            .writeHead(429, {
              'Cache-Control': 'no-store',
              'Content-Security-Policy': "default-src 'none'",
              'Content-Type': 'text/html; charset=utf-8',
              'Retry-After': '90',
            })
            .end('<!doctype html><html><head></head><body></body></html>');
        });
        await once(loopback.listen(0, '127.0.0.1'), 'listening');
        environment.MUSELENS_NAVIGATION_LOADING_TLS_PORT = String(loopback.address().port);
        environment.MUSELENS_NAVIGATION_LOADING_TLS_CERT = new X509Certificate(
          certBytes,
        ).fingerprint256;
      }
      const electron = join(sourceRoot, 'node_modules/electron/dist', { darwin: 'Electron.app/Contents/MacOS/Electron', win32: 'electron.exe' }[process.platform] ?? 'electron');
      child = spawn(
        electron,
        [
          ...(process.platform === 'linux' ? ['--no-sandbox'] : []),
          `--user-data-dir=${join(harness, 'userData')}`,
          `--crash-dumps-dir=${join(harness, 'crashes')}`,
          `--log-file=${join(harness, 'logs', 'chromium.log')}`,
          fileURLToPath(import.meta.url),
        ],
        { cwd: harness, env: environment, stdio: ['ignore', 'pipe', 'pipe'] },
      );
      let output = '';
      for (const stream of [child.stdout, child.stderr])
        stream.on('data', (chunk) => {
          output += chunk.toString('utf8');
          if (Buffer.byteLength(output) > 65_536) child.kill('SIGTERM');
        });
      closed = new Promise((resolve, reject) => {
        child.once('error', reject);
        child.once('close', (code, signal) => resolve({ code, signal }));
      });
      const exit = await deadline(closed, caseName === summaryCase ? 40_000 : 25_000, 'Electron exit');
      if (output.trim()) t.diagnostic(`Electron output: ${output.trim()}`);
      const result = JSON.parse(await readFile(join(harness, 'result.json'), 'utf8'));
      t.diagnostic(JSON.stringify(result));
      assert.deepEqual(exit, { code: 0, signal: null });
      const own = output.split('\n').filter((line) => !systemNoise.some((noise) => noise.test(line))).join('\n').trim();
      assert.equal(own, '', 'isolated Electron emits no warnings or errors');
      assert.equal(result.failure, undefined);
      assert.equal(result.closed, true);
      assert.equal(result.electron, '45.2.1');
      if (
        !historyCase(caseName) &&
        ![
          'minimized',
          hiddenViewMinimizedCase,
          ...coldInitializationCases,
          'carousel-reload',
          'scroll',
          'shared-canonical',
          summaryCase,
          'settlement',
          'direct-worklist',
          'replacement-direct',
          'http-rate-limit',
          networkRateLimitCase,
          membershipNetworkCase,
          'profile-commit',
        ].includes(caseName)
      )
        assert.equal(result.windowHidden, true);
      assert.equal(
        result.rendererGone,
        caseName === 'profile-commit'
          ? 3 - result.neverBegan
          : caseName === 'direct-worklist'
            ? 2
            : ['settlement', 'replacement-direct'].includes(caseName)
              ? 1
              : 0,
      );
      if (coldInitializationCases.includes(caseName)) {
        const blank = caseName === 'cold-persistent-local-blank';
        assert.equal(loopbackRequests, 1);
        assert.equal(result.initialURLEmpty, true);
        assert.equal(result.sessionPersistent, true);
        assert.equal(result.sessionStorageOwned, true);
        assert.equal(result.localBlankCommitted, blank);
        assert.deepEqual(result.beforeOwnedNavigation, {
          document: blank ? 1 : 0,
          urlEmpty: !blank,
          localBlank: blank,
          profileRequests: 0,
          minimized: true,
          focused: false,
          focusEvents: 0,
        });
        assert.equal(result.preEntryStatus.code, blank ? 'accepted' : 'navigation_failed');
        assert.equal(result.preEntryStatus.replacements, blank ? 0 : 1);
        assert.equal(result.preEntryStatus.quarantined, false);
        assert(result.preEntryStatus.elapsedMs < 750);
        assert.deepEqual(result.beforeDirectPost, {
          generation: blank ? 1 : 2,
          document: 1,
          urlEmpty: !blank,
          localBlank: blank,
          profileRequests: 0,
          postRequests: 0,
        });
        const outcome = result.coldInitialization;
        assert.equal(outcome.acknowledged, true);
        assert.equal(outcome.document, 2);
        assert.equal(outcome.httpStatus, 200);
        assert.equal(outcome.contentsRetained, true);
        assert.equal(outcome.viewRetained, true);
        assert.equal(outcome.boundsRetained, true);
        assert.equal(outcome.nativeViewVisible, true);
        assert.equal(outcome.profileRequests, 0);
        assert.equal(outcome.postRequests, 1);
        assert.equal(outcome.network.requestObserved, true);
        assert.equal(outcome.network.responseObserved, true);
        assert.equal(outcome.minimized, true);
        assert.equal(outcome.focused, false);
        assert.equal(outcome.anyFocusedWindow, false);
        assert.equal(outcome.focusEvents, 0);
        assert.equal(outcome.restored, false);
        assert.equal(result.observerReleased, true);
        assert.deepEqual(result.coldCommands, blank
          ? ['begin', 'evaluate', 'navigate', 'close']
          : ['begin', 'evaluate', 'replace', 'navigate', 'close']);
        assert.equal(result.deniedRequests, 0);
        assert.deepEqual(result.navigationEvents, [
          {event: 'start', requestedProfile: false},
          {event: 'commit', requestedProfile: false},
        ]);
      } else if (caseName === membershipNetworkCase) {
        assert.equal(loopbackRequests,7);
        assert.deepEqual(result.membershipBindings.map(value=>value.status),[200,404,410]);
        assert.equal(result.membershipMetadata.length,101);
        assert.deepEqual(result.membershipPresentation,{minimized:true,focused:false,focusEvents:0});
      } else if (caseName === networkRateLimitCase) {
        assert.equal(loopbackRequests, 1);
        assert.equal(result.loopback429, 'network');
        assert.deepEqual(result.loopbackPresentation, {
          minimized: true,
          focused: false,
          focusEvents: 0,
        });
      } else if (caseName === 'profile-commit') {
        assert.equal(result.retainedRestriction, 'rate_limited');
        assert.deepEqual(result.profileHeld, { acknowledged: false, retainedRoute: true });
        assert.deepEqual(result.profileFresh, {
          state: 'ok',
          loading: true,
          routeMatches: true,
          nativeLoading: true,
          requests: 1,
        });
        assert.deepEqual(result.profileRedirects, [
          { expected: 'rate_limited', state: 'rate_limited' },
          { expected: 'login', state: 'login' },
          { expected: 'challenge', state: 'challenge' },
        ]);
        assert.deepEqual(result.profileFailures, [
          { kind: 'timeout', code: 'timeout' },
          { kind: 'cancelled', code: 'cancelled' },
          { kind: 'stale_context', code: 'timeout' },
        ]);
        assert.equal(result.profileCommitRequests, 7);
        assert.equal(result.profileCommands.filter((op) => op === 'navigate').length, 8);
        assert.equal(result.profileCommands.filter((op) => op === 'reload').length, 0);
        assert.deepEqual(result.profilePresentation, {
          minimized: true,
          focused: false,
          focusEvents: 0,
        });
        assert.equal(result.deniedRequests, 0);
      } else if (caseName === 'http-rate-limit') {
        assert.equal(result.http200.state, 'ok');
        assert.equal(result.http429.state, 'rate_limited');
        assert.equal(result.http429.timing.status, 429);
        assert.equal(result.staleSPA.state, 'ok');
        assert.equal(result.staleSPA.timing.routeMatches, false);
        assert.deepEqual(result.ratePresentation, {
          minimized: true,
          focused: false,
          focusEvents: 0,
        });
        assert.equal(result.deniedRequests, 0);
      } else if (caseName === 'replacement-direct') {
        assert.equal(result.replacementInitiallyUnloaded, true);
        assert.equal(result.replacementOldContentsDestroyed, true);
        assert.equal(result.replacementDirectCommands[0].op, 'navigate');
        assert(result.replacementDirectCommands.every((command) => command.generation === 2));
        assert.deepEqual(result.replacementFirstRead, {
          beforeCommit: false,
        });
        assert.equal(result.replacementDelayedTargetResponses, 1);
        for (const samples of Object.values(result.replacementDirectReadiness)) {
          assert(samples.length >= 2);
          assert(
            samples
              .slice(-2)
              .every(
                (sample) =>
                  sample.routeMatches && !sample.loading && (sample.hasMain || sample.hasArticle),
              ),
          );
        }
        assert.equal(
          result.replacementDirectCommands.filter((command) => command.op === 'reload').length,
          0,
        );
        assert.deepEqual(result.replacementDirectState.activeSlides, [1]);
        assert.equal(result.replacementDirectState.query, '');
        assert.equal(result.replacementDirectState.fixtureOwnerMatches, true);
        assert.equal(result.replacementDirectState.canonicalMatches, true);
        assert.equal(result.replacementDirectProfileRequests, 0);
        assert(
          result.replacementDirectBounds.width > 0 && result.replacementDirectBounds.height > 0,
        );
        assert.deepEqual(result.replacementDirectPresentation, {
          minimized: true,
          focused: false,
          focusEvents: 0,
        });
        assert.equal(result.deniedRequests, 0);
      } else if (caseName === 'direct-worklist') {
        assert.equal(result.directProfileRequests, 0);
        assert.equal(result.directSameContents, true);
        assert.equal(result.directGeneration, 1);
        assert.equal(result.directStaleRefused, true);
        assert.equal(result.directWrongRouteMatches, false);
        assert.deepEqual(result.directEntryRequests, [1, 1]);
        assert.equal(result.directDelayedOldFinishRefused, true);
        assert.equal(result.directInteractiveOwnership, true);
        assert.deepEqual(result.directRedirectStates, ['login', 'challenge']);
        assert.equal(result.directRateLimit, 'rate_limited');
        assert.equal(result.ownershipDocument, true);
        assert.equal(result.directCancelledRefused, true);
        assert.equal(result.directOldViewEventsRefused, true);
        assert.equal(result.directTimeoutRefused, true);
        assert.equal(result.directPrior.query, '?img_index=2');
        assert.deepEqual(result.directPrior.activeSlides, [2]);
        for (const facts of [result.directNext, result.directReset]) {
          assert.equal(facts.query, '');
          assert.deepEqual(facts.activeSlides, [1]);
          assert.equal(facts.y, 0);
          assert(facts.width > 0 && facts.height > 0);
        }
        assert(result.directNext.document > result.directPrior.document);
        assert(result.directReset.document > result.directNext.document);
        assert.deepEqual(result.directPresentation, {
          minimized: true,
          focused: false,
          focusEvents: 0,
        });
        assert.equal(result.deniedRequests, 0);
      } else if (caseName === 'settlement') {
        assert.equal(result.readFault, 'timeout');
        assert.equal(result.deadReadFault, 'navigation_failed');
        assert.equal(result.settledQuarantine, false);
        assert.equal(result.oldContentsDestroyed, true);
        assert.equal(result.replacementReadiness.length, 2);
        assert(
          result.replacementReadiness.every(
            (facts) => facts.exactProfile && facts.ready && facts.hasMain,
          ),
        );
        assert.equal(result.anchorAcknowledgement, 'clicked');
        assert.deepEqual(result.replacementPost, {
          exactPost: true,
          ready: true,
          hasArticle: true,
        });
        assert.deepEqual(result.settlementPresentation, {
          minimized: true,
          focused: false,
          focusEvents: 0,
        });
        assert.equal(result.deniedRequests, 0);
      } else if (historyCase(caseName)) {
        assert.equal(result.anchorAcknowledgement, 'clicked');
        assert.equal(result.reloadAcknowledgement, 'reload_scheduled');
        assert.equal(result.historyAcknowledgement, 'back_started');
        assert.equal(
          result.historyRoundTrip.afterReload.count,
          result.historyRoundTrip.afterClick.count,
        );
        assert.equal(
          result.historyRoundTrip.afterReload.index,
          result.historyRoundTrip.afterClick.index,
        );
        assert.deepEqual(result.historyRoundTrip.afterReload.entries, [
          'profile',
          'canonical_post',
        ]);
        assert.equal(
          result.historyRoundTrip.afterBack.route,
          'profile',
          'one Back must return to the owned profile',
        );
        assert.equal(result.historyRoundTrip.afterBack.index, 0);
        assert.equal(result.historyRoundTrip.returnKind, 'reconstructed_grid');
      } else if (caseName === 'committed') {
        assert.equal(result.resourceHeldThroughEvaluation, true);
        assert.deepEqual(result.frame, expectedFacts);
        assert.equal(result.adapterOutcome, 'ready');
        assert.deepEqual(result.adapter, expectedFacts);
        assert(result.adapterMilliseconds < 750);
      } else if (caseName === 'uncommitted') {
        assert.equal(result.initialURLEmpty, true);
        assert.equal(result.profileRequestObserved, true);
        assert.equal(result.uncommittedAcknowledged, false);
        assert.equal(result.uncommittedReadRefused, true);
        assert.equal(result.afterCommit.length, 2);
        assert(
          result.afterCommit.every((status) => status.admitted && !status.profile_response_held),
        );
        assert.equal(result.navigationEvents.filter((event) => event.event === 'start').length, 1);
        assert.equal(result.navigationEvents.filter((event) => event.event === 'commit').length, 1);
        assert.equal(
          result.navigationEvents.some((event) => event.event === 'fail'),
          false,
        );
      } else if (caseName === summaryCase) {
        assert.equal(result.anchorAcknowledgement, 'clicked');
        assert.equal(result.summaryQualified, true);
        assert.deepEqual(result.summaryOpenWindow.filter(({ variant }) => variant !== 'short_deadline'), [
          { variant: 'late', stage: 'resolved' },
          { variant: 'transient_overlap', stage: 'resolved' },
          { variant: 'persistent_overlap', stage: 'popup_not_recognized' },
          { variant: 'already_expired', stage: 'preclose_deadline' },
        ]);
        assert.equal(result.summaryOpenWindow.length, 5);
      } else if (caseName === 'anchor') {
        assert.equal(result.anchorRead, 'found');
        assert.equal(result.anchorAcknowledgement, 'clicked');
        assert.equal(result.anchorAcknowledgementFault, undefined);
        assert(result.anchorMilliseconds < 750);
        assert.equal(result.postRequests, 1);
        assert.equal(result.postReadiness.length, 2);
        assert(
          result.postReadiness.every(
            (status) =>
              status.route_matches &&
              !status.document_loading &&
              status.has_main &&
              status.has_article,
          ),
        );
        assert.equal(
          result.navigationEvents.filter(
            (event) => event.event === 'commit' && !event.requestedProfile,
          ).length,
          1,
        );
        assert.equal(
          result.navigationEvents.some((event) => event.event === 'fail'),
          false,
        );
      } else if (caseName === 'split-next') {
        assert.equal(result.anchorRead, 'found');
        assert.equal(result.anchorAcknowledgement, 'clicked');
        assert.equal(result.preparation.length, 5);
        assert(Object.values(result.scopedPublication).every((value) => value === true));
        assert.equal(result.semanticDiagnostics.restored, true);
        assert.equal(result.semanticMissingAuthor.missing, 'owner_missing');
        assert.equal(result.semanticMissingAuthor.changed, 'unavailable');
        assert.deepEqual(
          result.preparation.map((entry) => entry.acknowledgement),
          ['not_visible', 'revealed', 'revealed', 'revealed', 'not_visible'],
        );
        assert(
          result.preparation.every(
            (entry) =>
              entry.after.candidateCount === (entry.name === 'split-feasible' ? 0 : 1) &&
              entry.after.proofSame,
          ),
        );
        assert.equal(result.preparation[0].after.y, 0);
        assert.equal(result.preparation[4].after.y, 0);
        assert.deepEqual(result.preparationPresentation, {
          hidden: true,
          minimized: true,
          focused: false,
          anyFocusedWindow: false,
          focusEvents: 0,
        });
        assert.equal(result.deniedRequests, 0);
      } else if (caseName === 'carousel-reload') {
        assert.equal(result.anchorRead, 'found');
        assert.equal(result.anchorAcknowledgement, 'clicked');
        assert(
          result.postReadiness.every(
            (status) =>
              status.route_matches &&
              !status.document_loading &&
              status.has_main &&
              status.has_article,
          ),
        );
        assert.deepEqual(result.beforeReload, {
          document: 1,
          activeSlides: [2],
          query: '?img_index=2',
        });
        assert.equal(result.reloadAcknowledgement, 'reload_scheduled');
        assert.equal(result.reloadFault, undefined);
        assert.deepEqual(result.afterReload, { document: 2, activeSlides: [1], query: '' });
        assert.equal(result.afterReloadReadiness.length, 2);
        assert(
          result.afterReloadReadiness.every(
            (status) =>
              status.route_matches &&
              !status.document_loading &&
              status.has_main &&
              status.has_article,
          ),
        );
        assert.equal(result.postRequests, 2);
        assert.deepEqual(result.reloadPresentation, {
          minimized: true,
          focused: false,
          focusEvents: 0,
        });
      } else if (caseName === 'shared-canonical') {
        assert.equal(result.associationProvided, true);
        assert.equal(result.sharedOwnershipSkip, 'possible_collaborator');
        assert.equal(result.sharedCanonical.kind, 'photo');
        assert.equal(result.sharedCanonical.selectedOwnerOnly, true);
        assert.equal(result.sharedNext, 'clicked');
        assert.deepEqual(result.sharedFinal, {
          photo: true,
          next: false,
          sourceChanged: true,
          selectedOwnerOnly: true,
          clicks: 1,
        });
        assert.equal(result.sharedRefusals.length, 18);
        assert(result.sharedRefusals.every((facts) => facts.refused));
        assert.deepEqual(result.sharedManual, { blocked: true, count: 0 });
        assert.deepEqual(
          result.primaryProofs.map(({ name, next, final }) => [name, next, final]),
          [
            ['primary_pair', 'clicked', result.sharedFinal],
            ['sponsored_primary', 'clicked', result.sharedFinal],
          ],
        );
        assert.equal(result.primaryRefusals.length, 5);
        assert(Object.values(result.videoIdentity).every((value) => value === true));
        assert.equal(result.sharedMetadata.length, 13);
        assert(result.sharedMetadata.slice(0, 2).every(({ next }) => next === 'clicked'));
        assert(result.sharedMetadata.slice(2).every(({ refused }) => refused));
        assert.equal(result.sharedHiddenLinks.length, 22);
        assert(result.sharedHiddenLinks.slice(0, 7).every(({ accepted }) => accepted));
        assert(result.sharedHiddenLinks.slice(7).every(({ accepted }) => !accepted));
        assert.equal(result.sharedPublicationBounds.length, 7);
        assert.equal(result.sharedPublicationBounds[0].kind, 'photo');
        assert(result.sharedPublicationBounds.slice(1).every((facts) => facts.kind === 'loading'));
        assert.equal(result.sharedDiagnostics.length, 15);
        assert.equal(result.sharedSummary.viewport, 354);
        assert.equal(result.sharedSummary.next, 'clicked');
        assert.deepEqual(result.sharedSummary.final, result.sharedFinal);
        assert.equal(result.sharedSummaryGap.boxGap, 35);
        assert.equal(result.sharedSummaryGap.textGap, 35);
        assert.deepEqual(result.sharedSummaryAudioGap, result.sharedSummaryGap);
        assert.equal(result.sharedSummaryReveal.acknowledgement, 'not_visible');
        assert.equal(result.sharedCountGeometry.length, 4);
        assert(
          result.sharedDiagnostics.every(
            (facts) => facts.unchanged && facts.immutable && facts.numeric,
          ),
        );
        assert.deepEqual(result.sharedPresentation, {
          minimized: true,
          focused: false,
          focusEvents: 0,
        });
        assert.doesNotMatch(
          JSON.stringify(result),
          /fixture_original|loading_fixture|blob:|published_at|signature"|https:\/\//,
        );
      } else if (caseName === 'membership-diagnostics') {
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
      } else if (caseName === 'scroll') {
        assert.equal(result.scrollAcknowledgement, 'scrolled');
        assert.equal(result.scrollBefore.y, 0);
        assert.equal(result.scrollBefore.hydrated, 0);
        assert(result.scrollAfter.y - result.scrollBefore.y > 1);
        assert(Math.abs(result.scrollAfter.y - result.scrollTarget) <= 2);
        assert.equal(result.scrollAfter.hydrated, 1);
        assert(result.scrollAfter.intersections >= 1);
        assert.deepEqual(result.scrollPresentation, {
          minimized: true,
          focused: false,
          focusEvents: 0,
        });
      } else if(caseName===hiddenViewMinimizedCase) {
        assert.equal(result.beforeNavigationPresentation.minimized,true);
        assert.equal(result.beforeNavigationPresentation.focused,false);
        assert.equal(result.beforeNavigationPresentation.anyFocusedWindow,false);
        assert.equal(result.beforeNavigationPresentation.remoteURLEmpty,true);
        assert.deepEqual(result.hiddenView,{acknowledged:true,document_changed:true,contents_retained:true,view_retained:true,bounds_retained:true,view_shown:true,profile_requests:1,post_requests:0});
        assert.equal(result.hiddenViewRestored,false);
        assert.equal(result.hiddenViewReadiness.length,2);
        assert(result.hiddenViewReadiness.every(status=>status.route_matches&&!status.document_loading&&status.has_main));
        assert.deepEqual(result.hiddenViewPresentation,[0,1].map(()=>({minimized:true,focused:false,anyFocusedWindow:false,focusEvents:0})));
      } else {
        for (const presentation of [
          result.beforeNavigationPresentation,
          result.afterNavigationPresentation,
        ]) {
          assert.equal(presentation.minimized, true);
          assert.equal(presentation.focused, false);
          assert.equal(presentation.anyFocusedWindow, false);
          assert.equal(presentation.focusEvents, 0);
        }
        assert.equal(result.beforeNavigationPresentation.remoteURLEmpty, true);
        assert.equal(result.profileReadiness.length, 2);
        assert(
          result.profileReadiness.every(
            (status) => status.route_matches && !status.document_loading && status.has_main,
          ),
        );
        assert(result.rendering.frames >= 2);
        assert(result.rendering.intersections >= 1);
        assert.equal(result.rendering.hydrated, 1);
      }
    } finally {
      if (child && child.exitCode === null && child.signalCode === null) {
        child.kill('SIGKILL');
        await closed;
      }
      if (loopback?.listening) {
        const stopped = once(loopback, 'close');
        loopback.close();
        loopback.closeAllConnections();
        await stopped;
      }
      await rm(harness, { recursive: true, force: false });
      await assert.rejects(lstat(harness), { code: 'ENOENT' });
    }
  }
  test(
    'committed loading profile supports a bounded managed readiness read',
    { timeout: 30_000 },
    (t) => runCase(t, 'committed'),
  );
  test(
    'uncommitted profile navigation withholds acknowledgment and readiness until commit',
    { timeout: 30_000 },
    (t) => runCase(t, 'uncommitted'),
  );
  test(
    'minimized profile commit refuses retained rate-limit reads and preserves fresh restrictions and mutation fences',
    { timeout: 30_000 },
    (t) => runCase(t, 'profile-commit'),
  );
  test(
    'owned production anchor click acknowledges across a genuine post document navigation',
    { timeout: 30_000 },
    (t) => runCase(t, 'anchor'),
  );
  test(
    'initial production minimized lifecycle admits the first profile and genuine hydration',
    { timeout: 30_000 },
    (t) => runCase(t, 'minimized'),
  );
  for (const name of coldInitializationCases) test(
    `cold persistent pre-entry recovery: ${name}`,
    {timeout:30_000},
    t=>runCase(t,name),
  );
  test(
    'minimized hidden native view acknowledges a fresh profile before restoring visibility',
    {timeout:30_000},
    t=>runCase(t,hiddenViewMinimizedCase),
  );
  test(
    'query-bearing owned carousel reloads its canonical first-slide document while minimized',
    { timeout: 30_000 },
    (t) => runCase(t, 'carousel-reload'),
  );
  test(
    'direct worklist fresh-document ACK uses one request and refuses stale, redirected or uncertain loads while minimized',
    { timeout: 30_000 },
    (t) => runCase(t, 'direct-worklist'),
  );
  test(
    'replacement direct canonical entry loads before reading the new minimized view',
    { timeout: 30_000 },
    (t) => runCase(t, 'replacement-direct'),
  );
  test('current-document HTTP429 status stops as rate limited', { timeout: 30_000 }, (t) =>
    runCase(t, 'http-rate-limit'),
  );
  test('minimized HTTPS loopback verifies network HTTP429 and Retry-After', { timeout: 30_000 }, (t) =>
    runCase(t, networkRateLimitCase),
  );
  test('minimized HTTPS membership metadata ignores bind fresh 200/404/410 without granting media authority', {timeout:30_000}, t=>runCase(t,membershipNetworkCase));
  for (const [name, spa, query] of historyCases)
    test(
      `owned ${spa ? 'SPA' : 'document'} ${query ? 'query-bearing' : 'canonical'} carousel returns to its profile after fresh canonical restart and one Back`,
      { timeout: 30_000 },
      (t) => runCase(t, name),
    );
  test(
    'timed-out read settles before dead-frame refusal and guarded replacement reacquires a fresh owned profile',
    { timeout: 30_000 },
    (t) => runCase(t, 'settlement'),
  );
  test(
    'production smooth profile scroll advances real offset and hydrates posts while minimized',
    { timeout: 30_000 },
    (t) => runCase(t, 'scroll'),
  );
  test(
    'membership diagnostics preserve genuine four-wrapper admission and representative refusals',
    { timeout: 30_000 },
    (t) => runCase(t, 'membership-diagnostics'),
  );
  test(
    'split Next preparation preserves author proof at compact viewport boundaries',
    { timeout: 30_000 },
    (t) => runCase(t, 'split-next'),
  );
  test(
    'canonical split media keeps primary and collaborator ownership separate',
    { timeout: 30_000 },
    (t) => runCase(t, 'shared-canonical'),
  );
  test(
    'summarized collaborators prove ownership only after a guarded dialog close',
    { timeout: 45_000 },
    (t) => runCase(t, summaryCase),
  );
}
