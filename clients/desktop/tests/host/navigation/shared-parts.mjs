// What the cases of a post of several authors read and press.
import assert from 'node:assert/strict';
import { readProbe } from '../../../../shared/Browser/read-probe.mjs';
import { post, until } from './fixtures.mjs';

/** Asks whose the open post is, for one profile. It can only be told to somebody who is signed in. */
export const whoseOn = (invoke, shortcode) => (selected, { signedIn = true, meanwhile = '' } = {}) =>
  invoke('evaluate', {
    script: `(async()=>{
            const inbox=document.createElement('a');
            inbox.href='/direct/inbox/';inbox.textContent='Messages';
            inbox.style.cssText='position:fixed;top:0;left:0;display:block;width:72px;height:24px';
            if(${signedIn})document.body.append(inbox);
            setTimeout(()=>{${meanwhile}},100);
            try{return await InstagramProbe.transportOwnershipCheck(${JSON.stringify(shortcode)},${JSON.stringify(selected)})}
            finally{inbox.remove()}
          })()`,
  }, 3);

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
  const reloadShared = async (variant) => {
    world.desktopVariant = variant;
    assert.equal(await invoke('reload', { url: post }, 3), 'reload_scheduled');
    await decoded();
    await invoke('evaluate', { script: `${probe}\ntrue` });
  };
  const shortcode = 'LoadingFixtureOne';
  const probeArguments = (selected, code = shortcode) =>
    [code, selected].map((value) => JSON.stringify(value)).join(',');
  const readPublication = async (selected) =>
    JSON.parse(
      await invoke('evaluate', {
        script: `${probe}\nwindow.InstagramProbe.transportPublication(${probeArguments(selected)});`,
      }),
    );
  const whose = whoseOn(invoke, shortcode);
  const mediaFacts = async (selected = 'fixture_original', code = shortcode) =>
    JSON.parse(
      await invoke('evaluate', {
        script: `(()=>{
            const media=JSON.parse(InstagramProbe.transportMedia(${probeArguments(selected, code)},true));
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
  const advanceShared = async (selected = 'fixture_original') => {
    const args = probeArguments(selected);
    const next = await invoke('evaluate', {
      script: `(()=>{
              const media=JSON.parse(InstagramProbe.transportMedia(${args}));
              window.sharedFirstSource=media.url;
              return InstagramProbe.transportNext(${args},media.signature);
            })()`,
    });
    assert.equal(next, 'clicked');
    await until(
      async () => {
        const facts = await mediaFacts(selected);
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
    reloadShared, mediaFacts, readPublication, advanceShared, manualFacts, whose, shortcode, probeArguments,
  };
}
