// What the cases of the page of Instagram know on both sides: here and inside of Electron.
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';

export const sourceRoot = fileURLToPath(new URL('../../../', import.meta.url));
/** A script of the engine with the addresses that the engine puts into it. */
export const engineScript = async (name) =>
  (await readFile(join(sourceRoot, `../engine/assets/${name}.js`), 'utf8'))
    .replaceAll('__INSTAGRAM_HOSTS__', JSON.stringify(['www.instagram.com', 'instagram.com']))
    .replaceAll('__INSTAGRAM_ORIGIN__', JSON.stringify('https://www.instagram.com'));
export const controlURL = 'app://muselens/index.html';
export const profile = 'https://www.instagram.com/loading_fixture/';
export const post = 'https://www.instagram.com/p/LoadingFixtureOne/';
export const queriedPost = `${post}?img_index=2`;
export const nextPost = 'https://www.instagram.com/p/LoadingFixtureTwo/';
export const networkRateLimitCase = 'https-network-rate-limit';
export const membershipNetworkCase = 'https-membership-ignore';
export const hiddenViewMinimizedCase = 'minimized-hidden-native-view';
export const coldInitializationCases = ['cold-persistent-virgin'];
export const summaryCase = 'summarized-collaborators';
export const summaryStamp = '2026-01-01T00:00:00.000Z';
export const canonicalSummaryVariant = 'twoAuthors:collaboratorSummary';
export const canonicalSummaryLocation = '/explore/locations/123456789/fixture-location/';
export const canonicalSummaryLocationStyle = 'display:block;width:180px;height:18px;line-height:18px;font-size:12px';
export const canonicalSummaryMarkup = `<script>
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
export function collaboratorFixture(variant) {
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
export const loginRoute = 'https://www.instagram.com/accounts/login/';
export const challengeRoute = 'https://www.instagram.com/challenge/';
export const historyCases = [
  ['history-document-canonical', false, false],
  ['history-document-query', false, true],
  ['history-spa-canonical', true, false],
  ['history-spa-query', true, true],
];
export const historyCase = (name) => historyCases.find(([candidate]) => candidate === name);
export const blocker = 'https://www.instagram.com/loading-fixture-blocker.js';
export const script = `(()=>({state:document.readyState,marker:window.loadingFixture,path:location.pathname}))()`;
export const expectedFacts = { state: 'loading', marker: 'committed', path: '/loading_fixture/' };
export const membershipCases = [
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
export const membershipCodes = new Set([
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
export function expectedMembershipCandidates(name, reason) {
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
export function expectedMembershipState(reason) {
  return reason === 'admitted'
    ? 'verified'
    : reason.startsWith('factory_') || reason === 'candidate_collection'
      ? 'none'
      : 'unresolved';
}
export const tileImage = (size) =>
  `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" width="${size}" height="${size}"><rect width="${size}" height="${size}" fill="gray"/></svg>`)}`;

export function deadline(promise, milliseconds, label) {
  let timer;
  return Promise.race([
    promise,
    new Promise((_, reject) => {
      timer = setTimeout(() => reject(new Error(label)), milliseconds);
    }),
  ]).finally(() => clearTimeout(timer));
}

export function deferred() {
  let resolve;
  const promise = new Promise((accept) => (resolve = accept));
  return { promise, resolve };
}

export async function until(predicate, milliseconds, label) {
  const started = performance.now();
  while (!(await predicate())) {
    if (performance.now() - started >= milliseconds) throw new Error(label);
    await new Promise((resolve) => setTimeout(resolve, 25));
  }
}
