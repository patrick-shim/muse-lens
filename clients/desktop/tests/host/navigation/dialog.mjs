// The names of several authors that only a dialog tells.
import assert from 'node:assert/strict';
import { readProbe } from '../../../../shared/Browser/read-probe.mjs';
import { post, summaryStamp, until } from './fixtures.mjs';
import { namedPair } from './named-pair.mjs';

export async function summary(world) {
  const { result, invoke, window, browser } = world;
  const probe = readProbe();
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
  // What is missing is told by a fixed name, and nothing of the page goes along.
  const without = async (stage, change, back, detail) => {
    result.stage = `summary-collaborators-${stage}`;
    await invoke('evaluate', { script: `${change};true` });
    for (const allow of [false, true])
      assert.deepEqual(await publication(allow), { kind: 'loading', reason: 'missing_post_owner', detail });
    await invoke('evaluate', { script: `${back};true` });
  };
  const header = "document.querySelector('article header').style.display";
  await without('no-header', `${header}='none'`, `${header}=''`, 'header_owner_missing');
  const covered = (words) => `(()=>{const cover=document.createElement('div');cover.id='cover';cover.setAttribute('role','dialog');
            cover.textContent=${JSON.stringify(words)};cover.style.cssText='position:fixed;top:0;left:0;width:200px;height:60px';
            document.body.append(cover);})()`;
  const uncovered = "document.querySelector('#cover').remove()";
  // The post of this page is a dialog of its own, beside which another one covers nothing.
  const own = "document.querySelector('.post')";
  await without('covered', `${own}.removeAttribute('role');${covered('Fixture words')}`,
    `${own}.setAttribute('role','dialog');${uncovered}`, 'dialog_obscured');
  await without('asked-to-wait', covered('Please try again later'), uncovered, 'unclear_notice');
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
  assert(window.isMinimized() && !window.isFocused() && world.focusEvents === 0);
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
    world.summaryVariant = variant;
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
  assert.equal(world.postRequests, 4);
  assert(window.isMinimized() && !window.isFocused() && world.focusEvents === 0);
  result.summaryQualified = true;

  await browser.endInvocation();

  result.stage = 'summary-collaborators-bounded-open-window';
  browser.beginInvocation();
  assert.match(await invoke('begin', { profile: selected }), /^(ready|blank)$/);
  const loadSummaryVariant = async (variant) => {
    world.summaryVariant = variant;
    if (world.contents.getURL() === post) {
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
      const { delayMs } = await world.contents.executeJavaScript('window.summaryFirstPopup', false);
      assert(delayMs > 1800 && delayMs < 4000);
    } else {
      assert.equal(await world.contents.executeJavaScript('window.summaryOverlapCleared', false), true);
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
  assert.equal(await world.contents.executeJavaScript("document.querySelectorAll('.participants,.fixtureOverlap').length", false), 2);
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
  const lateAttach = await world.contents.executeJavaScript('window.summaryFirstPopup', false);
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
  assert(window.isMinimized() && !window.isFocused() && world.focusEvents === 0);
  await namedPair(world);
}
