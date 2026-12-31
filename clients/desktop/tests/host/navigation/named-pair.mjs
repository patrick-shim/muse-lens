// A post of two named authors in a dialog, opened from the list of the second one.
import assert from 'node:assert/strict';
import { summaryStamp } from './fixtures.mjs';

const selected = 'loading_fixture', other = 'fixture_original', shortcode = 'LoadingFixtureOne';
const association = {
  v: 1, profile: selected, shortcode, original_author: other, published_at_utc: summaryStamp,
};
const place = '<a id="place" href="/explore/locations/123456789/fixture-place/">A fixture place with a longer name than both</a>';

/** The header as the page shows it, with what one case changes. */
function header({ names = [other, selected], word = '및', below = '', pictures = '' } = {}) {
  const name = (value) => `<div><a href="/${value}/">${value}</a></div>`;
  const avatar = '<span role="link" style="display:block;width:20px;height:20px"><img width="20" height="20" style="display:block" src="data:image/svg+xml,%3Csvg xmlns=\'http://www.w3.org/2000/svg\'/%3E"></span>';
  return `<div style="display:flex">${avatar}${avatar}</div>${pictures}<div style="display:flex;flex-direction:column">
    <div id="names" style="display:flex;gap:4px;height:18px">${name(names[0])}<div>${word}</div>${name(names[1])}</div>${below}</div>`;
}

const cases = [
  ['names alone', header(), null],
  ['a place below', header({ below: place }), null],
  ['audio below', header({ word: 'and', below: '<a href="/reels/audio/123456789/">Fixture audio</a>' }), null],
  ['hidden copy of the place', header({ below: `${place}${place.replace('<a ', '<a hidden ')}` }), null],
  ['two places', header({ below: `${place}${place}` }), 'other_links'],
  ['a button as the place', header({ below: place.replace('<a ', '<a role="button" ') }), 'place'],
  ['a foreign address', header({ below: place.replace('/explore', 'https://example.com/explore') }), 'other_links'],
  ['a tag', header({ below: '<a href="/explore/tags/fixture/">fixture</a>' }), 'other_links'],
  ['a third name', header({ below: '<a href="/fixture_third/">fixture_third</a>' }), 'more_names'],
  ['pictures with links', header({ pictures: `<a href="/${other}/"><img width="20" height="20"></a>` }), 'picture_links'],
  ['two others', header({ names: [other, 'fixture_third'], below: place }), 'names'],
  ['another word', header({ word: 'x', below: place }), 'row'],
  ['more words beside a place', header({ below: place }).replace(`>${selected}</a></div>`, `>${selected}</a><span> fixture</span></div>`), 'row'],
  ['a third picture', header({ pictures: '<img width="20" height="20">', below: place }), 'pictures'],
  ['text between the names', header().replace('<div>및</div>', '및'), 'row'],
  ['names in spans', header().replaceAll(/<div>(<a [^]*?<\/a>)<\/div>/g, '<span>$1</span>'), 'row'],
  ['a wider row', header({ below: '<div style="width:300px">fixture</div>' }), 'row'],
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
  const pages = [
    ...cases.map(([, html]) => [html, summaryStamp]),
    [header({ below: place }), 'no moment'],
  ];
  // One request for all of them: the page answers each within the same moment.
  const answers = JSON.parse(await invoke('evaluate', {
    script: `(()=>{const article=document.querySelector('article'),post=['${shortcode}','${selected}'];
      return JSON.stringify(${JSON.stringify(pages)}.map(([html,stamp])=>{
        article.querySelector('header').innerHTML=html;article.querySelector('time').dateTime=stamp;
        return [InstagramProbe.transportPublication(...post,true),InstagramProbe.transportAssociation(...post,true),
          InstagramProbe.transportPublication(...post,false)].map((said)=>JSON.parse(said));}));})()`,
  }));
  assert.equal(answers.length, pages.length);
  for (const [index, [name, , step]] of [...cases, ['no moment', null, 'publication']].entries()) {
    const [published, captured, direct] = answers[index];
    // Without the way through the list of the profile, two names prove nothing.
    assert.notEqual(direct.kind, 'publication', name);
    if (step) {
      const { shape, ...refused } = published;
      assert.deepEqual(
        refused,
        { kind: 'loading', reason: 'owner_conflict', detail: `author_pair_${step}` },
        name,
      );
      // The log learns what the header looks like in fixed words, and nothing that stands there.
      assert(shape.length && shape.every((word) => /^pair_[a-z_]+$/.test(word)), name);
      for (const word of shapes[name] ?? []) assert(shape.includes(`pair_${word}`), `${name}: ${shape}`);
      assert.deepEqual(captured, { kind: 'missing' }, name);
      continue;
    }
    assert.deepEqual(captured, { kind: 'association', association }, name);
    assert.deepEqual(published, {
      kind: 'publication', owners: [selected], candidates: [{ source: 'permalink_time', timestamp: summaryStamp }],
    }, name);
  }
  result.namedPair = cases.length;
}
