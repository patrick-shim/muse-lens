import assert from 'node:assert/strict';
import { test } from 'node:test';
import { runInNewContext } from 'node:vm';
import { deferred, fixture, privateFailure, profile } from './browser-world.mjs';

function committedReload(f, finalAddress) {
  const loads = [];
  f.contents.replace = (url, _script, gesture) => {
    assert.equal(gesture, false);
    loads.push(url);
    f.contents.address = finalAddress ?? url;
    f.contents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: false, url });
    f.contents.emit('did-navigate', {}, f.contents.address);
    f.contents.emit('did-finish-load');
    return Promise.resolve('reload_started');
  };
  return loads;
}

test('reload route guard: observed display state and canonical aliases retain exact identity', async () => {
  const post = 'https://www.instagram.com/p/RouteCode_1/';
  const cases = [
    [post.slice(0, -1), post],
    [`${post}?img_index=2`, post],
    [`${post}?display=1#slide2`, post],
    ['https://instagram.com/p/RouteCode_1/', post],
    ['https://www.instagram.com/reel/RouteCode_1/', post],
    ['https://www.instagram.com/tv/RouteCode_1/', post],
    ['https://www.instagram.com:443/p/RouteCode_1/', post],
    ['https://www.instagram.com/FIXTURE_OWNER/?display=grid', profile],
    ['https://instagram.com/fixture_owner#grid', profile],
  ];
  for (const [observed, requested] of cases) {
    const f = await fixture();
    f.contents.address = observed;
    const loads = committedReload(f);
    const facts = [];
    assert.equal(
      await f.invoke(f.request('reload', { url: requested }), (value) => facts.push(value)),
      'reload_scheduled',
      observed,
    );
    assert.deepEqual(loads, [requested]);
    assert.deepEqual(facts, []);
    assert.equal(f.contents.crashes, 0);
  }
});

test('reload route guard: unsafe or different observed identities never dispatch a load', async () => {
  const post = 'https://www.instagram.com/p/RouteCode_1/';
  const cases = [
    'https://www.instagram.com/x/../p/RouteCode_1/',
    'https://www.instagram.com/%2e/p/RouteCode_1/',
    'https://www.instagram.com/x/%2E%2E/p/RouteCode_1/',
    'https://www.instagram.com//p/RouteCode_1/',
    'https://www.instagram.com/p//RouteCode_1/',
    'https://www.instagram.com/p/RouteCode_1//',
    'https://www.instagram.com\\p\\RouteCode_1/',
    ` ${post}`,
    `${post}\n`,
    'https://fixture@www.instagram.com/p/RouteCode_1/',
    'https://fixture:private@www.instagram.com/p/RouteCode_1/',
    'https://www.instagram.com:444/p/RouteCode_1/',
    'https://www.instagram.com.evil.test/p/RouteCode_1/',
    'http://www.instagram.com/p/RouteCode_1/',
    'https://www.instagram.com/fixture_owner/p/RouteCode_1/',
    'https://www.instagram.com/p/routecode_1/',
    'https://www.instagram.com/p/OtherCode/',
    'https://www.instagram.com/p/RouteCode_1/extra/',
    'https://www.instagram.com/story/RouteCode_1/',
    'https://www.instagram.com/p/%52outeCode_1/',
    'https://www.instagram.com/',
  ];
  for (const observed of cases) {
    const f = await fixture();
    f.contents.address = observed;
    const loads = committedReload(f);
    const facts = [];
    await assert.rejects(
      f.invoke(f.request('reload', { url: post }), (value) => facts.push(value)),
      (error) => error.code === 'navigation_failed',
      observed,
    );
    assert.deepEqual(loads, []);
    assert.deepEqual(facts, []);
    assert.equal(f.contents.crashes, 0);
  }
});

test('reload route guard: requested display state and malformed routes remain forbidden', async () => {
  const post = 'https://www.instagram.com/p/RouteCode_1/';
  const cases = [
    `${post}?img_index=2`,
    `${post}#slide2`,
    `${post}?`,
    `${post}#`,
    'https://www.instagram.com/x/../p/RouteCode_1/',
    'https://www.instagram.com/%2e/p/RouteCode_1/',
    'https://fixture@www.instagram.com/p/RouteCode_1/',
    'https://www.instagram.com:444/p/RouteCode_1/',
    'https://www.instagram.com//p/RouteCode_1/',
    'https://www.instagram.com/fixture_owner/p/RouteCode_1/',
  ];
  for (const requested of cases) {
    const f = await fixture();
    f.contents.address = post;
    const loads = committedReload(f);
    await assert.rejects(
      f.invoke(f.request('reload', { url: requested })),
      (error) => error.code === 'navigation_failed',
      requested,
    );
    assert.deepEqual(loads, []);
    assert.equal(f.contents.crashes, 0);
  }
});

test('reload route guard: post-load identity accepts observed aliases only after a fresh document', async () => {
  const post = 'https://www.instagram.com/p/RouteCode_1/';
  for (const finalAddress of [
    `${post}?img_index=1#slide`,
    'https://instagram.com/reel/RouteCode_1/',
  ]) {
    const f = await fixture();
    f.contents.address = post;
    const loads = committedReload(f, finalAddress);
    assert.equal(await f.invoke(f.request('reload', { url: post })), 'reload_scheduled');
    assert.deepEqual(loads, [post]);
    assert.equal(f.contents.crashes, 0);
  }
  for (const finalAddress of [
    'https://www.instagram.com/p/OtherCode/',
    'https://www.instagram.com/fixture_owner/p/RouteCode_1/',
    'https://www.instagram.com/x/../p/RouteCode_1/',
  ]) {
    const f = await fixture();
    f.contents.address = post;
    const loads = committedReload(f, finalAddress);
    await assert.rejects(
      f.invoke(f.request('reload', { url: post })),
      (error) => error.code === 'navigation_failed',
    );
    assert.deepEqual(loads, [post]);
    assert.equal(f.contents.crashes, 0);
  }
  const f = await fixture();
  f.contents.address = `${post}?img_index=2`;
  let loads = 0;
  f.contents.replace = () => {
    loads++;
    f.contents.emit('did-start-navigation', {
      isMainFrame: true,
      isSameDocument: false,
      url: post,
    });
    f.contents.emit('did-finish-load');
    return Promise.resolve('reload_started');
  };
  await assert.rejects(
    f.invoke(f.request('reload', { url: post })),
    (error) => error.code === 'timeout',
  );
  assert.equal(loads, 1, 'accepting an alias must retain the fresh-document epoch requirement');
  assert.equal(f.contents.crashes, 1, 'an unproven commit retains the unknown-mutation fuse');
});

const reloadEvents = [
  'did-start-navigation',
  'did-finish-load',
  'did-fail-load',
  'destroyed',
  'render-process-gone',
];
const listenerCounts = (contents) => reloadEvents.map((event) => contents.listenerCount(event));

test('reload lifecycle: only a fresh main-frame navigation and exact acknowledgment complete the command', async () => {
  for (const boundary of ['success', 'wrong_frame', 'wrong_ack', 'superseded']) {
    const f = await fixture();
    const before = listenerCounts(f.contents);
    const facts = [];
    f.contents.replace = () => {
      f.contents.emit('did-start-navigation', {
        isMainFrame: false,
        isSameDocument: false,
        url: profile,
      });
      f.contents.emit('did-fail-load', {}, -105, 'PRIVATE_SUBFRAME', 'PRIVATE_URL', false);
      f.contents.emit('did-finish-load');
      if (boundary !== 'wrong_frame') {
        f.contents.emit('did-start-navigation', {
          isMainFrame: true,
          isSameDocument: false,
          url: profile,
        });
        f.contents.emit('did-start-navigation', {
          isMainFrame: true,
          isSameDocument: true,
          url: profile,
        });
        if (boundary === 'superseded')
          f.contents.emit('did-start-navigation', {
            isMainFrame: true,
            isSameDocument: false,
            url: profile,
          });
        f.contents.emit('did-navigate', {}, profile);
        f.contents.emit('did-fail-load', {}, -105, 'PRIVATE_SUBFRAME', 'PRIVATE_URL', false);
        f.contents.emit('did-finish-load');
      }
      return Promise.resolve(boundary === 'wrong_ack' ? 'unclassified' : 'reload_started');
    };
    const work = f.invoke(f.request('reload', { url: profile }), (value) => facts.push(value));
    if (boundary === 'success') assert.equal(await work, 'reload_scheduled');
    else
      await assert.rejects(
        work,
        (error) => error.code === (boundary === 'wrong_frame' ? 'timeout' : 'navigation_failed'),
      );
    assert.equal(f.contents.crashes, boundary === 'success' ? 0 : 1);
    assert.deepEqual(facts, []);
    assert.deepEqual(listenerCounts(f.contents), before, boundary);
  }
});

test('reload lifecycle: native failure and destruction clean up before any later event', async () => {
  for (const boundary of ['native_failure', 'destroyed']) {
    const f = await fixture();
    const before = listenerCounts(f.contents);
    const facts = [];
    f.contents.replace = () => {
      f.contents.emit('did-start-navigation', {
        isMainFrame: true,
        isSameDocument: false,
        url: profile,
      });
      if (boundary === 'destroyed') f.contents.close();
      else f.contents.emit('did-fail-load', {}, -105, 'PRIVATE_NATIVE_ERROR', 'PRIVATE_URL', true);
      return Promise.resolve('reload_started');
    };
    await assert.rejects(
      f.invoke(f.request('reload', { url: profile }), (value) => {
        assert.equal(f.contents.crashes, 0);
        facts.push(value);
      }),
      (error) => error.code === 'navigation_failed',
    );
    assert.equal(facts.length, boundary === 'native_failure' ? 1 : 0);
    if (facts.length) {
      assert.equal(facts[0].reason, 'load_rejected');
      assert.equal(facts[0].nativeError, -105);
      assert.doesNotMatch(JSON.stringify(facts), /PRIVATE/);
    }
    assert.equal(f.contents.crashes, boundary === 'destroyed' ? 0 : 1);
    assert.deepEqual(listenerCounts(f.contents), before, boundary);
    f.contents.emit('did-fail-load', {}, -3, 'PRIVATE_LATE_ERROR', 'PRIVATE_URL', true);
    assert.equal(facts.length, boundary === 'native_failure' ? 1 : 0);
  }
});

test('reload lifecycle: unknown acknowledgment and cancellation retain the quarantine fuse and remove listeners', async () => {
  for (const cancelled of [false, true]) {
    const f = await fixture();
    const before = listenerCounts(f.contents);
    const pending = deferred();
    const facts = [];
    f.contents.replace = () => {
      f.contents.emit('did-start-navigation', {
        isMainFrame: true,
        isSameDocument: false,
        url: profile,
      });
      f.contents.emit('did-navigate', {}, profile);
      f.contents.emit('did-finish-load');
      return pending.promise;
    };
    const work = f.invoke(f.request('reload', { url: profile }), (value) => facts.push(value));
    if (cancelled) f.controller.abort();
    await assert.rejects(work, (error) => error.code === (cancelled ? 'cancelled' : 'timeout'));
    assert.equal(f.contents.crashes, 1);
    assert.deepEqual(listenerCounts(f.contents), before);
    pending.reject(privateFailure(-3).error);
    await Promise.resolve();
    f.contents.emit('did-fail-load', {}, -3, 'PRIVATE_LATE_ERROR', 'PRIVATE_URL', true);
    assert.deepEqual(facts, []);
  }
});

test('reload dispatch: changed page ownership or an expired script never mutates the document', async () => {
  for (const boundary of ['route', 'deadline']) {
    const f = await fixture();
    let mutations = 0;
    const before = listenerCounts(f.contents);
    f.contents.replace = (_url, script) =>
      Promise.resolve(
        runInNewContext(script, {
          Date: { now: () => (boundary === 'deadline' ? Number.MAX_SAFE_INTEGER : Date.now()) },
          location: {
            href: boundary === 'route' ? `${profile}foreign` : profile,
            replace: () => mutations++,
          },
        }),
      );
    await assert.rejects(
      f.invoke(f.request('reload', { url: profile })),
      (error) => error.code === 'navigation_failed',
    );
    assert.equal(mutations, 0);
    assert.equal(f.contents.crashes, 1);
    assert.deepEqual(listenerCounts(f.contents), before);
  }
});

test('reload dispatch: only an exact canonical post entry is tagged with opaque state and the same deadline', async () => {
  const post = 'https://www.instagram.com/p/RouteCode_1/';
  for (const boundary of ['post', 'query', 'profile', 'expired_during_tag', 'tag_refused']) {
    const f = await fixture();
    const requested = boundary === 'profile' ? profile : post;
    f.contents.address = boundary === 'query' ? `${post}?img_index=2` : requested;
    const opaqueState = { fixture: 'opaque_state' };
    const tags = [];
    let navigations = 0,
      clock = Date.now();
    const location = {
      href: f.contents.address,
      replace(url) {
        navigations++;
        this.href = url;
        f.contents.address = url;
        f.contents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: false, url });
        f.contents.emit('did-navigate', {}, url);
        f.contents.emit('did-finish-load');
      },
    };
    const history = {
      state: opaqueState,
      replaceState(state, title, url) {
        assert.equal(
          state,
          opaqueState,
          'the page-owned state is passed through without inspection or serialization',
        );
        assert.equal(title, '');
        tags.push(url);
        if (boundary !== 'tag_refused') {
          location.href = url;
          f.contents.address = url;
          f.contents.emit('did-start-navigation', { isMainFrame: true, isSameDocument: true, url });
        }
        if (boundary === 'expired_during_tag') clock = Number.MAX_SAFE_INTEGER;
      },
    };
    f.contents.replace = (_url, script) =>
      Promise.resolve(runInNewContext(script, { location, history, Date: { now: () => clock } }));
    const work = f.invoke(f.request('reload', { url: requested }));
    const refused = ['expired_during_tag', 'tag_refused'].includes(boundary);
    if (refused) await assert.rejects(work, (error) => error.code === 'navigation_failed');
    else assert.equal(await work, 'reload_scheduled');
    assert.deepEqual(tags, ['query', 'profile'].includes(boundary) ? [] : [`${post}?img_index=1`]);
    assert.equal(
      navigations,
      refused ? 0 : 1,
      'no fresh navigation may follow an expired or unconfirmed tag',
    );
    assert.equal(f.contents.crashes, refused ? 1 : 0);
  }
});

test('reload completion: changed invocation, generation or closed ownership refuses the finished document', async () => {
  for (const boundary of ['invocation', 'generation', 'closed']) {
    const f = await fixture();
    const before = listenerCounts(f.contents);
    f.contents.replace = () => {
      f.contents.emit('did-start-navigation', {
        isMainFrame: true,
        isSameDocument: false,
        url: profile,
      });
      f.contents.emit('did-navigate', {}, profile);
      if (boundary === 'closed') f.browser.open = false;
      else f.browser[boundary]++;
      f.contents.emit('did-finish-load');
      return Promise.resolve('reload_started');
    };
    await assert.rejects(
      f.invoke(f.request('reload', { url: profile })),
      (error) => error.code === 'navigation_failed',
    );
    assert.equal(
      f.contents.crashes,
      0,
      'the finished navigation has no ambiguous pending mutation',
    );
    assert.deepEqual(listenerCounts(f.contents), before);
  }
});
