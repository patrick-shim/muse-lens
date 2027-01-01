// A post of two named authors in a dialog: the first one has it, whatever else the header says.
import assert from 'node:assert/strict';
import { summaryStamp } from './fixtures.mjs';

const selected = 'loading_fixture', other = 'fixture_original', shortcode = 'LoadingFixtureOne';
const place = '<a id="place" href="/explore/locations/123456789/fixture-place/">A fixture place with a longer name than both</a>';

/** The header as the page shows it, with what one case changes. */
function header({ names = [other, selected], word = '및', below = '', pictures = '' } = {}) {
  const name = (value) => `<div><a href="/${value}/">${value}</a></div>`;
  const avatar = '<span role="link" style="display:block;width:20px;height:20px"><img width="20" height="20" style="display:block" src="data:image/svg+xml,%3Csvg xmlns=\'http://www.w3.org/2000/svg\'/%3E"></span>';
  return `<div style="display:flex">${avatar}${avatar}</div>${pictures}<div style="display:flex;flex-direction:column">
    <div id="names" style="display:flex;gap:4px;height:18px">${name(names[0])}<div>${word}</div>${name(names[1])}</div>${below}</div>`;
}

const cases = [
  ['names alone', header()],
  ['a place below', header({ below: place })],
  ['audio below', header({ word: 'and', below: '<a href="/reels/audio/123456789/">Fixture audio</a>' })],
  ['hidden copy of the place', header({ below: `${place}${place.replace('<a ', '<a hidden ')}` })],
  ['two places', header({ below: `${place}${place}` })],
  ['a button as the place', header({ below: place.replace('<a ', '<a role="button" ') })],
  ['a foreign address', header({ below: place.replace('/explore', 'https://example.com/explore') })],
  ['a tag', header({ below: '<a href="/explore/tags/fixture/">fixture</a>' })],
  ['a third name', header({ below: '<a href="/fixture_third/">fixture_third</a>' })],
  ['pictures with links', header({ pictures: `<a href="/${other}/"><img width="20" height="20"></a>` })],
  ['two others', header({ names: [other, 'fixture_third'], below: place })],
  ['another word', header({ word: 'x', below: place })],
  ['more words beside a place', header({ below: place }).replace(`>${selected}</a></div>`, `>${selected}</a><span> fixture</span></div>`)],
  ['a third picture', header({ pictures: '<img width="20" height="20">', below: place })],
  ['text between the names', header().replace('<div>및</div>', '및')],
  ['names in spans', header().replaceAll(/<div>(<a [^]*?<\/a>)<\/div>/g, '<span>$1</span>')],
  ['a wider row', header({ below: '<div style="width:300px">fixture</div>' })],
];

// What the log has to say of some of them.
const shapes = {
  'two places': ['links_more', 'has_place', 'row_word', 'row_three_parts'],
  'a foreign address': ['links_three', 'has_outside'],
  'a tag': ['has_tag'],
  'two others': ['without_profile'],
  'another word': ['links_three', 'row_other_word', 'row_wider_than_names'],
  'more words beside a place': ['row_more_text'],
  'text between the names': ['links_two', 'row_two_parts', 'row_loose_text', 'row_word'],
  'names in spans': ['links_two', 'row_other_tags'],
  'a wider row': ['links_two', 'row_word', 'row_wider_than_names'],
};

export async function namedPair({ result, invoke }) {
  result.stage = 'named-pair';
  const own = header({ names: [selected, other], below: place });
  const unlinked = `<span>${selected}</span>${header({ names: [other, 'fixture_third'] })}`;
  const pages = [
    ...cases.map(([name, html]) => [name, html, other, name === 'two others' ? 'other_author' : 'co_author']),
    ['the owner first', own, selected, 'owned'],
    ['the owner first, without a place', header({ names: [selected, other] }), selected, 'owned'],
    ['another name at the moment of the post', own, other, 'unavailable'],
    ['the owner at the moment of the post', header({ below: place }), selected, 'unavailable'],
    ['the owner first, not yet a link', unlinked, other, 'unavailable'],
  ];
  // One request for all of them: the page answers each within the same moment.
  const answers = JSON.parse(await invoke('evaluate', {
    script: `(async()=>{const article=document.querySelector('article'),post=['${shortcode}','${selected}'],wait=window.setTimeout;
      const time=article.querySelector('time'),inbox=document.createElement('a');inbox.href='/direct/inbox/';inbox.textContent='Messages';
      inbox.style.cssText='position:fixed;top:0;left:0;display:block;width:72px;height:24px';document.body.append(inbox);
      window.setTimeout=(next)=>queueMicrotask(next);
      const said=[];
      for(const [html,author] of ${JSON.stringify(pages.map(([, html, author]) => [html, author]))}){
        article.querySelector('header').innerHTML=html;time.dateTime='${summaryStamp}';
        time.parentElement.href='/'+author+'/p/${shortcode}/';
        const whose=await InstagramProbe.transportOwnershipCheck(...post);
        const publication=JSON.parse(InstagramProbe.transportPublication(...post,true));
        time.dateTime='no moment';
        said.push([whose,publication,await InstagramProbe.transportOwnershipCheck(...post),
          JSON.parse(InstagramProbe.transportPublication(...post,true))]);
      }
      window.setTimeout=wait;return JSON.stringify(said);})()`,
  }, 5));
  assert.equal(answers.length, pages.length);
  for (const [index, [name, , , expected]] of pages.entries()) {
    const [whose, published, unread, refused] = answers[index];
    assert.equal(whose, expected, name);
    if (expected === 'owned') {
      assert.deepEqual(published, {
        kind: 'publication', owners: [selected], candidates: [{ source: 'permalink_time', timestamp: summaryStamp }],
      }, name);
    } else assert.notEqual(published.kind, 'publication', name);
    // Without the moment at the address of the post nobody is known to have it.
    assert.equal(unread, 'unavailable', name);
    const { shape, ...said } = refused;
    assert.deepEqual(said, { kind: 'loading', reason: 'owner_conflict' }, name);
    // The log learns what the header looks like in fixed words, and nothing that stands there.
    assert(shape.length && shape.every((word) => /^pair_[a-z_]+$/.test(word)), name);
    for (const word of shapes[name] ?? []) assert(shape.includes(`pair_${word}`), `${name}: ${shape}`);
  }
  result.namedPair = pages.length;
}
