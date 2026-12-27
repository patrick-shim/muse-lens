
  function hiddenInTree(element, root) {
    if (!element || !root || !root.contains(element)) return true;
    for (let node = element; node; node = node.parentElement) {
      const style = getComputedStyle(node);
      if (node.hidden === true || node.inert === true ||
          node.hasAttribute?.('inert') ||
          node.getAttribute?.('aria-hidden') === 'true' ||
          style.display === 'none' || style.visibility === 'hidden' || style.visibility === 'collapse' ||
          style.contentVisibility === 'hidden' || Number(style.opacity) === 0) {
        return true;
      }
    }
    return false;
  }
  function exactProfileOwner(raw) {
    if (typeof raw !== 'string' || !raw) return '';
    try {
      const url = new URL(raw, location.href);
      const owner = url.pathname.match(/^\/([A-Za-z0-9._]{1,30})\/?$/)?.[1]
        ?.toLowerCase();
      return owner && url.protocol === 'https:' &&
        ['www.instagram.com', 'instagram.com'].includes(url.hostname) &&
        (url.port === '' || url.port === '443') &&
        !url.username && !url.password ? owner : '';
    } catch (_) {
      return '';
    }
  }
  function exactProfileRoot(expectedProfile) {
    let parsedLocation;
    try {
      parsedLocation = new URL(location.href);
    } catch (_) {
      return {kind:'wrong_page'};
    }
    const route = parsedLocation.pathname.match(/^\/([A-Za-z0-9._]{1,30})\/?$/);
    if (parsedLocation.protocol !== 'https:' ||
        !['www.instagram.com', 'instagram.com'].includes(parsedLocation.hostname) ||
        (parsedLocation.port !== '' && parsedLocation.port !== '443') ||
        parsedLocation.username || parsedLocation.password || !route ||
        route[1].toLowerCase() !== expectedProfile) {
      return {kind:'wrong_page'};
    }
    const root = document.querySelector('main');
    if (!root || !root.isConnected || hiddenInTree(root, root)) {
      return {kind:'loading'};
    }
    const rect = root.getBoundingClientRect();
    if (!Number.isFinite(rect.width) || !Number.isFinite(rect.height) ||
        rect.width <= 0 || rect.height <= 0) return {kind:'loading'};
    const authoritativeOwners = [];
    for (const raw of [
      document.querySelector('link[rel="canonical"][href]')?.href,
      document.querySelector('meta[property="og:url"][content]')?.content
    ]) {
      const owner = exactProfileOwner(raw);
      if (owner && !authoritativeOwners.includes(owner)) authoritativeOwners.push(owner);
    }
    if (authoritativeOwners.length &&
        (authoritativeOwners.length !== 1 || authoritativeOwners[0] !== expectedProfile)) {
      return {kind:'wrong_page'};
    }
    const headerOwners = [];
    const header = root.querySelector('header');
    if (header) {
      for (const anchor of Array.from(header.querySelectorAll('a[href]'))) {
        if (!anchor.isConnected || hiddenInTree(anchor, root)) continue;
        const owner = exactProfileOwner(anchor.href);
        if (owner && !headerOwners.includes(owner)) headerOwners.push(owner);
      }
    }
    const owner = authoritativeOwners[0] ||
      (headerOwners.includes(expectedProfile) ? expectedProfile : '');
    if (!owner) return {kind:'loading'};
    if (owner !== expectedProfile) return {kind:'wrong_page'};
    return {kind:'profile', root};
  }

