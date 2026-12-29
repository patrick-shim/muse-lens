// The pages of these cases, as Instagram would send them.
import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { join } from 'node:path';
import {
  blocker, canonicalSummaryMarkup, canonicalSummaryVariant, challengeRoute, collaboratorFixture,
  hiddenViewMinimizedCase, loginRoute, nextPost, post, profile, queriedPost, sourceRoot, summaryCase,
  tileImage,
} from './fixtures.mjs';

/** Answers what the browser asks for. */
export async function pages(world) {
  const {
    caseName, historyVariant, historyDestination, profileRequested, held, requested, directCase, result,
  } = world;
  const membershipTiles = ['LoadingFixtureOne', 'LoadingFixtureTwo', 'LoadingFixtureThree']
    .map(
      (code, index) =>
        `<div class="cell"><a class="tile" ${index === 0 ? 'id="foreign-target"' : ''} href="https://www.instagram.com/${index === 0 ? 'fixture_foreign/p' : 'p'}/${code}/"><img class="photo" src="${tileImage(200)}" alt="Private fixture marker"></a></div>`,
    )
    .join('');
  const desktopFixture = ['split-next', 'shared-canonical'].includes(caseName)
    ? await readFile(join(sourceRoot, '../shared/Tests/Browser/desktop-post.html'), 'utf8')
    : '';
  const html = historyVariant
    ? `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${profile}"><title>Owned history profile fixture</title><style>body{margin:0}main{min-height:3800px}header{height:64px}#sentinel{margin-top:1200px;height:150px}#sentinel a{display:block;width:240px;height:64px}dialog{position:fixed;inset:40px;width:400px;height:300px}</style><main><header><a href="${profile}">loading_fixture</a></header><div id="sentinel"></div></main><script>
      window.historyFixture={profileDocument:__PROFILE_DOCUMENT__,persisted:false};
      addEventListener('pageshow',event=>{window.historyFixture.persisted=event.persisted});
      const observer=new IntersectionObserver(entries=>{if(entries.some(entry=>entry.isIntersecting)){
        const anchor=document.createElement('a');anchor.href=${JSON.stringify(historyDestination)};anchor.textContent='Hydrated owned post';anchor.dataset.hydrated='original-grid';
        ${historyVariant[1] ? `anchor.addEventListener('click',event=>{event.preventDefault();history.pushState({fixture:'post'},'',anchor.href);document.querySelector('link[rel="canonical"]').href=anchor.href;const modal=document.createElement('dialog');modal.open=true;modal.innerHTML='<article data-document="spa"><header>loading_fixture</header><ol><li data-slide="${historyVariant[2] ? 2 : 1}">SPA carousel photo</li></ol></article>';document.body.append(modal)});addEventListener('popstate',()=>{if(location.pathname===${JSON.stringify(new URL(profile).pathname)}){document.querySelector('dialog')?.remove();document.querySelector('link[rel="canonical"]').href=${JSON.stringify(profile)}}});` : ''}
        document.getElementById('sentinel').append(anchor);observer.disconnect();
      }});observer.observe(document.getElementById('sentinel'));
      </script>`
    : caseName === 'membership-diagnostics'
      ? `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${profile}"><title>Membership diagnostics fixture</title><style>body{margin:0}main{width:700px}header{height:40px}.row{display:flex;gap:8px}.cell,.tile,.photo{display:block;width:200px;height:200px}.cell{flex:0 0 200px}</style><template id="membership-template"><main><div><header><a href="${profile}">loading_fixture</a><span>PRIVATE_DIAGNOSTIC_CANARY</span></header><div><div role="tablist"><a role="link" aria-selected="true" href="${profile}">Posts</a></div><div role="tabpanel"></div></div><hr><div id="collection"><div data-wrapper="1"><div data-wrapper="2"><div data-wrapper="3"><div data-wrapper="4"><div id="row-grid"><div class="row">${membershipTiles}</div></div></div></div></div></div></div></div></main></template><main id="current-fixture">Preparing membership fixture</main>`
      : caseName === 'scroll'
        ? `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${profile}"><title>Owned scrolling profile fixture</title><style>body{margin:0}main{min-height:3600px}header{height:64px}.spacer{height:740px}#sentinel{height:48px}</style><main><header><a href="${profile}">loading_fixture · 28 posts</a></header><div class="spacer"></div><div id="sentinel">Offscreen hydration sentinel</div><div id="posts"></div></main><script>
        window.fixtureScrolling={frames:0,intersections:0};
        const frame=()=>{window.fixtureScrolling.frames++;if(window.fixtureScrolling.frames<120)requestAnimationFrame(frame)};requestAnimationFrame(frame);
        const observer=new IntersectionObserver(entries=>{if(entries.some(entry=>entry.isIntersecting)){
          window.fixtureScrolling.intersections++;
          const anchor=document.createElement('a');anchor.href=${JSON.stringify(post)};anchor.textContent='Hydrated owned post';
          document.getElementById('posts').append(anchor);observer.disconnect();
        }});observer.observe(document.getElementById('sentinel'));
        </script>`
        : caseName === hiddenViewMinimizedCase
          ? '<!doctype html><meta charset="utf-8"><title>Hidden native view profile fixture</title><main data-fixture="hidden-ready">Fresh profile document</main>'
        : caseName === 'minimized'
          ? `<!doctype html><meta charset="utf-8"><title>Cold minimized profile fixture</title><main><div id="sentinel">Profile hydration sentinel</div><div id="posts"></div></main><script>
        window.fixtureRendering={frames:0,intersections:0};
        const frame=()=>{window.fixtureRendering.frames++;if(window.fixtureRendering.frames<12)requestAnimationFrame(frame)};
        requestAnimationFrame(frame);
        const observer=new IntersectionObserver(entries=>{if(entries.some(entry=>entry.isIntersecting)){
          window.fixtureRendering.intersections++;
          const anchor=document.createElement('a');anchor.href=${JSON.stringify(post)};anchor.textContent='Hydrated owned post';
          document.getElementById('posts').append(anchor);observer.disconnect();
        }});observer.observe(document.getElementById('sentinel'));
        </script>`
          : [
                'anchor',
                'carousel-reload',
                'split-next',
                'shared-canonical',
                summaryCase,
                'settlement',
              ].includes(caseName)
            ? `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${profile}"><title>Owned profile fixture</title><main><header><a href="${profile}">loading_fixture</a></header><p><a href="${caseName === 'carousel-reload' ? queriedPost : post}">Open owned fixture post</a></p></main>`
            : caseName === 'uncommitted'
              ? '<!doctype html><meta charset="utf-8"><title>Isolated profile fixture</title><main style="width:400px;height:200px">Committed profile</main>'
              : `<!doctype html><meta charset="utf-8"><title>Isolated loading fixture</title>
      <script>window.loadingFixture='committed'</script>
      <script src="${blocker}"></script><main>Loaded after the held script</main>`;
  const memoryResponse = async (incoming) => {
    assert.equal(incoming.method, 'GET');
    if (incoming.url === profile) {
      world.profileRequests++;
      profileRequested.resolve();
      if (caseName === 'direct-worklist')
        return new Response('<!doctype html><main>Ownership document fixture</main>', {
          status: world.ownershipGridStatus,
          headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
        });
      if (caseName === 'profile-commit') {
        const round = world.profileCommitRound;
        assert(round);
        round.requested.resolve();
        await round.headers.promise;
        if (round.kind === 'login' || round.kind === 'challenge')
          return Response.redirect(round.kind === 'login' ? loginRoute : challengeRoute, 302);
        return new Response(
          round.kind === 'rate_limited'
            ? '<!doctype html><html><head></head><body></body></html>'
            : `<!doctype html><meta charset="utf-8"><main>Fresh owned profile</main><script>window.loadingFixture='committed'</script>${round.kind === 'healthy' ? `<script src="${blocker}"></script>` : ''}`,
          {
            status: round.kind === 'rate_limited' ? 429 : 200,
            headers: {
              'Content-Type': 'text/html; charset=utf-8',
              'Content-Security-Policy': "default-src 'none'; script-src 'self' 'unsafe-inline'",
              'Cache-Control': 'no-store',
            },
          },
        );
      }
      if (caseName === 'uncommitted') await held.promise;
      return new Response(html.replaceAll('__PROFILE_DOCUMENT__', String(world.profileRequests)), {
        headers: {
          'Content-Type': 'text/html; charset=utf-8',
          'Content-Security-Policy': `default-src 'none'; script-src 'self' 'unsafe-inline'; ${historyVariant || ['scroll', 'membership-diagnostics'].includes(caseName) ? "style-src 'unsafe-inline'; " : ''}${caseName === 'membership-diagnostics' ? 'img-src data:; ' : ''}connect-src 'none'; frame-src 'none'; object-src 'none'`,
          'Cache-Control': 'no-store',
        },
      });
    }
    if (incoming.url === blocker) {
      if (caseName === 'direct-worklist' && world.directResource) {
        world.directResource.requested.resolve();
        await world.directResource.resume.promise;
        return new Response('window.ownershipFixtureResourceLoaded=true', {
          headers: { 'Content-Type': 'application/javascript', 'Cache-Control': 'no-store' },
        });
      }
      if (caseName === 'profile-commit') {
        const round = world.profileCommitRound;
        assert(round && round.kind === 'healthy');
        round.resourceRequested.resolve();
        await round.resources.promise;
        return new Response('window.loadingFixtureFinished=true', {
          headers: { 'Content-Type': 'application/javascript', 'Cache-Control': 'no-store' },
        });
      }
      requested.resolve();
      await held.promise;
      return new Response('window.loadingFixtureFinished=true', {
        headers: { 'Content-Type': 'application/javascript', 'Cache-Control': 'no-store' },
      });
    }
    if (
      ['direct-worklist', 'profile-commit'].includes(caseName) &&
      [loginRoute, challengeRoute].includes(incoming.url)
    )
      return new Response(
        incoming.url === loginRoute ? '<input name="username">' : '<main>Review required</main>',
        {
          headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
        },
      );
    if (
      incoming.url === post ||
      incoming.url === queriedPost ||
      ((directCase || caseName === 'http-rate-limit') &&
        incoming.url === nextPost)
    ) {
      world.postRequests++;
      if (caseName === 'profile-commit')
        return new Response('<!doctype html><html><head></head><body></body></html>', {
          status: 429,
          headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
        });
      if (caseName === 'http-rate-limit')
        return new Response('<!doctype html><html><head></head><body></body></html>', {
          status: incoming.url === nextPost ? 429 : 200,
          statusText: 'PRIVATE_RATE_STATUS_CANARY',
          headers: {
            'Content-Type': 'text/html; charset=utf-8',
            'X-Private-Fixture': 'PRIVATE_RATE_HEADER_CANARY',
            'Retry-After': '90',
            'Content-Security-Policy': "default-src 'none'",
            'Cache-Control': 'no-store',
          },
        });
      if (directCase) {
        if (incoming.url === nextPost && world.directHold && !world.directHold.taken) {
          world.directHold.taken = true;
          world.directHold.requested.resolve();
          await world.directHold.resume.promise;
        }
        if (incoming.url === nextPost && world.redirectDirectRoute)
          return Response.redirect(world.redirectDirectRoute, 302);
        if (incoming.url === nextPost && world.redirectDirectPost) return Response.redirect(post, 302);
        if (incoming.url === nextPost && world.directResponse429)
          return new Response('<!doctype html><html><head></head><body></body></html>', {
            status: 429,
            headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
          });
        if (incoming.url === nextPost && world.delayDirectTarget) {
          world.delayDirectTarget = false;
          result.replacementDelayedTargetResponses = 1;
          await new Promise((resolve) => setTimeout(resolve, 150));
        }
        const canonical = incoming.url === nextPost ? nextPost : post;
        return new Response(
          `<!doctype html><meta charset="utf-8"><link rel="canonical" href="${canonical}"><title>Direct post fixture</title><main><article data-document="${world.postRequests}"><header><a href="${profile}">loading_fixture</a></header><ol><li data-slide="1">First carousel photo</li><li data-slide="2" hidden>Second carousel photo</li></ol><button>Next slide</button></article></main><script>
            document.querySelector('button').addEventListener('click',()=>{
              document.querySelector('[data-slide="1"]').hidden=true;
              document.querySelector('[data-slide="2"]').hidden=false;
              ${canonical === post ? "history.replaceState(history.state,'',location.pathname+'?img_index=2');" : ''}
            });
            </script>${incoming.url === nextPost && world.directResource
            ? `<script async src="${blocker}"></script>` : ''}`,
          {
            headers: {
              'Content-Type': 'text/html; charset=utf-8',
              'Content-Security-Policy': "default-src 'none'; script-src 'self' 'unsafe-inline'",
              'Cache-Control': 'no-store',
            },
          },
        );
      }
      if (['split-next', 'shared-canonical'].includes(caseName)) {
        const html = desktopFixture
          .replaceAll('__DESKTOP_KIND__', world.desktopVariant)
          .replaceAll('fixture_owner', 'loading_fixture')
          .replaceAll('FixtureOne', 'LoadingFixtureOne');
        const body = world.desktopVariant === canonicalSummaryVariant
          ? html.replace('</body>', `${canonicalSummaryMarkup}</body>`)
          : html;
        return new Response(body, {
          headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
        });
      }
      if (caseName === summaryCase)
        return new Response(collaboratorFixture(world.summaryVariant), {
          headers: {
            'Content-Type': 'text/html; charset=utf-8',
            'Content-Security-Policy': "default-src 'none'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src blob:",
            'Cache-Control': 'no-store',
          },
        });
      if (caseName === 'carousel-reload' || historyVariant) {
        const activeSlide = incoming.url === queriedPost ? 2 : 1;
        return new Response(
          `<!doctype html><meta charset="utf-8"><title>Carousel fixture</title><main><article data-document="${world.postRequests}"><header><a href="${profile}">loading_fixture</a></header><ol><li data-slide="1" ${activeSlide === 1 ? '' : 'hidden'}>First carousel photo</li><li data-slide="2" ${activeSlide === 2 ? '' : 'hidden'}>Second carousel photo</li></ol></article></main>${historyVariant ? '<script>window.historyFixture={profileDocument:null,persisted:false};addEventListener("pageshow",event=>{window.historyFixture.persisted=event.persisted})</script>' : ''}`,
          {
            headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
          },
        );
      }
      return new Response(
        '<!doctype html><meta charset="utf-8"><title>Owned post fixture</title><main><article>Fixture post document</article></main>',
        {
          headers: { 'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store' },
        },
      );
    }
    throw new Error('unexpected fixture request');
  };
  return memoryResponse;
}
