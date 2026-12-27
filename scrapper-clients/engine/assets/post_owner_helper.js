
  function postOwners(root, expectedShortcode) {
    const exactPermalinkOwners = [];
    for (const anchor of Array.from(root.querySelectorAll('a[href]'))) {
      if (!anchor || typeof anchor.href !== 'string') continue;
      try {
        const parsed = new URL(anchor.href, location.href);
        const route = parsed.pathname.match(
          /^\/([A-Za-z0-9._]{1,30})\/(?:p|reel|tv)\/([A-Za-z0-9_-]+)\/?$/
        );
        if (parsed.protocol !== 'https:' ||
            !['www.instagram.com', 'instagram.com'].includes(parsed.hostname) ||
            (parsed.port !== '' && parsed.port !== '443') ||
            parsed.username || parsed.password || !route ||
            route[2] !== expectedShortcode) continue;
        const owner = route[1].toLowerCase();
        if (!exactPermalinkOwners.includes(owner)) {
          exactPermalinkOwners.push(owner);
        }
      } catch (_) {}
    }
    if (exactPermalinkOwners.length) return exactPermalinkOwners.sort();
    const header = root.querySelector('header');
    if (!header) return [];
    const owners = [];
    for (const anchor of Array.from(header.querySelectorAll('a[href]'))) {
      try {
        const parsed = new URL(anchor.href, location.href);
        const route = parsed.pathname.match(/^\/([A-Za-z0-9._]{1,30})\/?$/);
        if (parsed.protocol !== 'https:' ||
            !['www.instagram.com', 'instagram.com'].includes(parsed.hostname) ||
            (parsed.port !== '' && parsed.port !== '443') ||
            parsed.username || parsed.password || !route) continue;
        const owner = route[1].toLowerCase();
        if (!owners.includes(owner)) owners.push(owner);
      } catch (_) {}
    }
    return owners.sort();
  }

