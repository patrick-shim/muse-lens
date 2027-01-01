// The button for the next photo beside the text of a post.
import assert from 'node:assert/strict';
import { readProbe } from '../../../../shared/Browser/read-probe.mjs';
import { post, until } from './fixtures.mjs';

export async function splitNext(world) {
  const { result, browser, invoke, window, BrowserWindow } = world;
  const probe = readProbe();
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
      world.desktopVariant = scenario.variant;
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
                  const read=(profileLink=false,expected=owner,shortcode=code)=>
                    JSON.parse(InstagramProbe.transportPublication(shortcode,expected,profileLink));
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
      result.stage = 'semantic-whose-post';
      result.semanticWhose = JSON.parse(await invoke('evaluate', {
        script: `${probe}\n(async()=>{
                const article=document.querySelector('article'), header=article.querySelector('header');
                const permalink=article.querySelector('.permalink'), time=permalink.querySelector('time');
                const original={header:[...header.childNodes],href:permalink.getAttribute('href'),style:permalink.getAttribute('style'),
                  datetime:time.getAttribute('datetime')};
                const inbox=document.createElement('a');
                inbox.href='/direct/inbox/';inbox.textContent='Messages';
                inbox.style.cssText='position:fixed;top:0;left:0;display:block;width:72px;height:24px';
                const wait=window.setTimeout;
                const read=()=>InstagramProbe.transportOwnershipCheck('LoadingFixtureOne','loading_fixture');
                const author=(name)=>'<a href="/'+name+'/">'+name+'</a>';
                // A post of somebody else, as the page shows it when it is whole.
                const whole=()=>{header.innerHTML=author('foreign_fixture');time.setAttribute('datetime',original.datetime);
                  permalink.setAttribute('href','/foreign_fixture/p/LoadingFixtureOne/');
                  permalink.style.cssText='position:absolute;top:64px;right:32px;width:180px;height:24px'};
                const after=async(change)=>{whole();change();return read()};
                try{
                  whole();const signedOut=await read();document.body.append(inbox);
                  const before=[article.outerHTML,location.href,scrollX,scrollY,window.desktopClicks];
                  const other=await read();
                  const preserved=[article.outerHTML,location.href,scrollX,scrollY,window.desktopClicks].every((value,index)=>value===before[index]);
                  window.setTimeout=(next)=>queueMicrotask(next);
                  const noAuthor=await after(()=>{header.textContent='Author unavailable'});
                  const skeleton=await after(()=>{header.textContent='Loading'});
                  const unnamedPermalink=await after(()=>permalink.setAttribute('href','/p/LoadingFixtureOne/'));
                  const anotherPost=await after(()=>permalink.setAttribute('href','/foreign_fixture/p/OtherFixture/'));
                  const ownPermalink=await after(()=>permalink.setAttribute('href',original.href));
                  const invalidTime=await after(()=>time.setAttribute('datetime','invalid'));
                  const nameLater=await after(()=>{header.innerHTML='<span>loading_fixture</span>'+author('foreign_fixture')});
                  const coAuthor=await after(()=>{header.innerHTML=author('foreign_fixture')+author('loading_fixture')});
                  const ownerFirst=await after(()=>{header.innerHTML=author('loading_fixture')+author('foreign_fixture');
                    permalink.setAttribute('href','/loading_fixture/p/LoadingFixtureOne/')});
                  const placed=await after(()=>{header.innerHTML+='<a href="/explore/locations/123456789/fixture-place/">Fixture place</a>'});
                  whole();const duplicate=article.cloneNode(true);article.after(duplicate);
                  const competingArticle=await read();duplicate.remove();
                  window.setTimeout=wait;whole();
                  const changing=read();header.innerHTML=author('second_fixture');
                  permalink.setAttribute('href','/second_fixture/p/LoadingFixtureOne/');
                  const changed=await changing;
                  return JSON.stringify({signedOut,other,preserved,noAuthor,skeleton,unnamedPermalink,anotherPost,ownPermalink,
                    invalidTime,nameLater,coAuthor,ownerFirst,placed,competingArticle,changed});
                }finally{
                  window.setTimeout=wait;inbox.remove();header.replaceChildren(...original.header);
                  time.setAttribute('datetime',original.datetime);permalink.setAttribute('href',original.href);
                  if(original.style===null)permalink.removeAttribute('style');else permalink.setAttribute('style',original.style);
                }
              })()`,
      }, 4));
      assert.deepEqual(result.semanticWhose, {
        signedOut: 'unavailable', other: 'other_author', preserved: true, noAuthor: 'unavailable', skeleton: 'unavailable',
        unnamedPermalink: 'unavailable', anotherPost: 'unavailable', ownPermalink: 'unavailable', invalidTime: 'unavailable',
        nameLater: 'unavailable', coAuthor: 'co_author', ownerFirst: 'owned', placed: 'other_author',
        competingArticle: 'unavailable', changed: 'unavailable',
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
                  const before=InstagramProbe.transportMedia('LoadingFixtureOne','loading_fixture',true),dom=article.outerHTML;
                  const snapshot=InstagramProbe.snapshot(),after=InstagramProbe.transportMedia('LoadingFixtureOne','loading_fixture',true);
                  const counts=Object.fromEntries(Object.entries(snapshot.diagnostics).filter(([key])=>key.startsWith('scopeSemantic')));
                  return {counts,unchanged:before===after&&dom===article.outerHTML,blocked:!!snapshot.blockReason,media:snapshot.media.length};
                };
                const duplicate=observe(),foreign=document.createElement('a');foreign.href='/foreign_owner/';foreign.textContent='foreign_owner';header.append(foreign);
                const twoAuthors=observe();foreign.remove();
                const prefixed=document.createElement('a');prefixed.href='/foreign_owner/p/LoadingFixtureOne/';prefixed.style.display='none';article.append(prefixed);
                const rawOwner=observe();prefixed.remove();
                const overflow=document.createElement('div');for(let index=0;index<513;index++){const copy=metadata.cloneNode(true);copy.style.display='none';overflow.append(copy)}article.append(overflow);
                const capped=observe();overflow.remove();
                const originalQuery=article.querySelectorAll.bind(article);
                article.querySelectorAll=selector=>{if(selector==='header')throw new Error('observational failure');return originalQuery(selector)};
                let failed;try{failed=observe()}finally{delete article.querySelectorAll}
                avatar.before(image);avatar.remove();metadata.remove();hidden.remove();
                return JSON.stringify({duplicate,twoAuthors,rawOwner,capped,failed,restored:article.outerHTML===originalDOM});
              })()`,
        }),
      );
      const semantic = result.semanticDiagnostics;
      assert.equal(semantic.restored, true);
      for (const entry of [
        semantic.duplicate,
        semantic.twoAuthors,
        semantic.rawOwner,
        semantic.capped,
        semantic.failed,
      ]) {
        assert.equal(entry.unchanged, true);
        assert.equal(entry.counts.scopeSemanticAttempted, 1);
        assert.equal(Object.keys(entry.counts).length, 9);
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
      });
      assert.equal(semantic.duplicate.blocked, false);
      assert.equal(semantic.duplicate.media, 1);
      assert.equal(semantic.twoAuthors.counts.scopeSemanticRenderedLinks, 4);
      assert.equal(semantic.twoAuthors.counts.scopeSemanticProfileTargets, 2);
      assert.equal(semantic.twoAuthors.counts.scopeSemanticTextProfileLinks, 2);
      // The first of two names has the post, when the timed permalink says the same.
      assert.equal(semantic.twoAuthors.blocked, false);
      assert.equal(semantic.twoAuthors.media, 1);
      assert.equal(semantic.rawOwner.counts.scopeSemanticPrefixedOwners, 2);
      assert.equal(semantic.capped.counts.scopeSemanticCapped, 1);
      assert.equal(semantic.failed.counts.scopeSemanticCapped, 1);
    }
    const facts = `(()=>{
            const snapshot=InstagramProbe.snapshot(),media=JSON.parse(InstagramProbe.transportMedia('LoadingFixtureOne',${JSON.stringify(selected)},true));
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
      script: `InstagramProbe.transportPrepareMedia('LoadingFixtureOne',${JSON.stringify(selected)})`,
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
    focusEvents: world.focusEvents,
  };
  assert.deepEqual(result.preparationPresentation, {
    hidden: true,
    minimized: true,
    focused: false,
    anyFocusedWindow: false,
    focusEvents: 0,
  });
}
