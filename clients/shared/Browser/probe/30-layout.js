    // Read-only topology facts. None of these candidates can establish post scope.
    function articlelessLayoutDiagnostics(main, anchors, mediaElements, seeds, owner, diagnostics) {
        if (!diagnostics) return;
        try {
            const keys = new Set();
            const put = (key, value) => {
                const name = "scopeLayout" + key;
                if (!keys.has(name) && keys.size >= 512) { diagnostics.scopeLayoutCapped = 1; return; }
                keys.add(name);
                diagnostics[name] = Number.isFinite(value) ? Math.round(Math.max(-1e9, Math.min(1e9, value))) : 0;
                diagnostics.scopeLayoutKeys = keys.size;
            };
            for (const key of ["Attempted", "Capped", "TextAnchors", "AvatarAnchors", "Owners", "Pairs", "Records", "Keys"]) put(key, 0);
            put("Attempted", 1);
            const links = Array.from(anchors, anchor => {
                const url = instagramURL(anchor.href);
                const match = url && /^\/([A-Za-z0-9._]{1,30})\/?$/.exec(url.pathname);
                return { anchor, owner: match ? match[1].toLowerCase() : null, post: postRoute(anchor.href) };
            });
            const media = Array.from(mediaElements, element => {
                const rect = element.getBoundingClientRect();
                return { element, image: element.tagName === "IMG", large: rendered(element) && rect.width >= 100 && rect.height >= 100 };
            });
            const own = links.filter(link => link.owner === owner && visible(link.anchor));
            const names = own.filter(link => {
                const value = link.anchor.innerText || "";
                return value.length <= 90 && value.trim().toLowerCase() === owner &&
                    !media.some(item => item.image && link.anchor.contains(item.element));
            });
            const avatars = own.filter(link => media.some(item => {
                if (!item.image || !link.anchor.contains(item.element) || !visible(item.element)) return false;
                const rect = item.element.getBoundingClientRect();
                return rect.width <= 128 && rect.height <= 128;
            }));
            put("TextAnchors", names.length); put("AvatarAnchors", avatars.length); put("Owners", own.length);
            if (names.length > 2 || avatars.length > 2 || own.length > 2) put("Capped", 1);
            const ancestry = element => {
                const result = [];
                for (let node = element?.parentElement; node && node !== main && result.length < 8; node = node.parentElement) {
                    if (!main.contains(node)) break;
                    result.push(node);
                }
                return result;
            };
            const pairs = [];
            for (const name of names.slice(0, 2)) {
                const ancestors = ancestry(name.anchor);
                let best = null;
                for (const avatar of avatars.slice(0, 2)) {
                    if (avatar.anchor === name.anchor) continue;
                    const row = ancestors.find(node => node.contains(avatar.anchor));
                    if (row && (!best || ancestors.indexOf(row) < ancestors.indexOf(best.row))) best = { name: name.anchor, avatar: avatar.anchor, row };
                }
                if (best) pairs.push(best);
            }
            put("Pairs", pairs.length);
            const seed = (seeds.find(item => item.timed) || seeds[0]).anchor;
            const tags = ["DIV", "MAIN", "HEADER", "SECTION", "ARTICLE", "UL", "LI", "A", "IMG", "VIDEO", "SPAN", "P", "TIME", "BUTTON", "NAV", "ASIDE"];
            const records = [];
            let recordCount = 0;
            const record = (prefix, node, row) => {
                if (keys.size + 6 > 512) { put("Capped", 1); return; }
                const rect = node.getBoundingClientRect();
                const counts = [
                    media.filter(item => item.image && node.contains(item.element)).length,
                    media.filter(item => !item.image && node.contains(item.element)).length,
                    media.filter(item => item.large && node.contains(item.element)).length,
                    links.filter(link => link.owner && node.contains(link.anchor)).length,
                    links.filter(link => link.post && node.contains(link.anchor)).length,
                    seeds.filter(item => item.timed && node.contains(item.anchor)).length
                ];
                // Six saturated four-bit counts; bit 24 records count saturation.
                const packed = counts.reduce((value, count, index) => value + Math.min(15, count) * 16 ** index, 0) +
                    (counts.some(count => count > 15) ? 2 ** 24 : 0);
                // Low five bits: tag enum (1..16 above, 0 other). Bits 5/6/7:
                // contains paired row / exact seed / rendered. Bits 8..15:
                // direct-child count; bit 16 means it exceeded 255.
                const flags = tags.indexOf(node.tagName) + 1 + (row && node.contains(row) ? 32 : 0) +
                    (node.contains(seed) ? 64 : 0) + (rendered(node) ? 128 : 0) +
                    Math.min(255, node.children.length) * 256 + (node.children.length > 255 ? 65536 : 0);
                for (const [key, value] of Object.entries({ Left: rect.left, Top: rect.top, Width: rect.width, Height: rect.height, Flags: flags, Counts: packed })) put(prefix + key, value);
                recordCount++;
            };
            record("Seed", seed, null);
            for (const [index, item] of own.slice(0, 2).entries()) record("Owner" + (index + 1), item.anchor, null);
            for (const [index, pair] of pairs.entries()) {
                for (const [kind, node] of [["Name", pair.name], ["Avatar", pair.avatar], ["Row", pair.row]]) record("Pair" + (index + 1) + kind, node, pair.row);
            }
            for (const [prefix, element, row] of [
                ["Seed", seed, null],
                ...own.slice(0, 2).map((item, index) => ["Owner" + (index + 1), item.anchor, null]),
                ...pairs.map((pair, index) => ["Pair" + (index + 1), pair.row, pair.row])
            ]) {
                for (const [index, node] of ancestry(element).entries()) {
                    const name = prefix + "Ancestor" + (index + 1);
                    record(name, node, row); records.push({ name, node, row });
                }
            }
            for (const { name, node, row } of records) {
                let children = 0;
                const limit = Math.min(64, node.children.length);
                let index = 0;
                for (; index < limit && children < 6; index++) {
                    const child = node.children[index];
                    if (rendered(child)) record(name + "Child" + (++children), child, row);
                }
                if (index < node.children.length) put("Capped", 1);
            }
            put("Records", recordCount);
        } catch (_) {
            // Diagnostics must not replace a refusal or expose private page data.
            diagnostics.diagnosticError = 1;
        }
    }

    function countRowTextBounds(anchor) {
        const walker = document.createTreeWalker(anchor, NodeFilter.SHOW_TEXT);
        const range = document.createRange(), fragments = [];
        let nodes = 0, rects = 0;
        for (let node = walker.nextNode(); node; node = walker.nextNode()) {
            if (++nodes > 64 || node.length > 512) return { count: 65, bounds: null };
            if (!node.data.trim() || !rendered(node.parentElement)) continue;
            range.selectNodeContents(node);
            const pieces = range.getClientRects();
            rects += pieces.length;
            if (rects > 64) return { count: 65, bounds: null };
            for (const bounds of pieces) {
                if (![bounds.left, bounds.top, bounds.right, bounds.bottom, bounds.width, bounds.height]
                    .every(value => Number.isFinite(value) && Math.abs(value) <= 1e9)) return { count: 0, bounds: null };
                if (bounds.width > 0 && bounds.height > 0) fragments.push(bounds);
            }
        }
        const count = fragments.length;
        if (!count || fragments.some(bounds => bounds.right <= 0 || bounds.bottom <= 0 ||
            bounds.left >= innerWidth || bounds.top >= innerHeight)) return { count, bounds: null };
        // A small glyph-box overlap can still occur on wrapped lines.
        // Require a shared vertical band and consistent fragment centers.
        const centers = fragments.map(bounds => (bounds.top + bounds.bottom) / 2);
        if (Math.max(...fragments.map(bounds => bounds.top)) >=
            Math.min(...fragments.map(bounds => bounds.bottom)) ||
            Math.max(...centers) - Math.min(...centers) > 4) return { count, bounds: null };
        const left = Math.min(...fragments.map(bounds => bounds.left));
        const top = Math.min(...fragments.map(bounds => bounds.top));
        const right = Math.max(...fragments.map(bounds => bounds.right));
        const bottom = Math.max(...fragments.map(bounds => bounds.bottom));
        return { count, bounds: { left, top, right, bottom, width: right - left, height: bottom - top } };
    }

    function widerCountGap(name, action, nameRect, actionRect, inside) {
        const fits = (first, second) => {
            const gap = second.left - first.right;
            const width = Math.min(innerWidth, second.right) - Math.max(0, second.left);
            return gap > 0 && gap <= Math.min(48, width) &&
                Math.abs((second.top + second.bottom - first.top - first.bottom) / 2) <= 4;
        };
        if (!fits(nameRect, actionRect)) return null;
        const contained = (anchor, box, text) => {
            if (!inside(text) || text.left < box.left || text.right > box.right ||
                text.top < box.top || text.bottom > box.bottom ||
                text.left < 0 || text.right > innerWidth || text.top < 0 || text.bottom > innerHeight) return false;
            const hit = document.elementFromPoint((text.left + text.right) / 2, (text.top + text.bottom) / 2);
            return hit === anchor || !!hit && anchor.contains(hit);
        };
        try {
            const first = countRowTextBounds(name).bounds, second = countRowTextBounds(action).bounds;
            if (contained(name, nameRect, first) && contained(action, actionRect, second) && fits(first, second)) {
                return [first, second];
            }
        } catch (_) {
            // Missing or invalid text geometry cannot admit the wider gap.
        }
        return null;
    }

    function countRowGeometryDiagnostics(name, action, nameRect, actionRect, inside, diagnostics) {
        const gap = (first, second) => second.left - first.right;
        const centerDelta = (first, second) => (second.top + second.bottom - first.top - first.bottom) / 2;
        // Use the same unrounded limits as the stage-3 guard. Missing text
        // unions have separate flags, so no geometry is imputed to them.
        const mask = (first, second) => (first && !inside(first) ? 1 : 0) |
            (second && !inside(second) ? 2 : 0) |
            (first && (first.width < 8 || first.height < 8 || first.height > 48) ? 4 : 0) |
            (second && (second.width < 8 || second.width > 128 || second.height < 8 || second.height > 48) ? 8 : 0) |
            (first && second && second.left < first.right - 2 ? 16 : 0) |
            (first && second && gap(first, second) > 32 ? 32 : 0) |
            (first && second && Math.abs(centerDelta(first, second)) > 16 ? 64 : 0);
        const rounded = (value, min = 0) =>
            Number.isFinite(value) ? Math.round(Math.max(min, Math.min(2048, value))) : 0;
        Object.assign(diagnostics, {
            scopeSplitCountGeometryMask: mask(nameRect, actionRect) | (nameRect ? 0 : 1) | (actionRect ? 0 : 2),
            scopeSplitCountNameWidth: rounded(nameRect?.width),
            scopeSplitCountNameHeight: rounded(nameRect?.height),
            scopeSplitCountActionWidth: rounded(actionRect?.width),
            scopeSplitCountActionHeight: rounded(actionRect?.height),
            scopeSplitCountGap: nameRect && actionRect ? rounded(gap(nameRect, actionRect), -2048) : 0,
            scopeSplitCountCenterDelta: nameRect && actionRect ? rounded(centerDelta(nameRect, actionRect), -2048) : 0
        });
        const first = countRowTextBounds(name), second = countRowTextBounds(action);
        Object.assign(diagnostics, {
            scopeSplitCountNameFragments: first.count,
            scopeSplitCountActionFragments: second.count,
            scopeSplitCountTextGeometryMask: mask(first.bounds, second.bounds) |
                (first.bounds ? 0 : 128) | (second.bounds ? 0 : 256)
        });
    }

