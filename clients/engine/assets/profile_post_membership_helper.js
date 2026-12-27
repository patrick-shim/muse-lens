  // Primary collection decisions are independent of optional diagnostic capture.
  // An unresolved identity grants no click, media or coauthor authority.
  function profilePostMembership(root, expectedProfile, observe = undefined) {
    const none = () => ({ state: 'none' });
    const report = (code, candidate = null, details = null) => {
      if (typeof observe !== 'function') return;
      let shortcode = null, facts = null;
      try {
        if (candidate && instagramURL(candidate.anchor.href)?.origin === location.origin && shown(candidate.anchor)) {
          facts = details?.() || null;
          shortcode = candidate.shortcode;
        }
      } catch (_) { /* A detail failure must not erase the aggregate reason. */ }
      try { observe(code, shortcode, facts); }
      catch (_) { /* Diagnostics cannot change membership. */ }
    };
    const factoryRefusal = code => {
      report(code);
      return { collectionRecognized: false, evaluate: none };
    };
    const excluded = 'header,nav,aside,footer,article,[role="navigation"],[role="dialog"]';
    const shown = element => {
      if (!element?.isConnected || !root.contains(element)) return false;
      const rectangle = element.getBoundingClientRect();
      if (![rectangle.left, rectangle.top, rectangle.right, rectangle.bottom, rectangle.width, rectangle.height]
        .every(value => Number.isFinite(value) && Math.abs(value) <= 1e12) || rectangle.width <= 0 || rectangle.height <= 0) return false;
      for (let node = element; node; node = node.parentElement) {
        const style = getComputedStyle(node);
        if (node.hidden || node.inert || node.hasAttribute('inert') || node.getAttribute('aria-hidden') === 'true' ||
          style.display === 'none' || style.visibility === 'hidden' || style.visibility === 'collapse' ||
          style.contentVisibility === 'hidden' || Number(style.opacity) === 0) return false;
      }
      return true;
    };
    const instagramURL = raw => {
      try {
        const url = new URL(raw, location.href);
        return url.protocol === 'https:' && ['instagram.com', 'www.instagram.com'].includes(url.hostname) &&
          (!url.port || url.port === '443') && !url.username && !url.password ? url : null;
      } catch (_) { return null; }
    };
    const postCode = anchor => {
      const url = instagramURL(anchor.href);
      return url?.pathname.match(/^\/(?:[A-Za-z0-9._]{1,30}\/)?(?:p|reel|tv)\/([A-Za-z0-9_-]{1,64})\/?$/)?.[1] || '';
    };
    const header = root.querySelector('header'), composite = header?.parentElement;
    if (!shown(root) || !header || !composite || !root.contains(composite) || composite.closest(excluded)) return factoryRefusal('factory_header');
    const parts = Array.from(composite.children);
    if ((parts.length !== 3 && parts.length !== 4) || parts[0] !== header ||
      (parts.length === 4 && parts[2].tagName !== 'HR') || !shown(header)) return factoryRefusal('factory_composite');
    const wrapper = parts[1], collection = parts[parts.length - 1], tabs = Array.from(wrapper.children);
    if (tabs.length !== 2 || tabs[0].getAttribute('role') !== 'tablist' ||
      tabs[1].getAttribute('role') !== 'tabpanel' || tabs[1].children.length || tabs[1].textContent.trim() ||
      root.querySelectorAll('[role="tablist"]').length !== 1 || !shown(wrapper) || !shown(tabs[0]) ||
      !shown(collection) || collection.closest(excluded) || collection.children.length > 4096) return factoryRefusal('factory_tabs_collection');
    const selected = tabs[0].querySelectorAll('[aria-selected="true"]');
    if (selected.length !== 1 || selected[0].tagName !== 'A' || selected[0].getAttribute('role') !== 'link' ||
      selected[0].getAttribute('aria-disabled') === 'true' || !shown(selected[0])) return factoryRefusal('factory_selected');
    const selectedURL = instagramURL(selected[0].href);
    if (!selectedURL || selectedURL.search || selectedURL.hash ||
      selectedURL.pathname.toLowerCase().replace(/\/$/, '') !== '/' + expectedProfile) return factoryRefusal('factory_selected_route');

    let wrapperRefusal = '', tileRefusal = '', wrapperDetails = null, tileDetails = null;
    const refuseGrid = (code, details = null) => {
      wrapperRefusal = code;
      wrapperDetails = details;
      return false;
    };
    const refuseTile = (code, details = null) => {
      if (!tileRefusal) {
        tileRefusal = code;
        tileDetails = details;
      }
      return null;
    };
    const structuralDiv = node => node?.tagName === 'DIV' && shown(node) && !node.closest(excluded) &&
      !node.matches('[role],[tabindex],[contenteditable],[onclick],[onmousedown],[onpointerdown]') &&
      !Array.from(node.childNodes).some(child => child.nodeType === Node.TEXT_NODE && child.textContent.trim());
    const detailNumbers = () => {
      let capped = false;
      return {
        pixel: value => {
          if (!Number.isFinite(value)) { capped = true; return 0; }
          const scaled = Math.round(value * 100);
          if (Math.abs(scaled) > 1e9) capped = true;
          return Math.max(-1e9, Math.min(1e9, scaled));
        },
        count: value => {
          if (value > 4096) capped = true;
          return Math.min(4097, value);
        },
        capped: () => Number(capped)
      };
    };
    const wrapperFacts = (parent, child, depth, structural) => {
      const children = Math.min(4097, parent?.childElementCount || 0);
      let siblingKind;
      if (!parent) siblingKind = 'missing_parent';
      else if (!structural) siblingKind = 'nonstructural_parent';
      else if (!collection.contains(parent)) siblingKind = 'outside_collection';
      else if (!children) siblingKind = 'none';
      else if (children === 1) siblingKind = 'wrong_first_child';
      else if (children > 9) siblingKind = 'capped';
      else {
        const kinds = new Set(Array.from(parent.children).filter(node => node !== child).map(node => {
          if (node.tagName === 'DIV' && !node.childElementCount && !node.textContent.trim() &&
              !node.matches('[role],[tabindex],[contenteditable],[onclick],[onmousedown],[onpointerdown]')) return 'empty_div';
          return structuralDiv(node) ? 'structural_div' : 'other';
        }));
        siblingKind = kinds.size === 1 ? kinds.values().next().value : 'mixed';
      }
      let detail = null;
      if (parent && children >= 2 && children <= 9) {
        const nodes = Array.from(parent.children), sibling = nodes.find(node => node !== child);
        if (sibling) {
          const numbers = detailNumbers(), parentRect = parent.getBoundingClientRect();
          const heldRect = child.getBoundingClientRect(), siblingRect = sibling.getBoundingClientRect();
          const links = sibling.querySelectorAll('a[href]');
          let postLinks = 0;
          for (let index = 0; index < Math.min(4096, links.length); index++) {
            if (postCode(links[index])) postLinks++;
          }
          detail = {
            held_index: nodes.indexOf(child), sibling_index: nodes.indexOf(sibling),
            sibling_children: numbers.count(sibling.childElementCount),
            sibling_links: numbers.count(links.length), sibling_post_links: numbers.count(postLinks),
            sibling_actions: numbers.count(sibling.querySelectorAll('button,[role="button"],input,select,textarea,[contenteditable],[onclick],[onmousedown],[onpointerdown]').length),
            sibling_semantics: numbers.count(sibling.querySelectorAll(excluded).length)
          };
          for (const edge of ['left', 'top', 'right', 'bottom']) {
            detail['held_' + edge + '_delta'] = numbers.pixel(heldRect[edge] - parentRect[edge]);
            detail['sibling_' + edge + '_delta'] = numbers.pixel(siblingRect[edge] - parentRect[edge]);
          }
          detail.detail_capped = numbers.capped();
        }
      }
      return { depth, children, siblingKind, detail };
    };
    const ownedRowGrid = grid => {
      if (!structuralDiv(grid) || !collection.contains(grid) || !grid.children.length || grid.children.length > 4096) return refuseGrid('wrapper_grid');
      if (grid === collection) return true;
      // The genuine collection may wrap its row grid. Every wrapper, including
      // the collection, must carry only the held child; never cross a branch or
      // a semantic/action surface to discover another plausible collection.
      let child = grid;
      for (let depth = 0; depth < 8; depth++) {
        const parent = child.parentElement;
        const structural = structuralDiv(parent);
        if (!structural || !collection.contains(parent) ||
          parent.children.length !== 1 || parent.firstElementChild !== child) {
          const heldChild = child;
          return refuseGrid('wrapper_path', () => wrapperFacts(parent, heldChild, depth + 1, structural));
        }
        if (parent === collection) return true;
        child = parent;
      }
      return refuseGrid('wrapper_depth');
    };
    const verticallyClippedTile = (image, anchor, cell, bounds, picture) => {
      if (Math.abs(picture.left - bounds.left) > 4 || Math.abs(picture.right - bounds.right) > 4 ||
        picture.top > bounds.top + 4 || picture.bottom < bounds.bottom - 4) return false;
      const effective = { left: picture.left, top: picture.top, right: picture.right, bottom: picture.bottom };
      const descendants = [];
      let verticalClip = false;
      // Only clipping inside this tile can establish its footprint. A viewport,
      // row or collection clip must never turn a spilling image into a tile.
      for (let node = image, depth = 0; node && depth < 16; node = node.parentElement, depth++) {
        const style = getComputedStyle(node);
        if (style.position === 'fixed' || style.perspective !== 'none' ||
          (style.rotate && style.rotate !== 'none' && style.rotate !== '0deg') ||
          style.clipPath !== 'none' || style.clip !== 'auto' ||
          (style.maskImage && style.maskImage !== 'none') ||
          (style.webkitMaskImage && style.webkitMaskImage !== 'none') ||
          /(?:^|\s)(?:paint|strict|content)(?:\s|$)/.test(style.contain)) return false;
        if (style.transform !== 'none') {
          try {
            const transform = new DOMMatrixReadOnly(style.transform);
            if (!transform.is2D || transform.b !== 0 || transform.c !== 0 || transform.a <= 0 || transform.d <= 0) return false;
          } catch (_) { return false; }
        }
        if (node !== image && style.display !== 'contents') {
          const clipsX = /^(?:hidden|clip|auto|scroll)$/.test(style.overflowX);
          const clipsY = /^(?:hidden|clip|auto|scroll)$/.test(style.overflowY);
          if (clipsX || clipsY) {
            if ((style.overflowX === 'clip' || style.overflowY === 'clip') &&
              style.overflowClipMargin && style.overflowClipMargin !== '0px') return false;
            if (['borderTopLeftRadius', 'borderTopRightRadius', 'borderBottomLeftRadius', 'borderBottomRightRadius']
              .some(key => style[key].split(/\s+/).some(value => Number.parseFloat(value) !== 0))) return false;
            // Overflow does not contain an absolute descendant whose containing
            // block is outside the clipping ancestor.
            if (descendants.some(child => getComputedStyle(child).position === 'absolute' &&
              (!child.offsetParent || !node.contains(child.offsetParent)))) return false;
            const frame = node.getBoundingClientRect();
            if (node.offsetWidth <= 0 || node.offsetHeight <= 0 ||
              Math.abs(frame.width - node.offsetWidth) > 1 || Math.abs(frame.height - node.offsetHeight) > 1) return false;
            const left = frame.left + node.clientLeft, top = frame.top + node.clientTop;
            if (clipsX) {
              effective.left = Math.max(effective.left, left);
              effective.right = Math.min(effective.right, left + node.clientWidth);
            }
            if (clipsY) {
              effective.top = Math.max(effective.top, top);
              effective.bottom = Math.min(effective.bottom, top + node.clientHeight);
              verticalClip ||= style.overflowY === 'hidden' || style.overflowY === 'clip';
            }
          }
        }
        descendants.push(node);
        if (node === cell) return verticalClip && descendants.includes(anchor) &&
          ['left', 'top', 'right', 'bottom'].every(edge => Math.abs(effective[edge] - bounds[edge]) <= 4);
      }
      return false;
    };
    const tile = (cell, slot, candidateSlot) => {
      if (cell.tagName !== 'DIV' || cell.children.length !== 1 || !shown(cell)) return refuseTile('tile_cell');
      const anchor = cell.firstElementChild;
      if (anchor.tagName !== 'A' || !anchor.hasAttribute('href') || !shown(anchor) || anchor.closest(excluded) ||
        (anchor.hasAttribute('role') && anchor.getAttribute('role') !== 'link') ||
        !postCode(anchor)) return refuseTile('tile_anchor');
      if (anchor.getAttribute('aria-disabled') === 'true' ||
        anchor.querySelectorAll('*').length > 64 ||
        anchor.querySelector('a,button,[role="button"],input,textarea,select')) return refuseTile('tile_action');
      const allImages = anchor.querySelectorAll('img');
      const images = Array.from(allImages).filter(shown);
      if (images.length !== 1) return refuseTile('tile_image_count', () => ({
        candidateSlot, failingSlot: slot, images: allImages.length, renderedImages: images.length
      }));
      const image = images[0], bounds = anchor.getBoundingClientRect(), picture = image.getBoundingClientRect();
      const cellBounds = cell.getBoundingClientRect();
      if (!image.complete || image.naturalWidth < 100 || image.naturalHeight < 100) return refuseTile('tile_image_ready');
      const edges = ['left', 'top', 'right', 'bottom'];
      const cellMatches = edges.every(key => Math.abs(bounds[key] - cellBounds[key]) <= 4);
      const imageMatches = edges.every(key => Math.abs(bounds[key] - picture[key]) <= 4);
      if (bounds.width < 100 || bounds.height < 100 || !cellMatches ||
        (!imageMatches && !verticallyClippedTile(image, anchor, cell, bounds, picture))) {
        return refuseTile('tile_geometry', () => {
          const numbers = detailNumbers();
          const detail = {
            geometry_mask: (bounds.width < 100 ? 1 : 0) | (bounds.height < 100 ? 2 : 0),
            anchor_width: numbers.pixel(bounds.width), anchor_height: numbers.pixel(bounds.height)
          };
          for (const [index, edge] of ['left', 'top', 'right', 'bottom'].entries()) {
            detail['image_' + edge + '_delta'] = numbers.pixel(picture[edge] - bounds[edge]);
            detail['cell_' + edge + '_delta'] = numbers.pixel(cellBounds[edge] - bounds[edge]);
            if (Math.abs(picture[edge] - bounds[edge]) > 4) detail.geometry_mask |= 4 << index;
            if (Math.abs(cellBounds[edge] - bounds[edge]) > 4) detail.geometry_mask |= 64 << index;
          }
          detail.detail_capped = numbers.capped();
          return { candidateSlot, failingSlot: slot, detail };
        });
      }
      return { anchor, bounds };
    };
    const foreignCandidate = anchor => {
      const url = instagramURL(anchor.href);
      const match = url?.pathname.match(/^\/([A-Za-z0-9._]{1,30})\/(p|reel|tv)\/([A-Za-z0-9_-]{1,64})\/?$/);
      if (!match || match[1].toLowerCase() === expectedProfile ||
        ['accounts', 'challenge', 'checkpoint', 'direct', 'explore', 'reels', 'p', 'reel', 'tv'].includes(match[1].toLowerCase())) return null;
      return match;
    };
    return { collectionRecognized: true, evaluate: anchor => {
      if (!anchor || !collection.contains(anchor)) {
        if (typeof observe === 'function' && anchor) {
          try { if (foreignCandidate(anchor)) report('candidate_collection'); }
          catch (_) { /* This extra diagnostic read grants no membership. */ }
        }
        return none();
      }
      if (!shown(anchor)) return none();
      const match = foreignCandidate(anchor);
      if (!match) {
        const url = instagramURL(anchor.href);
        const exact = url?.pathname.match(/^\/(?:([A-Za-z0-9._]{1,30})\/)?(?:p|reel|tv)\/[A-Za-z0-9_-]{1,64}\/?$/);
        return exact && (!exact[1] || exact[1].toLowerCase() === expectedProfile)
          ? none() : { state: 'none', coverageIncomplete: true };
      }
      const candidate = { anchor, shortcode: match[3] };
      const candidateRefusal = (code, details = null) => {
        report(code, candidate, details);
        return instagramURL(anchor.href)?.origin === location.origin
          ? { state: 'unresolved', shortcode: candidate.shortcode }
          : { state: 'none', coverageIncomplete: true };
      };
      const cell = anchor.parentElement, row = cell?.parentElement;
      if (!row || row.tagName !== 'DIV') return candidateRefusal('row_structure');
      wrapperRefusal = '';
      wrapperDetails = null;
      if (!ownedRowGrid(row.parentElement)) return candidateRefusal(wrapperRefusal, wrapperDetails);
      if (row.children.length !== 3 ||
        !shown(row) || Array.from(row.childNodes).some(node => node.nodeType === Node.TEXT_NODE && node.textContent.trim())) return candidateRefusal('row_structure');
      tileRefusal = '';
      tileDetails = null;
      const cells = Array.from(row.children), candidateSlot = cells.indexOf(cell);
      const tiles = cells.map((rowCell, slot) => tile(rowCell, slot, candidateSlot));
      if (tiles.some(value => !value)) return candidateRefusal(tileRefusal, tileDetails);
      if (!tiles.some(value => value.anchor === anchor) ||
        new Set(tiles.map(value => postCode(value.anchor))).size !== 3) return candidateRefusal('row_identity');
      const rowBounds = row.getBoundingClientRect(), first = tiles[0].bounds;
      for (let index = 0; index < tiles.length; index++) {
        const bounds = tiles[index].bounds;
        if (Math.abs(bounds.width - first.width) > 4 || Math.abs(bounds.height - first.height) > 4 ||
          Math.abs(bounds.top - first.top) > 4 || Math.abs(bounds.bottom - first.bottom) > 4 ||
          bounds.left < rowBounds.left - 4 || bounds.right > rowBounds.right + 4 ||
          bounds.top < rowBounds.top - 4 || bounds.bottom > rowBounds.bottom + 4) return candidateRefusal('row_geometry');
        if (index && (bounds.left < tiles[index - 1].bounds.right - 2 ||
          bounds.left - tiles[index - 1].bounds.right > 16)) return candidateRefusal('row_spacing');
      }
      report('admitted', candidate);
      return { state: 'verified', shortcode: candidate.shortcode };
    } };
  }
