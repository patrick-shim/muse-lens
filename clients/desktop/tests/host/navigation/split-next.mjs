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
