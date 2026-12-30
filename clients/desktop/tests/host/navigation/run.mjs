// Begins Electron for one case and reads what it told. No bootstrap, server, real Instagram, credentials or login.
import assert from 'node:assert/strict';
import { execFileSync, spawn } from 'node:child_process';
import { chmod, lstat, mkdir, mkdtemp, readFile, realpath, rm, writeFile } from 'node:fs/promises';
import { homedir } from 'node:os';
import { join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { X509Certificate } from 'node:crypto';
import { once } from 'node:events';
import { createServer } from 'node:https';
import {
  coldInitializationCases, deadline, hiddenViewMinimizedCase, historyCase, membershipNetworkCase,
  networkRateLimitCase, post, sourceRoot, summaryCase,
} from './fixtures.mjs';
import { test as run } from 'node:test';
import { assertPrivate } from '../system.mjs';

// Lines about the system around it, not about the app: services that a hosted Mac refuses, and
// those that a Linux without a desktop does not have.
const systemNoise = [
  /^(\d{4}-\d\d-\d\d [\d:.]+ Electron(?: Helper)?\[\d+:\d+\] XPC error for connection com\.apple\.backupd\.sandbox\.xpc: Connection invalid|\[\d+:\d{4}\/[\d.]+:ERROR:base\/process\/process_mac\.cc:\d+\] task_policy_set TASK_(?:CATEGORY|SUPPRESSION)_POLICY: .*)$/,
  /^\[\d+:\d{4}\/[\d.]+:(?:ERROR:dbus\/|WARNING:(?:media\/gpu\/vaapi|ui\/gl)\/|ERROR:(?:ui\/gl|gpu)\/).*$/,
  // The end of a program whose window has gone before it.
  /^\[\d+:\d{4}\/[\d.]+:FATAL:content\/child\/child_thread_impl\.cc:\d+\] Crashing because hung$/,
];

// Real windows: macOS and Windows have a desktop. On Linux a test server for windows and a
// window manager have to be there, so it is asked for:
//   MUSELENS_NAVIGATION_LOADING=1 xvfb-run -a sh -c 'openbox & node --test tests/host/navigation-*.test.mjs'
// MUSELENS_NAVIGATION_LOADING_TEST_ROOT is a private folder to work in instead of the one of the owner.
const linux = process.platform === 'linux';
export const test = !linux || process.env['MUSELENS_NAVIGATION_LOADING'] ? run : run.skip;
// Windows has it only as a part of Git.
const openssl = process.platform === 'win32' ? join(process.env['ProgramFiles'], 'Git', 'usr', 'bin', 'openssl.exe') : '/usr/bin/openssl';

/** `check` looks at what the case has told. */
export async function runCase(t, caseName, check) {
  const parent = await realpath(
    process.env['MUSELENS_NAVIGATION_LOADING_TEST_ROOT'] ?? homedir(),
  );
  const harness = await realpath(
    await mkdtemp(join(parent, 'muselens-navigation-loading-test-')),
  );
  await chmod(harness, 0o700);
  let child, closed, loopback;
  try {
    const info = await lstat(harness);
    assert(info.isDirectory() && !info.isSymbolicLink());
    assertPrivate(info);
    const { build } = await import('esbuild');
    const compiled = await build({
      stdin: {
        contents:
          "export { BrowserHost } from './src/host/browser/browser.ts'; export { NavigationRateLimitObserver } from './src/host/instagram/rate-limit-response.ts'; export { request as requestFrame } from './src/host/base/protocol.ts';",
        resolveDir: sourceRoot,
        sourcefile: 'navigation-loading-entry.ts',
        loader: 'ts',
      },
      outfile: join(harness, 'browser.mjs'),
      bundle: true,
      platform: 'node',
      format: 'esm',
      target: 'node24',
      external: ['electron'],
      logLevel: 'silent',
    });
    assert.equal(compiled.warnings.length, 0);
    for (const name of ['userData', 'sessionData', 'crashes', 'logs', 'tmp'])
      await mkdir(join(harness, name), { mode: 0o700 });
    await mkdir(join(harness, 'sessionData', 'Shared Dictionary', 'cache'), {
      mode: 0o700,
      recursive: true,
    });
    const environment = {
      ...process.env,
      MUSELENS_NAVIGATION_LOADING_HARNESS: harness,
      MUSELENS_NAVIGATION_LOADING_CASE: caseName,
      TMPDIR: join(harness, 'tmp'),
    };
    delete environment.ELECTRON_RUN_AS_NODE;
    delete environment.NODE_OPTIONS;
    let loopbackRequests = 0;
    if ([networkRateLimitCase,membershipNetworkCase,...coldInitializationCases].includes(caseName)) {
      const key = join(harness, 'loopback-key.pem');
      const cert = join(harness, 'loopback-cert.pem');
      const config = join(harness, 'loopback-openssl.cnf');
      await writeFile(
        config,
        '[req]\ndistinguished_name=dn\nx509_extensions=server\n[dn]\nCN=www.instagram.com\n[server]\nsubjectAltName=DNS:www.instagram.com\n',
        { mode: 0o600 },
      );
      execFileSync(
        openssl,
        [
          'req',
          '-batch',
          '-x509',
          '-nodes',
          '-newkey',
          'rsa:2048',
          '-sha256',
          '-days',
          '1',
          '-subj',
          '/CN=www.instagram.com',
          '-config',
          config,
          '-keyout',
          key,
          '-out',
          cert,
        ],
        { timeout: 5000, stdio: ['ignore', 'pipe', 'pipe'] },
      );
      const certBytes = await readFile(cert);
      loopback = createServer({ key: await readFile(key), cert: certBytes }, (request, response) => {
        loopbackRequests++;
        if (
          request.method !== 'GET' ||
          request.headers.host !== 'www.instagram.com' ||
          (coldInitializationCases.includes(caseName) ? request.url !== new URL(post).pathname :
            caseName === networkRateLimitCase ? request.url !== new URL(post).pathname :
            ![new URL(post).pathname,'/p/Membership404/','/p/Membership410/','/p/Membership429/','/p/Membership500/','/p/MembershipLogin/','/accounts/login/'].includes(request.url))
        ) {
          response.writeHead(404).end();
          return;
        }
        if (coldInitializationCases.includes(caseName)) {
          response.writeHead(200, {
            'Cache-Control': 'no-store',
            'Content-Security-Policy': "default-src 'none'",
            'Content-Type': 'text/html; charset=utf-8',
          }).end('<!doctype html><meta charset="utf-8"><title>Cold profile fixture</title><main>Isolated persistent profile</main>');
          return;
        }
        if (caseName === membershipNetworkCase) {
          if (request.url === '/p/MembershipLogin/') {
            response.writeHead(302,{'Location':'/accounts/login/','Cache-Control':'no-store'}).end();return;
          }
          const status = request.url === new URL(post).pathname || request.url === '/accounts/login/' ? 200 : Number(/Membership(\d+)/.exec(request.url)[1]);
          const canonical=`https://www.instagram.com${request.url}`;
          response.writeHead(status,{'Cache-Control':'no-store','Content-Type':'text/html; charset=utf-8',
            'Content-Security-Policy':"default-src 'none'; style-src 'unsafe-inline'"}).end(
            request.url === '/accounts/login/' ? '<!doctype html><main><input type="password"></main>' :
            `<!doctype html>${status===200 ? `<link rel="canonical" href="${canonical}">` : ''}<style>nav,main,article,header,a,time{display:block;min-height:24px}article{height:300px}</style><nav><a href="/direct/inbox/">Inbox</a></nav><main>${status===200 ? `<article><header><a href="/loading_fixture/">loading_fixture</a></header><a href="${canonical}"><time datetime="2026-01-01T00:00:00.000Z">January 1</time></a></article>` : status===429 ? 'Try again later' : 'Sorry, this page is unavailable.'}</main>`);
          return;
        }
        response
          .writeHead(429, {
            'Cache-Control': 'no-store',
            'Content-Security-Policy': "default-src 'none'",
            'Content-Type': 'text/html; charset=utf-8',
            'Retry-After': '90',
          })
          .end('<!doctype html><html><head></head><body></body></html>');
      });
      await once(loopback.listen(0, '127.0.0.1'), 'listening');
      environment.MUSELENS_NAVIGATION_LOADING_TLS_PORT = String(loopback.address().port);
      environment.MUSELENS_NAVIGATION_LOADING_TLS_CERT = new X509Certificate(
        certBytes,
      ).fingerprint256;
    }
    const { electron, quiet } = await import('../../fixtures/electron.mjs');
    child = spawn(
      electron,
      [
        ...quiet,
        ...(process.platform === 'linux' ? ['--no-sandbox'] : []),
        `--user-data-dir=${join(harness, 'userData')}`,
        `--crash-dumps-dir=${join(harness, 'crashes')}`,
        `--log-file=${join(harness, 'logs', 'chromium.log')}`,
        fileURLToPath(new URL('./electron.mjs', import.meta.url)),
      ],
      { cwd: harness, env: environment, stdio: ['ignore', 'pipe', 'pipe'] },
    );
    let output = '';
    for (const stream of [child.stdout, child.stderr])
      stream.on('data', (chunk) => {
        output += chunk.toString('utf8');
        if (Buffer.byteLength(output) > 65_536) child.kill('SIGTERM');
      });
    closed = new Promise((resolve, reject) => {
      child.once('error', reject);
      child.once('close', (code, signal) => resolve({ code, signal }));
    });
    const exit = await deadline(closed, caseName === summaryCase ? 40_000 : 25_000, 'Electron exit');
    if (output.trim()) t.diagnostic(`Electron output: ${output.trim()}`);
    const result = JSON.parse(await readFile(join(harness, 'result.json'), 'utf8'));
    t.diagnostic(JSON.stringify(result));
    assert.deepEqual(exit, { code: 0, signal: null });
    const own = output.split('\n').filter((line) => !systemNoise.some((noise) => noise.test(line))).join('\n').trim();
    assert.equal(own, '', 'isolated Electron emits no warnings or errors');
    assert.equal(result.failure, undefined);
    assert.equal(result.closed, true);
    assert.equal(result.electron, '45.8.2');
    if (
      !historyCase(caseName) &&
      ![
        'minimized',
        hiddenViewMinimizedCase,
        ...coldInitializationCases,
        'carousel-reload',
        'scroll',
        'shared-canonical',
        summaryCase,
        'settlement',
        'direct-worklist',
        'replacement-direct',
        'http-rate-limit',
        networkRateLimitCase,
        membershipNetworkCase,
        'profile-commit',
      ].includes(caseName)
    )
      assert.equal(result.windowHidden, true);
    assert.equal(
      result.rendererGone,
      caseName === 'profile-commit'
        ? 3 - result.neverBegan
        : caseName === 'direct-worklist'
          ? 2
          : ['settlement', 'replacement-direct'].includes(caseName)
            ? 1
            : 0,
    );
    check({ result, loopbackRequests });
  } finally {
    if (child && child.exitCode === null && child.signalCode === null) {
      child.kill('SIGKILL');
      await closed;
    }
    if (loopback?.listening) {
      const stopped = once(loopback, 'close');
      loopback.close();
      loopback.closeAllConnections();
      await stopped;
    }
    await rm(harness, { recursive: true, force: false });
    await assert.rejects(lstat(harness), { code: 'ENOENT' });
  }
}
