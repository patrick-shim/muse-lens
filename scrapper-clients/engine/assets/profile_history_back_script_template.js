(() => {
  const expectedShortcode = __SHORTCODE__;
  try {
    const parsed = new URL(location.href);
    const route = parsed.pathname.match(/^\/(?:p|reel|tv)\/([A-Za-z0-9_-]+)\/?$/);
    if (parsed.protocol !== 'https:' ||
        !['www.instagram.com', 'instagram.com'].includes(parsed.hostname) ||
        (parsed.port !== '' && parsed.port !== '443') ||
        parsed.username || parsed.password || !route ||
        route[1] !== expectedShortcode) return 'wrong_page';
    if (!Number.isFinite(Number(history.length)) || Number(history.length) < 2) {
      return 'unavailable';
    }
    history.back();
    return 'back_started';
  } catch (_) {
    return 'unavailable';
  }
})()
