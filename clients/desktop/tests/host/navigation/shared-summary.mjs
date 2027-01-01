// The same with the authors told as one name and a number.
import assert from 'node:assert/strict';
import {
  canonicalSummaryLocation, canonicalSummaryLocationStyle, canonicalSummaryVariant, post, summaryStamp,
} from './fixtures.mjs';

export async function sharedSummary(world, shared) {
  const { result, invoke, window } = world;
  const {
    reloadShared, mediaFacts, probeArguments, shortcode, readPublication, advanceShared, whose,
  } = shared;
  result.stage = 'shared-summary-canonical-reload';
  const previousRequests = world.postRequests;
  await reloadShared(canonicalSummaryVariant);
  assert.equal(world.contents.getURL(), post);
  assert.equal(world.postRequests, previousRequests + 1);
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

  result.stage = 'shared-summary-original';
  const selected = 'loading_fixture';
  const original = 'fixture_original';
  const originalMedia = await mediaFacts();
  result.summaryOriginal = originalMedia;
  assert.equal(originalMedia.viewport, 354);
  assert.equal(originalMedia.y, 0);
  assert.equal(originalMedia.articles, 0);
  assert.equal(originalMedia.avatars, 2);
  assert.equal(originalMedia.countActions, 1);
  assert.equal(originalMedia.kind, 'photo');
  assert.equal(originalMedia.selectedOwnerOnly, true);
  assert.equal(originalMedia.fixtureSource, true);
  assert.equal(originalMedia.next, true);
  assert.equal(await invoke('evaluate', {
    script: `(()=>{
            const media = JSON.parse(InstagramProbe.transportMedia(${probeArguments(original)}));
            return media.url === document.querySelector('#desktopPhoto').currentSrc && window.desktopClicks === 0;
          })()`,
  }), 'true');
  result.stage = 'shared-summary-original-publication';
  const originalPublication = await readPublication(original);
  assert.equal(originalPublication.kind, 'publication');
  assert.deepEqual(originalPublication.owners, [original]);
  assert.equal(originalPublication.candidates.length, 1);
  const [originalTime] = originalPublication.candidates;
  assert.equal(originalTime.source, 'permalink_time');
  assert.equal(new Date(originalTime.timestamp).toISOString(), summaryStamp);
  // The one name that the row tells is somebody else's, whoever the others are.
  assert.equal(await whose(original), 'owned');
  assert.equal(await whose(selected), 'other_author');
  assert.equal(await whose(selected, { signedIn: false }), 'unavailable');

  const setAttribute = (selector, attribute, value) => invoke('evaluate', {
    script: `document.querySelector(${JSON.stringify(selector)}).setAttribute(${JSON.stringify(attribute)}, ${JSON.stringify(value)});true`,
  });
  await setAttribute('#summaryLocation', 'style', 'display:none');
  const bareSummary = await mediaFacts();
  assert(bareSummary.kind === 'photo' && bareSummary.selectedOwnerOnly && bareSummary.fixtureSource);
  await setAttribute('#summaryLocation', 'style', canonicalSummaryLocationStyle);

  const refuseSummary = async (name) => {
    result.stage = `shared-summary-refusal-${name}`;
    const media = await mediaFacts();
    assert.equal(media.selectedOwnerOnly, false, name);
    assert.equal(media.fixtureSource, false, name);
    assert.equal(media.next, false, name);
    assert.notEqual((await readPublication(original)).kind, 'publication', name);
    assert.equal(await whose(selected), 'unavailable', name);
  };
  for (const [name, selector, attribute, changed, restore] of [
    ['unknown_attribution', '#summaryLocation', 'href', '/explore/unknown/123456789/', canonicalSummaryLocation],
    ['foreign_attribution', '#summaryLocation', 'href', 'https://example.com/explore/locations/123456789/', canonicalSummaryLocation],
    ['unrelated_hidden_link', '#summaryLocationCopy1', 'href', '/unrelated_owner/', canonicalSummaryLocation],
  ]) {
    await setAttribute(selector, attribute, changed);
    await refuseSummary(name);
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
  assert.deepEqual(await mediaFacts(), originalMedia);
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
  assert.deepEqual(await mediaFacts(), originalMedia);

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
    assert.deepEqual(await mediaFacts(), originalMedia);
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
            const plain = JSON.parse(InstagramProbe.transportMedia(shortcode, selected, true));
            const primary = JSON.parse(InstagramProbe.transportWorklistMedia(shortcode, original));
            const wrongPage = JSON.parse(InstagramProbe.transportWorklistMedia('WrongFixture', selected));
            return JSON.stringify({
              foreign: direct.signature === 'invalid-owner' && JSON.stringify(direct) === JSON.stringify(plain),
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
    foreign: true, ordinaryRefusal: true, ordinaryNotReady: false,
    primaryAdmitted: true, wrongPage: true, preserved: true,
  });
  result.stage = 'shared-summary-worklist-unready';
  const photoStyle = await invoke('evaluate', {
    script: `document.querySelector('#desktopPhoto').getAttribute('style') ?? ''`,
  });
  await setAttribute('#desktopPhoto', 'style', `${photoStyle};visibility:hidden`);
  result.sharedWorklistUnready = await worklistOwnership();
  assert.deepEqual(result.sharedWorklistUnready, {
    foreign: false, ordinaryRefusal: false, ordinaryNotReady: true,
    primaryAdmitted: false, wrongPage: true, preserved: true,
  });
  await setAttribute('#desktopPhoto', 'style', photoStyle);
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
    await refuseSummary(name);
    const direct = await worklistOwnership();
    assert.equal(direct.foreign, false, name);
    assert.equal(direct.preserved, true, name);
  }
  result.stage = 'shared-summary-observed-gap-restored';
  await assertAdmittedGap();
  await setAttribute('#summaryLocation', 'href', 'https://example.com/explore/locations/123456789/');
  await refuseSummary('observed_gap_foreign_attribution');
  assert.equal((await worklistOwnership()).foreign, false);
  await setAttribute('#summaryLocation', 'href', canonicalSummaryLocation);
  await setAttribute('.permalink time', 'datetime', 'invalid-time');
  assert.equal((await worklistOwnership()).foreign, false);
  await setAttribute('.permalink time', 'datetime', '2026-01-01T00:00:00Z');
  await assertAdmittedGap();
  result.stage = 'shared-summary-observed-gap-audio';
  await setAttribute('#summaryLocation', 'href', '/reels/audio/123456789/');
  result.sharedSummaryAudioGap = await assertAdmittedGap();
  assert.deepEqual(await worklistOwnership(), result.sharedWorklistOwnership);
  assert.deepEqual(await readPublication(original), originalPublication);

  result.stage = 'shared-summary-reveal-preserves-visible-glyphs';
  result.sharedSummaryReveal = JSON.parse(await invoke('evaluate', {
    script: `(()=>{
            const args = [${probeArguments(original)}];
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
            const media = JSON.parse(InstagramProbe.transportMedia(${probeArguments(original)}));
            const outcome = InstagramProbe.transportNext(${probeArguments(selected)}, media.signature);
            return outcome !== 'clicked' && window.desktopClicks === 0;
          })()`,
  });
  assert.equal(deniedNext, 'true');
  result.sharedSummary = {
    summaryShape,
    viewport: originalMedia.viewport,
    ...(await advanceShared()),
  };
  result.sharedPresentation = {
    minimized: window.isMinimized(),
    focused: window.isFocused(),
    focusEvents: world.focusEvents,
  };
  assert.deepEqual(result.sharedPresentation, {
    minimized: true,
    focused: false,
    focusEvents: 0,
  });
}
