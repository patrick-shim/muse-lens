// A post of several authors in a dialog, whose page names only the first of them.
import assert from 'node:assert/strict';
import { readProbe } from '../../../../shared/Browser/read-probe.mjs';
import { summaryStamp, until } from './fixtures.mjs';
import { namedPair } from './named-pair.mjs';
import { whoseOn } from './shared-parts.mjs';

export async function summary(world) {
  const { result, invoke, window } = world;
  const selected = 'loading_fixture', original = 'fixture_original', shortcode = 'LoadingFixtureOne';
  const args = (owner) => [shortcode, owner].map((value) => JSON.stringify(value)).join(',');
  const whose = whoseOn(invoke, shortcode);
  const publication = async (owner) => JSON.parse(await invoke('evaluate', {
    script: `InstagramProbe.transportPublication(${args(owner)},true)`,
  }));
  result.stage = 'summary-collaborators-decode';
  await until(async () => (await invoke('evaluate', {
    script: "document.querySelector('.fixturePhoto')?.naturalWidth===360?'ready':'pending'",
  })) === 'ready', 1500, 'decoded collaborator fixture original');
  await invoke('evaluate', {
    script: `${readProbe()}\ntrue`,
  });
  result.stage = 'summary-collaborators-whose';
  assert.deepEqual(await publication(original), {
    kind: 'publication', owners: [original], candidates: [{ source: 'permalink_time', timestamp: summaryStamp }],
  });
  assert.deepEqual(await publication(selected), { kind: 'wrong_owner' });
  assert.equal(await whose(original), 'owned');
  assert.equal(await whose(selected), 'other_author');
  assert.equal(await whose(selected, { signedIn: false }), 'unavailable');
  result.stage = 'summary-collaborators-media';
  assert.deepEqual(JSON.parse(await invoke('evaluate', {
    script: `(()=>{const read=(reply)=>JSON.parse(reply),own=read(InstagramProbe.transportMedia(${args(original)},true)),
            other=read(InstagramProbe.transportMedia(${args(selected)},true));
            return JSON.stringify({own:own.kind==='photo'&&own.url===document.querySelector('.fixturePhoto').currentSrc,
              other:other.kind==='photo'&&other.signature==='invalid-owner'&&other.url==='about:blank'&&other.next===false});})()`,
  })), { own: true, other: true });
  // What is missing is told by a fixed name, and nothing of the page goes along.
  const without = async (stage, change, back, detail) => {
    result.stage = `summary-collaborators-${stage}`;
    await invoke('evaluate', { script: `${change};true` });
    for (const owner of [original, selected])
      assert.deepEqual(await publication(owner), { kind: 'loading', reason: 'missing_post_owner', detail });
    assert.notEqual(await whose(selected), 'other_author');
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
  result.stage = 'summary-collaborators-half-filled';
  for (const [change, back] of [
    ["document.querySelector('time').dateTime=''", `document.querySelector('time').dateTime='${summaryStamp}'`],
    ["document.querySelector('time').parentElement.href='/p/LoadingFixtureOne/'",
      `document.querySelector('time').parentElement.href='/${original}/p/LoadingFixtureOne/'`],
    ["document.querySelector('time').parentElement.href='/loading_fixture/p/LoadingFixtureOne/'",
      `document.querySelector('time').parentElement.href='/${original}/p/LoadingFixtureOne/'`],
  ]) {
    await invoke('evaluate', { script: `${change};true` });
    assert.equal(await whose(selected), 'unavailable', change);
    await invoke('evaluate', { script: `${back};true` });
    // The same while the page is read.
    assert.equal(await whose(selected, { meanwhile: change }), 'unavailable', change);
    await invoke('evaluate', { script: `${back};true` });
  }
  assert.equal(await whose(selected), 'other_author');
  // Nothing was opened or pressed to learn it.
  assert.equal(await invoke('evaluate', { script: 'window.summaryOpens' }), '0');
  assert.equal(world.postRequests, 1);
  assert(window.isMinimized() && !window.isFocused() && world.focusEvents === 0);
  result.summaryQualified = true;
  await namedPair(world);
}
