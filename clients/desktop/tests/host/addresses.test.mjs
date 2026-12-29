// Which addresses the app takes for a page of Instagram.
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { addressURL, canonicalRoute, instagramURL, publicAddress, sameRoute } from '../../out/test/host/browser/addresses.mjs';
import { isPostAddress, postAddress, profileAddress, signingIn } from '../../out/test/host/instagram/instagram.mjs';

test('only the pages of Instagram itself count', () => {
  for (const right of ['https://www.instagram.com/demo_haru/', 'https://instagram.com/p/Ab_1/?a=1']) assert.ok(instagramURL(right), right);
  for (const wrong of ['http://www.instagram.com/', 'https://www.instagram.com.example/', 'https://a.instagram.com/', 'https://www.instagram.com:81/', 'https://name@www.instagram.com/', 'x', ''])
    assert.ok(!instagramURL(wrong), wrong);
  assert.equal(addressURL(' @Demo_Haru '), 'https://www.instagram.com/demo_haru/');
  assert.throws(() => addressURL('https://example.com/'));
  assert.equal(publicAddress('https://www.instagram.com/p/Ab_1/?secret=1'), 'https://www.instagram.com/p/Ab_1/');
  assert.equal(publicAddress('https://example.com/'), 'https://www.instagram.com/');
});

test('a post and a profile have one form', () => {
  assert.equal(postAddress('Ab_1'), 'https://www.instagram.com/p/Ab_1/');
  assert.equal(profileAddress('demo_haru'), 'https://www.instagram.com/demo_haru/');
  assert.equal(canonicalRoute('https://instagram.com/reel/Ab_1', false), postAddress('Ab_1'));
  assert.equal(canonicalRoute(`${postAddress('Ab_1')}?img_index=2`, false), null);
  assert.ok(sameRoute(`${postAddress('Ab_1')}?img_index=2`, postAddress('Ab_1')));
  assert.ok(isPostAddress(postAddress('Ab_1')));
  for (const wrong of [postAddress(''), postAddress('a/p/b'), postAddress('a'.repeat(65)), `${postAddress('a')}?b`, `x${postAddress('a')}`, 'https://www.instagram.com/p/a']) assert.ok(!isPostAddress(wrong), wrong);
});

test('the pages on which Instagram asks for something', () => {
  for (const page of ['accounts/login/', 'challenge/1/']) assert.ok(signingIn(`https://www.instagram.com/${page}`), page);
  for (const page of ['', 'accounts_of_haru/', 'demo_haru/']) assert.ok(!signingIn(`https://www.instagram.com/${page}`), page);
});
