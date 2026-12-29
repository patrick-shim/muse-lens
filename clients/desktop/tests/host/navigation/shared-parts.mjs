// What the cases of a post of several authors read and press.
import assert from 'node:assert/strict';
import { readProbe } from '../../../../shared/Browser/read-probe.mjs';
import { post, until } from './fixtures.mjs';

export async function sharedParts(world) {
  const { invoke, result } = world;
  const probe = readProbe();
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
    world.desktopVariant = variant;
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
  return {
    reloadShared, mediaFacts, readPublication, association, advanceShared, manualFacts, shortcode,
    probeArguments, probe,
  };
}
