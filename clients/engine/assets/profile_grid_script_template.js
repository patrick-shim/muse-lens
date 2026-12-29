(() => {
  const expectedProfile = __PROFILE__;
  const diagnosticMembership = false;
__PROFILE_POST_MEMBERSHIP_HELPER__
  let parsedLocation;
  try {
    parsedLocation = new URL(location.href);
    const route = parsedLocation.pathname.match(/^\/([A-Za-z0-9._]{1,30})\/?$/);
    if (parsedLocation.protocol !== 'https:' ||
        !__INSTAGRAM_HOSTS__.includes(parsedLocation.hostname) ||
        (parsedLocation.port !== '' && parsedLocation.port !== '443') ||
        parsedLocation.username || parsedLocation.password ||
        !route || route[1].toLowerCase() !== expectedProfile) {
      return JSON.stringify({kind:'wrong_page'});
    }
  } catch (_) {
    return JSON.stringify({kind:'wrong_page'});
  }
  try {
    const root = document.querySelector('main');
    if (!root) {
      return JSON.stringify({kind:'loading', reason:'missing_grid_root'});
    }
    function visible(element) {
      if (!element || !root.contains(element)) return false;
      const rect = element.getBoundingClientRect();
      if (rect.width <= 0 || rect.height <= 0) return false;
      // An anchor remains hidden when any wrapper between it and the visible
      // grid root is hidden. Checking only the anchor itself would admit
      // virtualized/stale grid items retained under an aria-hidden ancestor.
      for (let node = element; node; node = node.parentElement) {
        const style = getComputedStyle(node);
        if (node.hidden === true || node.inert === true ||
            node.hasAttribute?.('inert') ||
            node.getAttribute?.('aria-hidden') === 'true' ||
            style.display === 'none' || style.visibility === 'hidden' || style.visibility === 'collapse' ||
            style.contentVisibility === 'hidden' || Number(style.opacity) === 0) {
          return false;
        }
      }
      return true;
    }
    if (!visible(root)) {
      return JSON.stringify({kind:'loading', reason:'missing_visible_main'});
    }
    function exactProfileOwner(raw) {
      if (typeof raw !== 'string' || !raw) return '';
      try {
        const url = new URL(raw, location.href);
        const owner = url.pathname.match(/^\/([A-Za-z0-9._]{1,30})\/?$/)?.[1]
          ?.toLowerCase();
        return owner && url.protocol === 'https:' &&
          __INSTAGRAM_HOSTS__.includes(url.hostname) &&
          (url.port === '' || url.port === '443') &&
          !url.username && !url.password ? owner : '';
      } catch (_) {
        return '';
      }
    }
    // Canonical/OG profile metadata is the strongest ownership signal and is
    // independent of generated classes. A visible self-link in the profile's
    // own header is the fallback for layouts that defer metadata hydration.
    const authoritativeOwners = [];
    for (const raw of [
      document.querySelector('link[rel="canonical"][href]')?.href,
      document.querySelector('meta[property="og:url"][content]')?.content
    ]) {
      const owner = exactProfileOwner(raw);
      if (owner && !authoritativeOwners.includes(owner)) {
        authoritativeOwners.push(owner);
      }
    }
    if (authoritativeOwners.length &&
        (authoritativeOwners.length !== 1 || authoritativeOwners[0] !== expectedProfile)) {
      return JSON.stringify({kind:'wrong_page'});
    }
    const profileHeader = root.querySelector('header');
    const headerOwners = [];
    if (profileHeader) {
      for (const anchor of Array.from(profileHeader.querySelectorAll('a[href]'))) {
        if (!visible(anchor)) continue;
        const owner = exactProfileOwner(anchor.href);
        if (owner && !headerOwners.includes(owner)) headerOwners.push(owner);
      }
    }
    const observedOwner = authoritativeOwners[0] ||
      (headerOwners.includes(expectedProfile) ? expectedProfile : '');
    if (!observedOwner) {
      if (headerOwners.length) return JSON.stringify({kind:'wrong_page'});
      return JSON.stringify({kind:'loading', reason:'missing_profile_owner'});
    }
    function profilePostCount() {
      if (!profileHeader || !visible(profileHeader)) return null;
      // Canonical metadata can hydrate before a stale profile header. Do not
      // attach that header's statistics to the newer route's owner.
      if (headerOwners.length && !headerOwners.includes(expectedProfile)) return null;
      const records = profileHeader.querySelectorAll('li,span,div,a');
      if (records.length > 2048) return null;
      const values = new Set();
      let ambiguous = false;
      for (const record of records) {
        if (!visible(record)) continue;
        // A mixed/hidden subtree is not a single visible statistic. Its smaller
        // visible records are inspected independently, without reading hidden text.
        const children = record.querySelectorAll('*');
        if (children.length > 64 || Array.from(children).some(node => !visible(node))) continue;
        const semantic = record.tagName.toLowerCase() === 'li' || record.getAttribute('role') === 'listitem';
        let raw = record.innerText;
        if (typeof raw !== 'string' || raw.length > 128) continue;
        if (!semantic) {
          // A statistic may use paired label/value leaves or an exact direct
          // label with one independently nested numeric leaf. Require the whole
          // visible record to contain only that label and number.
          const leaves = Array.from(children).filter(node => node.childElementCount === 0);
          const parts = leaves.map(node => node.innerText?.trim()).filter(Boolean);
          const exactLabel = value => /^(?:posts?|게시물)$/i.test(value);
          const numericLeaf = value => /^[0-9][0-9,]*$/.test(value);
          const compact = value => value.replace(/\s/g, '');
          if (parts.length === 2 && parts.some(exactLabel) && parts.some(numericLeaf) &&
              compact(parts.join('')) === compact(raw)) {
            raw = parts.join(' ');
          } else {
            const directLabel = Array.from(record.childNodes).filter(node => node.nodeType === Node.TEXT_NODE)
              .map(node => node.textContent || '').join('').trim();
            if (parts.length !== 1 || !exactLabel(directLabel) || !numericLeaf(parts[0]) ||
                ![directLabel + parts[0], parts[0] + directLabel].some(value => compact(value) === compact(raw))) continue;
          }
        }
        const text = raw.replace(/[\t\n\r\f \u00a0\u202f]+/g, ' ').trim();
        // Require an explicit complete label, never the first statistic or a
        // follower count. English/Korean use comma thousands groups here.
        const match = text.match(/^([0-9][0-9,]*)\s*posts?$/i) ||
          text.match(/^posts?\s*([0-9][0-9,]*)$/i) ||
          text.match(/^게시물\s*([0-9][0-9,]*)(?:\s*개)?$/) ||
          text.match(/^([0-9][0-9,]*)\s*(?:개\s*)?게시물$/);
        if (!match) {
          if (semantic && /(?:\bposts?\b|게시물)/i.test(text)) ambiguous = true;
          continue;
        }
        const count = match[1];
        if (!/^(?:0|[1-9][0-9]*|[1-9][0-9]{0,2}(?:,[0-9]{3})+)$/.test(count)) { ambiguous = true; continue; }
        const value = Number(count.replace(/,/g, ''));
        if (!Number.isSafeInteger(value) || value < 0 || value > 1000000000) { ambiguous = true; continue; }
        values.add(value);
      }
      return !ambiguous && values.size === 1 ? values.values().next().value : null;
    }
    if (!document.scrollingElement) {
      return JSON.stringify({kind:'loading', reason:'missing_scrolling_element'});
    }
    const height = Number(document.scrollingElement.scrollHeight);
    const viewport = Number(window.innerHeight);
    const observedScrollY = Number(window.scrollY);
    if (!Number.isFinite(height) || height < 0 ||
        !Number.isFinite(viewport) || viewport < 0 ||
        !Number.isFinite(observedScrollY)) {
      return JSON.stringify({kind:'loading', reason:'invalid_scroll_geometry'});
    }
    const maxScroll = Math.max(0, height - viewport);
    const scrollY = Math.min(maxScroll, Math.max(0, observedScrollY));
    function pinState(anchor) {
      if (!visible(anchor)) return 'unknown';
      const anchorRect = anchor.getBoundingClientRect();
      function badgeLike(node) {
        const badge = node.closest?.('svg,[role="img"]') || node.parentElement || node;
        if (!visible(badge)) return false;
        const rect = badge.getBoundingClientRect();
        return rect.width > 0 && rect.height > 0 &&
          rect.width <= Math.max(64, anchorRect.width * 0.35) &&
          rect.height <= Math.max(64, anchorRect.height * 0.35) &&
          rect.top <= anchorRect.top + anchorRect.height * 0.45;
      }
      const pinLabel = /pinned(?: post)?|pin(?:ned)? to (?:your )?profile|고정된 게시물|고정 게시물|게시물 고정|고정됨/i;
      const ordinaryMediaLabel = /^(?:carousel|slideshow|multiple (?:photos|images)|reels?|clip|video|photo|캐러셀|여러 장|사진|이미지|릴스|동영상|클립|슬라이드)$/i;
      let ambiguous = false;
      for (const node of anchor.querySelectorAll('[aria-label], [title], svg title')) {
        if (!badgeLike(node)) continue;
        const signals = [
          node.getAttribute?.('aria-label'),
          node.getAttribute?.('title'),
          node.tagName?.toLowerCase() === 'title' ? node.textContent : null
        ].filter(value => typeof value === 'string' && value.trim().length > 0);
        for (const signal of signals) {
          if (pinLabel.test(signal)) return 'pinned';
          if (!ordinaryMediaLabel.test(signal)) ambiguous = true;
        }
      }
      // Only a visible, compact overlay can be pin evidence. Ordinary
      // carousel/reel labels do not poison the frontier, while an unfamiliar
      // localized badge remains ambiguous instead of being called unpinned.
      return ambiguous ? 'unknown' : 'unpinned';
    }
    const membershipDiagnostics = Object.create(null);
    const membershipCandidates = [], membershipKeys = new Set();
    const observeMembership = diagnosticMembership ? (reason, shortcode, facts) => {
      membershipDiagnostics[reason] = Math.min(10000, (membershipDiagnostics[reason] || 0) + 1);
      if (membershipCandidates.length >= 32 || !shortcode) return;
      const candidate = [shortcode, reason, facts?.depth ?? null, facts?.children ?? null,
        facts?.siblingKind ?? null, facts?.candidateSlot ?? null, facts?.failingSlot ?? null,
        facts?.images ?? null, facts?.renderedImages ?? null, facts?.detail ?? null];
      const key = JSON.stringify(candidate);
      if (!membershipKeys.has(key)) {
        membershipKeys.add(key);
        membershipCandidates.push(candidate);
      }
    } : undefined;
    const membership = profilePostMembership(root, expectedProfile, observeMembership);
    let foreignCandidates = 0;
    const postCount = profilePostCount();
    let coverageIncomplete = false;
    const members = new Map();
    const anchors = root.querySelectorAll('a[href]');
    if (anchors.length > 20000) coverageIncomplete = true;
    for (let index = 0; index < Math.min(20000, anchors.length); index++) {
      const anchor = anchors[index];
      try {
        const url = new URL(anchor.href, location.href);
        const canonical = url.pathname.match(
          /^\/(?:p|reel|tv)\/([A-Za-z0-9_-]{1,64})\/?$/
        );
        const profilePrefixed = url.pathname.match(
          /^\/([A-Za-z0-9._]{1,30})\/(?:p|reel|tv)\/([A-Za-z0-9_-]{1,64})\/?$/
        );
        if (diagnosticMembership && profilePrefixed && profilePrefixed[1].toLowerCase() !== expectedProfile &&
            url.protocol === 'https:' && __INSTAGRAM_HOSTS__.includes(url.hostname) &&
            !url.username && !url.password && (!url.port || url.port === '443')) foreignCandidates++;
        const ownCode = canonical?.[1] || (profilePrefixed?.[1]?.toLowerCase() === expectedProfile ? profilePrefixed[2] : null);
        const collectionDecision = membership.evaluate(anchor);
        if (collectionDecision.coverageIncomplete) coverageIncomplete = true;
        const decision = ownCode ? { state: 'verified', shortcode: ownCode } : collectionDecision;
        const shortcode = decision.shortcode;
        if (!visible(anchor) || !shortcode || url.protocol !== 'https:' ||
            !__INSTAGRAM_HOSTS__.includes(url.hostname) ||
            (url.port !== '' && url.port !== '443') ||
            url.username || url.password) continue;
        const observedPinState = pinState(anchor);
        if (!members.has(shortcode)) {
          if (members.size >= 10000) { coverageIncomplete = true; continue; }
          members.set(shortcode, { shortcode, position: members.size + 1, verified: false, pinState: observedPinState });
        }
        const member = members.get(shortcode);
        if (decision.state !== 'verified') {
          if (member.pinState !== observedPinState) member.pinState = 'unknown';
          continue;
        }
        if (member.verified) {
          if (member.observation.pin_state !== observedPinState) member.observation.pin_state = 'unknown';
          continue;
        }
        member.verified = true;
        member.observation = {
          url: `${__INSTAGRAM_ORIGIN__}/p/${shortcode}/`,
          position: member.position,
          pin_state: observedPinState,
          owner: observedOwner,
          ownership: 'exact_profile_grid'
        };
      } catch (_) { coverageIncomplete = true; }
    }
    const observations = Array.from(members.values()).filter(member => member.verified).map(member => member.observation);
    const unresolvedMembers = Array.from(members.values()).filter(member => !member.verified).map(member => ({
      shortcode: member.shortcode, position: member.position, pin_state: member.pinState, reason: 'grid_membership_unresolved'
    }));
    // Without posts there is no grid to recognize.
    if (!membership.collectionRecognized && (postCount !== 0 || members.size)) coverageIncomplete = true;
    try { if (foreignCandidates) {
      // Closed structural counts only; no text, routes, authors or media escape.
      const composite = profileHeader?.parentElement;
      const parts = composite ? Array.from(composite.children) : [];
      const tabs = parts[1] ? Array.from(parts[1].children) : [];
      membershipDiagnostics.header_parts = parts.length;
      membershipDiagnostics.first_is_header = Number(parts[0] === profileHeader);
      membershipDiagnostics.third_is_hr = Number(parts[2]?.tagName === 'HR');
      membershipDiagnostics.tab_children = tabs.length;
      membershipDiagnostics.first_is_tablist = Number(tabs[0]?.getAttribute('role') === 'tablist');
      membershipDiagnostics.second_is_tabpanel = Number(tabs[1]?.getAttribute('role') === 'tabpanel');
      membershipDiagnostics.panel_children = tabs[1]?.children.length || 0;
      membershipDiagnostics.panel_has_text = Number(!!tabs[1]?.textContent.trim());
      membershipDiagnostics.root_tablists = root.querySelectorAll('[role="tablist"]').length;
      membershipDiagnostics.selected_count = tabs[0]?.querySelectorAll('[aria-selected="true"]').length || 0;
      membershipDiagnostics.foreign_candidates = foreignCandidates;
    } } catch (_) { /* Optional diagnostic facts cannot change grid acceptance. */ }
    return JSON.stringify({
      kind: 'grid',
      links: observations.map(observation => observation.url),
      observations,
      postObservationCount: observations.length,
      profilePostCount: postCount,
      unresolvedMembers,
      coverageIncomplete,
      ...(diagnosticMembership ? { membershipDiagnostics: foreignCandidates ? membershipDiagnostics : {} } : {}),
      ...(membershipCandidates.length ? { membershipCandidates } : {}),
      height,
      scrollY,
      viewport,
      maxScroll,
      bottom: scrollY >= maxScroll - 10
    });
  } catch (_) {
    return JSON.stringify({kind:'loading', reason:'dom_inspection_error'});
  }
})()
