(() => {
  const boundedCount = value => {
    const number = Number(value);
    if (!Number.isFinite(number) || number < 0) return 0;
    return Math.min(1000000, Math.floor(number));
  };
  function visible(el) {
    if (!el) return false;
    const r = el.getBoundingClientRect();
    const viewportWidth = Number(window.innerWidth || document.documentElement?.clientWidth || 0);
    const viewportHeight = Number(window.innerHeight || document.documentElement?.clientHeight || 0);
    if (!Number.isFinite(r.width) || !Number.isFinite(r.height) ||
        !Number.isFinite(r.left) || !Number.isFinite(r.right) ||
        !Number.isFinite(r.top) || !Number.isFinite(r.bottom) ||
        r.width <= 0 || r.height <= 0 || viewportWidth <= 0 || viewportHeight <= 0 ||
        r.right <= 0 || r.bottom <= 0 || r.left >= viewportWidth || r.top >= viewportHeight) {
      return false;
    }
    for (let node = el; node; node = node.parentElement) {
      const s = getComputedStyle(node);
      if (node.hidden === true || node.inert === true ||
          node.getAttribute?.('aria-hidden') === 'true' ||
          s.display === 'none' || s.visibility === 'hidden' ||
          s.contentVisibility === 'hidden' || Number(s.opacity) === 0) return false;
    }
    return true;
  }
  let origin = '', path = '';
  try {
    const parsedLocation = new URL(location.href);
    if (parsedLocation.protocol === 'https:' &&
        ['www.instagram.com', 'instagram.com'].includes(parsedLocation.hostname) &&
        (parsedLocation.port === '' || parsedLocation.port === '443') &&
        !parsedLocation.username && !parsedLocation.password) {
      // Only normalized origin/path identity crosses the adapter boundary.
      // Query and fragment display state remain inside this evaluation.
      origin = 'https://www.instagram.com';
      path = parsedLocation.pathname;
    }
  } catch (_) {}
  const main = document.querySelector('main');
  const article = document.querySelector('article');
  const hasMain = visible(main);
  const hasArticle = visible(article);
  const login = path.startsWith('/accounts/login') ||
    Array.from(document.querySelectorAll('input[name="username"]')).some(visible);
  const challengePath = /\/(challenge|checkpoint)\//.test(path) ||
    /\/accounts\/(confirm_email|verify|suspicious_login)\//.test(path);
  const notices = Array.from(document.querySelectorAll('[role="alert"], [role="dialog"], h1, h2'))
    .filter(visible).map(el => el.innerText || '').join('\n');
  const fallback = (!hasMain && !hasArticle) ? (document.body?.innerText || '') : '';
  const surfaced = `${notices}\n${fallback}`;
  const rateLimited = /try again later|please wait a few minutes|too many requests|we restrict certain activity|나중에 다시 시도|잠시 후 다시|특정 활동.*제한/i.test(surfaced);
  const loginWall = /log in to continue|로그인.*계속/i.test(surfaced);
  const verification = /confirm (it'?s|that) you|verify your identity|suspicious login|security code|본인.*확인|신원.*확인/i.test(surfaced);
  const visibility = ['visible', 'hidden', 'prerender', 'unloaded'].includes(document.visibilityState)
    ? document.visibilityState : 'unknown';
  const bodyPresent = Boolean(document.body);
  const bodyChildCount = boundedCount(document.body?.children?.length);
  const bodyNodeCount = boundedCount(document.body?.childNodes?.length);
  const scriptCount = boundedCount(document.scripts?.length);
  const styleSheetCount = boundedCount(document.styleSheets?.length);
  const resourceCount = boundedCount(
    typeof performance !== 'undefined' && performance.getEntriesByType
      ? performance.getEntriesByType('resource').length : 0
  );
  const shellCandidate = document.readyState === 'complete' && bodyPresent &&
    !hasMain && !hasArticle && bodyChildCount === 0 && bodyNodeCount === 0 &&
    scriptCount === 0 && styleSheetCount === 0 && resourceCount === 0;
  // Serializing Instagram's full document on every readiness poll is costly.
  // Measure markup only for the already tightly bounded empty-shell candidate.
  const htmlLength = shellCandidate
    ? boundedCount(document.documentElement?.outerHTML?.length) : 1000000;
  let rateLimitedResponse = false;
  try {
    const entries = origin && typeof performance !== 'undefined' &&
      typeof performance.getEntriesByType === 'function'
      ? performance.getEntriesByType('navigation') : [];
    if (entries.length === 1) {
      const entry = entries[0];
      if (entry.entryType === 'navigation' && entry.responseStatus === 429 &&
          typeof entry.name === 'string') {
        const response = new URL(entry.name);
        rateLimitedResponse = response.protocol === 'https:' &&
          ['www.instagram.com', 'instagram.com'].includes(response.hostname) &&
          (response.port === '' || response.port === '443') &&
          !response.username && !response.password && response.pathname === path;
      }
    }
  } catch (_) {}
  let state = 'ok', reason = '';
  if (login || loginWall) { state = 'login'; reason = login ? 'login' : 'login_notice'; }
  else if (challengePath || verification) { state = 'challenge'; reason = challengePath ? 'challenge_path' : 'verification_notice'; }
  else if (rateLimitedResponse || rateLimited) {
    state = 'rate_limited';
    reason = rateLimitedResponse ? 'rate_limit_response' : 'rate_limit_notice';
  }
  return JSON.stringify({
    ready: document.readyState,
    origin,
    path,
    state,
    reason,
    hasMain,
    hasArticle,
    visibility,
    bodyPresent,
    bodyChildCount,
    bodyNodeCount,
    scriptCount,
    styleSheetCount,
    resourceCount,
    htmlLength
  });
})()
