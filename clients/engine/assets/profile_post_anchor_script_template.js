(() => {
  const expectedProfile = __PROFILE__;
  const expectedShortcode = __SHORTCODE__;
  const shouldClick = __SHOULD_CLICK__;
  try {
__PROFILE_ROUTE_GUARD_HELPER__
__PROFILE_POST_MEMBERSHIP_HELPER__
    const guarded = exactProfileRoot(expectedProfile);
    if (guarded.kind !== 'profile') return guarded.kind;
    const root = guarded.root;
    const membership = profilePostMembership(root, expectedProfile);
    function exactShortcode(anchor) {
      try {
        const url = new URL(anchor.href, location.href);
        if (url.protocol !== 'https:' ||
            !['www.instagram.com', 'instagram.com'].includes(url.hostname) ||
            (url.port !== '' && url.port !== '443') ||
            url.username || url.password) return '';
        const canonical = url.pathname.match(
          /^\/(?:p|reel|tv)\/([A-Za-z0-9_-]+)\/?$/
        );
        const prefixed = url.pathname.match(
          /^\/([A-Za-z0-9._]{1,30})\/(?:p|reel|tv)\/([A-Za-z0-9_-]+)\/?$/
        );
        if (canonical) return canonical[1];
        if (prefixed?.[1]?.toLowerCase() === expectedProfile) return prefixed[2];
        const decision = membership.evaluate(anchor);
        return decision.state === 'verified' ? decision.shortcode : '';
      } catch (_) {
        return '';
      }
    }
    function hitTested(anchor) {
      if (!anchor.isConnected || hiddenInTree(anchor, root)) return false;
      const rect = anchor.getBoundingClientRect();
      if (!Number.isFinite(rect.left) || !Number.isFinite(rect.top) ||
          !Number.isFinite(rect.right) || !Number.isFinite(rect.bottom) ||
          rect.width <= 0 || rect.height <= 0) return false;
      const left = Math.max(0, rect.left), top = Math.max(0, rect.top);
      const right = Math.min(window.innerWidth, rect.right);
      const bottom = Math.min(window.innerHeight, rect.bottom);
      if (right <= left || bottom <= top) return false;
      const points = [
        [(left + right) / 2, (top + bottom) / 2],
        [left + (right - left) * 0.25, top + (bottom - top) * 0.25],
        [left + (right - left) * 0.75, top + (bottom - top) * 0.75]
      ];
      return points.some(([x, y]) => {
        const hit = document.elementFromPoint(x, y);
        return !!hit && (hit === anchor || anchor.contains(hit));
      });
    }
    const exact = Array.from(root.querySelectorAll('a[href]')).filter(anchor =>
      exactShortcode(anchor) === expectedShortcode
    );
    if (!exact.length) return 'not_found';
    const eligible = exact.filter(hitTested);
    if (!eligible.length) {
      // Scrolling is not a way to choose between duplicate target identities.
      if (exact.length !== 1) return 'ambiguous';
      const connectedRects = exact.filter(anchor =>
        anchor.isConnected && !hiddenInTree(anchor, root)
      ).map(anchor => anchor.getBoundingClientRect()).filter(rect =>
        [rect.top, rect.bottom, rect.left, rect.right, rect.width, rect.height]
          .every(Number.isFinite) && rect.width > 0 && rect.height > 0
      );
      if (connectedRects.length && connectedRects.every(rect => rect.bottom <= 0)) {
        return 'above';
      }
      if (connectedRects.length &&
          connectedRects.every(rect => rect.top >= window.innerHeight)) {
        return 'below';
      }
      if (connectedRects.length === 1) {
        const rect = connectedRects[0];
        const viewport = Number(window.innerHeight);
        const width = Number(window.innerWidth);
        const midpoint = rect.top + rect.height / 2;
        // A sticky cover can obscure the small remaining slice of a clipped
        // target. Reuse bounded owned search only while its midpoint is outside
        // the viewport. Once centered, a remaining cover is a real refusal;
        // alternating scroll directions must not chase it indefinitely.
        if (Number.isFinite(viewport) && viewport > 0 &&
            Number.isFinite(width) && width > 0 &&
            rect.left < width && rect.right > 0) {
          if (rect.top < 0 && rect.bottom > 0 && midpoint <= 0) return 'above';
          if (rect.top < viewport && rect.bottom > viewport && midpoint >= viewport) return 'below';
        }
      }
      return 'not_visible';
    }
    if (eligible.length !== 1) return 'ambiguous';
    if (!shouldClick) return 'found';
    eligible[0].click();
    return 'clicked';
  } catch (_) {
    return 'loading';
  }
})()
