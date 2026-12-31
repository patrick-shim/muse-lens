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
        __INSTAGRAM_HOSTS__.includes(parsedLocation.hostname) &&
        (parsedLocation.port === '' || parsedLocation.port === '443') &&
        !parsedLocation.username && !parsedLocation.password) {
      // Only normalized origin/path identity crosses the adapter boundary.
      // Query and fragment display state remain inside this evaluation.
      origin = __INSTAGRAM_ORIGIN__;
      path = parsedLocation.pathname;
    }
  } catch (_) {}
  const main = document.querySelector('main');
  const article = document.querySelector('article');
  const hasMain = visible(main);
  const hasArticle = visible(article);
  const login = path.startsWith('/accounts/login') ||
    Array.from(document.querySelectorAll('input[name="username"]')).some(visible);
  const challengePath = /^\/(challenge|checkpoint)(\/|$)|^\/(auth_platform|consent)\/./.test(path) ||
    /^\/accounts\/(two_factor_authentication|confirm_email|confirm_phone|verify|suspicious_login|suspended|disabled)(\/|$)/.test(path) ||
    /^\/terms\/unblock(\/|$)/.test(path);
  // A post keeps its caption in a heading, and a profile what its owner says. Neither is
  // Instagram speaking, so on a page that shows one of them its own headings do not count.
  const content = hasArticle || Array.from(document.querySelectorAll('main time[datetime], main header img')).some(visible);
  const notices = Array.from(document.querySelectorAll('[role="alert"], [role="dialog"], h1, h2'))
    .filter(el => visible(el) && !(content && (el.closest('article') ||
      el.querySelector('article, time[datetime]') ||
      (el.closest('main') && !el.matches('[role="alert"], [role="dialog"]')))))
    .map(el => el.innerText || '').join('\n');
  const fallback = (!hasMain && !hasArticle) ? (document.body?.innerText || '') : '';
  const surfaced = `${notices}\n${fallback}`;
  // A check of Instagram asks for something and stands alone. A page that is still being drawn
  // asks for nothing yet, and one of a profile that is gone keeps the way to the rest of Instagram.
  const asksAlone = !content && !document.querySelector('a[href^="/direct/"], a[href^="/explore/"]') &&
    Array.from(document.querySelectorAll('button, input, select, textarea, a[href], [role="button"]')).some(visible) &&
    (document.body?.innerText || '').trim() !== '';
  const rateLimited = /please wait a few minutes|too many requests|we restrict certain activity|temporarily blocked|몇 분 (?:후|뒤|동안)|요청이 너무 많|활동.*제한|일시적으로.*차단/i.test(surfaced);
  // Instagram also says this when something of its own failed. It names no reason then.
  const unclear = /try again later|나중에 다시 시도|잠시 후 다시/i.test(surfaced);
  const loginWall = /log in to continue|로그인.*계속/i.test(surfaced);
  const verification = /confirm (it'?s|that) you|verify your identity|suspicious login|security code|confirm (that )?you(['’]?re| are) (a )?human|automated behavior|본인.*확인|신원.*확인|사람인지.*확인|로봇이 아닙니다|자동화된 (활동|행동)/i.test(surfaced);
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
          __INSTAGRAM_HOSTS__.includes(response.hostname) &&
          (response.port === '' || response.port === '443') &&
          !response.username && !response.password && response.pathname === path;
      }
    }
  } catch (_) {}
  // Only when the page names another language and its own buttons bear it out. When either is
  // unclear, as on a page that is still being drawn, it says nothing.
  function inAnotherLanguage() {
    const named = (document.documentElement?.lang || '').trim();
    if (!/^[a-z]{2,3}(?:[-_]|$)/i.test(named) || /^(?:en|ko)(?:[-_]|$)/i.test(named)) return false;
    const labels = Array.from(document.querySelectorAll('svg[aria-label], button[aria-label], [role="button"][aria-label]'))
      .filter(visible).map(el => (el.getAttribute('aria-label') || '').trim()).filter(Boolean);
    return labels.length >= 3 &&
      !labels.some(label => /[가-힣]|^(?:search|settings|notifications|new post|next|go back|close|like|comment|save|share|more options)$/i.test(label));
  }
  let state = 'ok', reason = '';
  if (login || loginWall) { state = 'login'; reason = login ? 'login' : 'login_notice'; }
  else if (challengePath || verification) { state = 'challenge'; reason = challengePath ? 'challenge_path' : 'verification_notice'; }
  else if (rateLimitedResponse || rateLimited || unclear) {
    state = 'rate_limited';
    reason = rateLimitedResponse ? 'rate_limit_response' : rateLimited ? 'rate_limit_notice' : 'rate_limit_unclear';
  }
  // The notices above and the button to the next slide are known by their English and Korean words.
  // In another language a carousel would look like one photo.
  else if (origin && inAnotherLanguage()) { state = 'language'; reason = 'page_language'; }
  return JSON.stringify({
    ready: document.readyState,
    origin,
    path,
    state,
    reason,
    hasMain,
    hasArticle,
    asksAlone,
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
