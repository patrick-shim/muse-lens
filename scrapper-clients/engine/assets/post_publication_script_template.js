(() => {
  const expectedShortcode = __SHORTCODE__;
  const expectedOwner = __PROFILE__;
  const allowCoauthors = __ALLOW_COAUTHORS__;
  const association = __ASSOCIATION__;
  let parsedLocation;
  try {
    parsedLocation = new URL(location.href);
    const route = parsedLocation.pathname.match(/^\/(?:p|reel|tv)\/([A-Za-z0-9_-]+)\/?$/);
    if (parsedLocation.protocol !== 'https:' ||
        !['www.instagram.com', 'instagram.com'].includes(parsedLocation.hostname) ||
        (parsedLocation.port !== '' && parsedLocation.port !== '443') ||
        parsedLocation.username || parsedLocation.password ||
        !route || route[1] !== expectedShortcode) {
      return JSON.stringify({kind:'wrong_page'});
    }
  } catch (_) {
    return JSON.stringify({kind:'wrong_page'});
  }

  try {
    const root = document.querySelector('article') || document.querySelector('main');
    if (!root) {
      return JSON.stringify({kind:'loading', reason:'missing_post_root'});
    }
__POST_OWNER_HELPER__
    let owners = postOwners(root, expectedShortcode);
    if (allowCoauthors === true && !(owners.length === 1 && owners[0] === expectedOwner) &&
        window.InstagramProbe?.transportOwner(expectedShortcode, expectedOwner, true, root, association) === 'owned') {
      owners = [expectedOwner];
    }
    if (!owners.length) {
      return JSON.stringify({kind:'loading', reason:'missing_post_owner'});
    }
    function exactPostLink(anchor) {
      if (!anchor || typeof anchor.href !== 'string') return false;
      try {
        const parsed = new URL(anchor.href, location.href);
        const canonical = parsed.pathname.match(
          /^\/(?:p|reel|tv)\/([A-Za-z0-9_-]+)\/?$/
        );
        const profilePrefixed = parsed.pathname.match(
          /^\/[A-Za-z0-9._]{1,30}\/(?:p|reel|tv)\/([A-Za-z0-9_-]+)\/?$/
        );
        return parsed.protocol === 'https:' &&
          ['www.instagram.com', 'instagram.com'].includes(parsed.hostname) &&
          (parsed.port === '' || parsed.port === '443') &&
          !parsed.username && !parsed.password &&
          ((canonical && canonical[1] === expectedShortcode) ||
           (profilePrefixed && profilePrefixed[1] === expectedShortcode));
      } catch (_) {
        return false;
      }
    }
    const candidates = [];
    for (const element of Array.from(root.querySelectorAll('time[datetime]'))) {
      const anchor = element.closest?.('a[href]');
      if (!exactPostLink(anchor)) continue;
      const timestamp = element.getAttribute('datetime');
      if (typeof timestamp === 'string' && timestamp.trim()) {
        candidates.push({timestamp:timestamp.trim(), source:'permalink_time'});
      }
    }
    const structured = document.head ? Array.from(document.head.querySelectorAll(
      'meta[property="article:published_time"], ' +
      'meta[name="article:published_time"]'
    )) : [];
    for (const element of structured) {
      const timestamp = element.getAttribute('content');
      if (typeof timestamp === 'string' && timestamp.trim()) {
        candidates.push({timestamp:timestamp.trim(), source:'structured_meta'});
      }
    }
    if (!candidates.length) {
      return JSON.stringify({kind:'loading', reason:'missing_publication_timestamp'});
    }
    return JSON.stringify({kind:'publication', candidates, owners});
  } catch (_) {
    return JSON.stringify({kind:'loading', reason:'publication_dom_inspection_error'});
  }
})()
