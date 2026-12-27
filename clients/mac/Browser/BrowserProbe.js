(() => {
    "use strict";

    const postPath = /^\/(?:(?<owner>[A-Za-z0-9._]+)\/)?(?<kind>p|reel|tv)\/(?<code>[A-Za-z0-9_-]+)\/?$/;
    const reservedProfiles = new Set(["accounts", "challenge", "checkpoint", "direct", "explore", "reels", "p", "reel", "tv"]);
    const excludedContainers = "header, footer, nav, aside, [role='navigation']";
    const videoPlayerSelector = "[role='group'][aria-label='Video player']";
    const mediaNotReadyReason = "No ready, unobscured post media is visible.";

    function instagramURL(value) {
        try {
            const url = new URL(value, location.href);
            const host = url.hostname.toLowerCase();
            if (url.protocol !== "https:" || (url.port && url.port !== "443") ||
                url.username || url.password ||
                !(host === "instagram.com" || host.endsWith(".instagram.com"))) return null;
            return url;
        } catch (_) {
            return null;
        }
    }

    function postRoute(value) {
        const url = instagramURL(value);
        const match = url && postPath.exec(url.pathname);
        if (!match) return null;
        return { url, shortcode: match.groups.code, owner: match.groups.owner || null };
    }

    function cleanURL(url) {
        const copy = new URL(url.href);
        copy.search = "";
        copy.hash = "";
        return copy.href;
    }

    function rendered(element) {
        if (!element || !element.isConnected) return false;
        for (let node = element; node instanceof Element; node = node.parentElement) {
            const style = getComputedStyle(node);
            if (node.hidden || node.inert === true || node.hasAttribute("inert") ||
                node.getAttribute("aria-hidden") === "true" ||
                style.display === "none" || style.visibility === "hidden" ||
                style.visibility === "collapse" || style.contentVisibility === "hidden" ||
                Number(style.opacity) === 0) return false;
        }
        const rect = element.getBoundingClientRect();
        return rect.width > 0 && rect.height > 0;
    }

    function visible(element) {
        if (!rendered(element)) return false;
        const rect = element.getBoundingClientRect();
        return rect.bottom > 0 && rect.right > 0 && rect.top < innerHeight && rect.left < innerWidth;
    }

    function visiblePoint(element, viewportWidth = innerWidth, viewportHeight = innerHeight) {
        if (!visible(element)) return null;
        const rect = element.getBoundingClientRect();
        const left = Math.max(0, rect.left), right = Math.min(viewportWidth, rect.right);
        const top = Math.max(0, rect.top), bottom = Math.min(viewportHeight, rect.bottom);
        if (!(right > left && bottom > top)) return null;
        const x = (left + right) / 2;
        const y = (top + bottom) / 2;
        const hit = document.elementFromPoint(x, y);
        return hit && (hit === element || element.contains(hit)) ? { x, y } : null;
    }

    function clippedMediaRect(element, clipViewportY = true) {
        const original = element.getBoundingClientRect();
        const clipped = {
            left: Math.max(0, original.left), top: clipViewportY ? Math.max(0, original.top) : original.top,
            right: Math.min(innerWidth, original.right), bottom: clipViewportY ? Math.min(innerHeight, original.bottom) : original.bottom
        };
        const root = document.documentElement, body = document.body;
        const rootStyle = root && getComputedStyle(root), bodyStyle = body && getComputedStyle(body);
        const noContainment = style => style && style.contain === "none" &&
            (!style.contentVisibility || style.contentVisibility === "visible") &&
            (!style.containerType || style.containerType === "normal");
        // CSS Overflow viewport propagation: the root's used overflow is visible;
        // BODY supplies viewport overflow only for this exact HTML special case.
        // Containment disables BODY propagation, so its real clip stays enforced.
        const bodyPropagates = root?.tagName === "HTML" && body?.tagName === "BODY" && body.parentElement === root &&
            rootStyle.display !== "none" && bodyStyle.display !== "none" &&
            rootStyle.overflowX === "visible" && rootStyle.overflowY === "visible" &&
            noContainment(rootStyle) && noContainment(bodyStyle);
        for (let node = element.parentElement; node; node = node.parentElement) {
            // The fixed viewport above is the actual clipping region for these
            // values, not the document boxes that move when the page scrolls.
            if (node === root || (node === body && bodyPropagates)) continue;
            const style = getComputedStyle(node);
            const rect = node.getBoundingClientRect();
            if (/^(?:hidden|clip|scroll|auto)$/.test(style.overflowX)) {
                clipped.left = Math.max(clipped.left, rect.left);
                clipped.right = Math.min(clipped.right, rect.right);
            }
            if (/^(?:hidden|clip|scroll|auto)$/.test(style.overflowY)) {
                clipped.top = Math.max(clipped.top, rect.top);
                clipped.bottom = Math.min(clipped.bottom, rect.bottom);
            }
        }
        clipped.width = Math.max(0, clipped.right - clipped.left);
        clipped.height = Math.max(0, clipped.bottom - clipped.top);
        return { original, clipped };
    }

    function transparentColor(value) {
        return value === "transparent" || /^rgba\([^)]*,\s*0(?:\.0+)?\s*\)$/.test(value) ||
            /\/\s*0(?:\.0+)?%?\s*\)$/.test(value);
    }

    function textCoversPoint(element, x, y) {
        const walker = document.createTreeWalker(element, NodeFilter.SHOW_TEXT);
        const range = document.createRange();
        let checked = 0;
        for (let node = walker.nextNode(); node; node = walker.nextNode()) {
            if (!node.textContent.trim()) continue;
            if (++checked > 64) return true;
            range.selectNodeContents(node);
            const rects = Array.from(range.getClientRects());
            if (rects.length > 64) return true;
            if (rects.some(rect => x >= rect.left && x <= rect.right && y >= rect.top && y <= rect.bottom)) return true;
        }
        return false;
    }

    function transparentInteraction(element, scope, x, y) {
        // A broad ancestor is never evidence that the media itself was hit.
        if (element === scope || !scope.contains(element)) return false;
        const article = element.closest("article");
        if (scope.tagName === "ARTICLE" ? article !== scope : article !== null) return false;
        if (/^(?:IMG|SVG|CANVAS|IFRAME|VIDEO|AUDIO|OBJECT|EMBED|INPUT|SELECT|TEXTAREA|METER|PROGRESS)$/.test(element.tagName.toUpperCase())) return false;
        const style = getComputedStyle(element);
        if (!transparentColor(style.backgroundColor) || style.backgroundImage !== "none" ||
            (style.filter && style.filter !== "none") ||
            (style.backdropFilter && style.backdropFilter !== "none")) return false;
        if (element.tagName === "BUTTON" && style.appearance !== "none") return false;
        for (const pseudo of ["::before", "::after"]) {
            const generated = getComputedStyle(element, pseudo);
            const content = generated.content;
            if (content && !["none", "normal", '""', "''"].includes(content)) return false;
            if (!transparentColor(generated.backgroundColor) || generated.backgroundImage !== "none") return false;
        }
        return !textCoversPoint(element, x, y);
    }

    function mediaVisibility(element, scope) {
        const rectangles = clippedMediaRect(element);
        const { original, clipped } = rectangles;
        const hasArea = rendered(element) && original.width >= 100 && original.height >= 100 &&
            clipped.width >= 100 && clipped.height >= 100;
        if (!hasArea) return { ...rectangles, hasArea: false, visible: false };
        const insetX = Math.min(24, clipped.width / 4);
        const insetY = Math.min(24, clipped.height / 4);
        const points = [
            [clipped.left + clipped.width / 2, clipped.top + clipped.height / 2],
            [clipped.left + insetX, clipped.top + insetY],
            [clipped.right - insetX, clipped.bottom - insetY]
        ];
        const exposed = points.some(([x, y]) => {
            const hits = typeof document.elementsFromPoint === "function"
                ? Array.from(document.elementsFromPoint(x, y)).slice(0, 24)
                : [document.elementFromPoint(x, y)].filter(Boolean);
            const mediaIndex = hits.findIndex(hit => hit === element || element.contains(hit));
            if (mediaIndex < 0) return false;
            return hits.slice(0, mediaIndex).every(hit => transparentInteraction(hit, scope, x, y));
        });
        return { ...rectangles, hasArea: true, visible: exposed };
    }

    function text(element) {
        return (element.innerText || element.textContent || "").trim().slice(0, 4000);
    }

    function blockingSurface(url) {
        const path = url.pathname.toLowerCase();
        if (/^\/(?:challenge|checkpoint)(?:\/|$)/.test(path) ||
            /^\/accounts\/(?:two_factor_authentication|confirm_email|verify)(?:\/|$)/.test(path)) {
            return { kind: "challenge", reason: "Instagram requires identity or challenge verification." };
        }
        if (/^\/accounts\/login(?:\/|$)/.test(path) ||
            Array.from(document.querySelectorAll("input[type='password']")).some(visible)) {
            return { kind: "login", reason: "Log in manually in the browser before continuing." };
        }

        const surfaces = Array.from(document.querySelectorAll("[role='dialog'], [role='alert'], h1, h2, [role='heading']"))
            .filter(visible).map(text);
        // Full-page errors often have no heading; do not search ordinary post captions.
        if (!document.querySelector("article") && document.body) surfaces.push(text(document.body));
        for (const value of surfaces) {
            if (/(?:confirm it[’']s you|verify your identity|help us confirm|suspicious login|security code|본인\s*확인|보안\s*코드|의심스러운\s*로그인)/i.test(value)) {
                return { kind: "challenge", reason: "Instagram requires identity or challenge verification." };
            }
            if (/(?:try again later|we restrict certain activity|temporarily blocked|잠시\s*후\s*다시\s*시도|활동이\s*제한|일시적으로\s*차단)/i.test(value)) {
                return { kind: "restricted", reason: "Instagram reports a restriction; stop and review the visible browser." };
            }
            if (/(?:log in to (?:instagram|continue)|login to continue|계속하려면\s*로그인|Instagram에\s*로그인)/i.test(value)) {
                return { kind: "login", reason: "Log in manually in the browser before continuing." };
            }
        }
        return null;
    }

    function profileOwner(article, renderedMetadata = false) {
        const owners = new Set();
        for (const anchor of article.querySelectorAll("header a[href]")) {
            if (!(renderedMetadata ? rendered(anchor) : visible(anchor))) continue;
            const url = instagramURL(anchor.href);
            const match = url && /^\/([A-Za-z0-9._]+)\/?$/.exec(url.pathname);
            if (match && !reservedProfiles.has(match[1].toLowerCase())) owners.add(match[1].toLowerCase());
        }
        return { owner: owners.size === 1 ? Array.from(owners)[0] : null, ambiguous: owners.size > 1 };
    }

    function semanticHeaderCounts(article, route) {
        const facts = {
            scopeSemanticAttempted: 1, scopeSemanticHeaderCount: 0,
            scopeSemanticRenderedLinks: 0, scopeSemanticProfileTargets: 0,
            scopeSemanticTextProfileLinks: 0, scopeSemanticAvatarLinks: 0,
            scopeSemanticImages: 0, scopeSemanticPrefixedOwners: 0, scopeSemanticCapped: 0
        };
        // Snapshot-only counts, never ownership or association evidence. Each
        // selector inspects at most 512 entries; capped/error facts are partial.
        try {
            const bounded = selector => {
                const nodes = article.querySelectorAll(selector), selected = [];
                if (nodes.length > 512) facts.scopeSemanticCapped = 1;
                for (let index = 0; index < Math.min(512, nodes.length); index++) selected.push(nodes[index]);
                return selected;
            };
            for (const header of bounded("header")) {
                if (header.closest("article") === article && rendered(header)) facts.scopeSemanticHeaderCount++;
            }
            const profiles = new Set();
            for (const anchor of bounded("header a[href]")) {
                if (anchor.closest("article") !== article || !rendered(anchor)) continue;
                facts.scopeSemanticRenderedLinks++;
                const url = instagramURL(anchor.href), match = url && /^\/([A-Za-z0-9._]+)\/?$/.exec(url.pathname);
                if (!match || reservedProfiles.has(match[1].toLowerCase())) continue;
                const profile = match[1].toLowerCase(), label = anchor.innerText || "";
                profiles.add(profile);
                if (label.length <= 30 && label.trim().toLowerCase() === profile && !anchor.querySelector("img,video,time")) {
                    facts.scopeSemanticTextProfileLinks++;
                }
                if (anchor.querySelector("img")) facts.scopeSemanticAvatarLinks++;
            }
            facts.scopeSemanticProfileTargets = profiles.size;
            for (const image of bounded("header img")) {
                if (image.closest("article") === article) facts.scopeSemanticImages++;
            }
            const owners = new Set();
            for (const anchor of bounded("a[href]")) {
                const target = postRoute(anchor.href);
                if (target && target.shortcode === route.shortcode && target.owner &&
                    /^[A-Za-z0-9._]{1,30}$/.test(target.owner)) owners.add(target.owner.toLowerCase());
            }
            facts.scopeSemanticPrefixedOwners = owners.size;
        } catch (_) {
            facts.scopeSemanticCapped = 1;
        }
        return facts;
    }

    function publicationInstant(value) {
        if (typeof value !== "string" || value.length > 64) return null;
        const parts = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2}):(\d{2})(?:\.(\d{1,3}))?(Z|[+-]\d{2}:\d{2})$/.exec(value);
        if (!parts) return null;
        const year = Number(parts[1]), month = Number(parts[2]), day = Number(parts[3]);
        const hour = Number(parts[4]), minute = Number(parts[5]), second = Number(parts[6]);
        if (year < 1000 || month < 1 || month > 12 || day < 1 ||
            day > new Date(Date.UTC(year, month, 0)).getUTCDate() || hour > 23 || minute > 59 || second > 59 ||
            (parts[8] !== "Z" && (Number(parts[8].slice(1, 3)) > 23 || Number(parts[8].slice(4, 6)) > 59))) return null;
        const instant = Date.parse(value);
        const normalized = Number.isFinite(instant) ? new Date(instant).toISOString() : null;
        return normalized?.length === 24 ? normalized : null;
    }

    // A same-code original-author permalink is independent of the header row.
    // Normalize supported instants without truncating sub-millisecond precision.
    function originalPublication(article, route, originalAuthor, expectedArticle = article, diagnostics = null) {
        const times = article.querySelectorAll("time[datetime]");
        // Snapshot-only mask: 1 capped, 2 invalid instant, 4 wrong owner,
        // 8 nonunique/missing prefixed permalink, 16 nonunique/missing instant,
        // 32 excluded, 64 nested article, 128 unrendered, 256 other post/no link.
        const record = (mask, permalinks = 0, instants = 0) => {
            if (!diagnostics) return;
            try {
                diagnostics.scopeSplitPublicationMask = mask;
                diagnostics.scopeSplitPublicationTimes = Math.min(17, times.length);
                diagnostics.scopeSplitPublicationPermalinks = Math.min(17, permalinks);
                diagnostics.scopeSplitPublicationInstants = Math.min(17, instants);
            } catch (_) { /* Snapshot details cannot change publication proof. */ }
        };
        // Comments may contain unrelated timestamps. Bound all raw inspection,
        // then separately bound only the exact-post evidence admitted below.
        if (times.length > 512) { record(1); return null; }
        const permalinks = new Set(), instants = new Set();
        let mask = 0, eligibleTimes = 0;
        for (const time of times) {
            const anchor = time.closest("a[href]"), target = anchor && postRoute(anchor.href);
            if (!rendered(time) || !anchor || !rendered(anchor) || anchor.closest("article") !== expectedArticle ||
                anchor.closest(excludedContainers) || !target || target.shortcode !== route.shortcode) {
                if (diagnostics) {
                    try {
                        if (!rendered(time) || (anchor && !rendered(anchor))) mask |= 128;
                        if (anchor && anchor.closest("article") !== expectedArticle) mask |= 64;
                        if (anchor && anchor.closest(excludedContainers)) mask |= 32;
                        if (!anchor || !target || target.shortcode !== route.shortcode) mask |= 256;
                    } catch (_) {
                        try { diagnostics.scopeSplitDiagnosticError = 1; } catch (_) { /* Optional sink. */ }
                    }
                }
                continue;
            }
            if (++eligibleTimes > 16) { record(mask | 1, permalinks.size, instants.size); return null; }
            const instant = publicationInstant(time.getAttribute("datetime"));
            if (!instant || (target.owner && target.owner.toLowerCase() !== originalAuthor)) {
                if (diagnostics) record(mask | (!instant ? 2 : 0) | (target.owner && target.owner.toLowerCase() !== originalAuthor ? 4 : 0), permalinks.size, instants.size);
                return null;
            }
            instants.add(instant);
            if (target.owner) permalinks.add(anchor);
        }
        record(mask | (permalinks.size !== 1 ? 8 : 0) | (instants.size !== 1 ? 16 : 0), permalinks.size, instants.size);
        return permalinks.size === 1 && instants.size === 1 ? instants.values().next().value : null;
    }

    function checkedAssociation(value, route, expectedOwner) {
        if (!value || typeof value !== "object" || Array.isArray(value) ||
            Object.keys(value).length !== 5 ||
            !["v", "profile", "shortcode", "original_author", "published_at_utc"].every(key => Object.hasOwn(value, key)) ||
            value.v !== 1 || value.profile !== expectedOwner || value.shortcode !== route.shortcode ||
            typeof value.profile !== "string" || !/^[a-z0-9._]{1,30}$/.test(value.profile) ||
            reservedProfiles.has(value.profile) || !/^[A-Za-z0-9_-]{1,64}$/.test(value.shortcode) ||
            typeof value.original_author !== "string" || !/^[a-z0-9._]{1,30}$/.test(value.original_author) ||
            reservedProfiles.has(value.original_author) || value.original_author === expectedOwner ||
            typeof value.published_at_utc !== "string" ||
            publicationInstant(value.published_at_utc) !== value.published_at_utc) return null;
        return value;
    }

    function corroboratedAssociation(article, route, expectedOwner, association, currentOwner) {
        if (route.owner || !association || currentOwner !== association.original_author) return false;
        const headers = Array.from(article.querySelectorAll("header")).filter(header =>
            header.closest("article") === article && rendered(header));
        if (headers.length !== 1 || headers[0].querySelectorAll("*").length > 128) return false;
        const textLinks = Array.from(headers[0].querySelectorAll("a[href]")).filter(anchor => {
            if (!rendered(anchor) || anchor.closest("article") !== article || anchor.querySelector("img,video,time") ||
                anchor.getAttribute("aria-disabled") === "true") return false;
            const url = instagramURL(anchor.href), match = url && /^\/([A-Za-z0-9._]{1,30})\/?$/.exec(url.pathname);
            const text = anchor.innerText || "";
            return match && match[1].toLowerCase() === association.original_author && text.length <= 30 &&
                text.trim().toLowerCase() === association.original_author;
        });
        return expectedOwner === association.profile && textLinks.length === 1 &&
            originalPublication(article, route, association.original_author) === association.published_at_utc;
    }

    // Managed grid membership may establish the requested profile's association
    // with this exact shared post. Two arbitrary header links never suffice.
    function semanticCoauthorAssociation(article, route, expectedOwner) {
        if (route.owner || !/^[A-Za-z0-9_-]{1,64}$/.test(route.shortcode) ||
            typeof expectedOwner !== "string" || !/^[a-z0-9._]{1,30}$/.test(expectedOwner) ||
            reservedProfiles.has(expectedOwner)) return false;
        const headers = Array.from(article.querySelectorAll("header")).filter(header =>
            header.closest("article") === article && rendered(header));
        if (headers.length !== 1) return false;
        const header = headers[0];
        if (header.querySelectorAll("*").length > 128) return false;
        const rect = element => {
            const value = element.getBoundingClientRect();
            return [value.left, value.top, value.right, value.bottom, value.width, value.height]
                .every(number => Number.isFinite(number) && Math.abs(number) <= 1e9) ? value : null;
        };
        const headerRect = rect(header);
        if (!headerRect || headerRect.width < 160 || headerRect.width > 640 || headerRect.height < 32 || headerRect.height > 96) return false;
        const inside = (bounds, parent) => bounds && bounds.left >= parent.left - 2 && bounds.right <= parent.right + 2 &&
            bounds.top >= parent.top - 2 && bounds.bottom <= parent.bottom + 2;
        const links = Array.from(header.querySelectorAll("a[href]")).filter(rendered);
        if (links.length !== 2) return false;
        const names = links.map(anchor => {
            const url = instagramURL(anchor.href), match = url && /^\/([A-Za-z0-9._]{1,30})\/?$/.exec(url.pathname);
            const name = match?.[1]?.toLowerCase(), text = anchor.innerText || "";
            return name && !reservedProfiles.has(name) && text.length <= 30 && text.trim().toLowerCase() === name &&
                anchor.closest("article") === article && !anchor.querySelector("img,video,time") &&
                anchor.getAttribute("aria-disabled") !== "true" ? name : null;
        });
        if (names.some(name => !name) || names[0] === names[1] || !names.includes(expectedOwner)) return false;
        const other = names.find(name => name !== expectedOwner);
        const rows = new Set();
        for (let row = links[0].parentElement, depth = 0; row && row !== header && depth < 8; row = row.parentElement, depth++) {
            const children = Array.from(row.children), bounds = rect(row);
            if (children.length !== 3 || children.some(child => child.tagName !== "DIV" || !rendered(child)) ||
                !children[0].contains(links[0]) || !children[2].contains(links[1]) ||
                children[1].querySelector("a,img,video,time,button,[role='button']") ||
                !/^(?:및|and)$/i.test((children[1].innerText || "").trim()) ||
                row.querySelectorAll("a[href]").length !== 2 || row.querySelector("img,video,time,article") ||
                !inside(bounds, headerRect) || bounds.width < 60 || bounds.width > 480 || bounds.height < 12 || bounds.height > 48) continue;
            const first = rect(links[0]), last = rect(links[1]), connector = rect(children[1]);
            if (!inside(first, bounds) || !inside(last, bounds) || !inside(connector, bounds) ||
                first.width < 8 || last.width < 8 || first.height < 8 || last.height < 8 ||
                Math.abs(first.left - bounds.left) > 4 || Math.abs(last.right - bounds.right) > 4 ||
                connector.left < first.right - 2 || connector.right > last.left + 2 || connector.width < 4 || connector.width > 40 ||
                Math.abs((first.top + first.bottom - last.top - last.bottom) / 2) > 8) continue;
            rows.add(row);
        }
        if (rows.size !== 1) return false;
        const row = rows.values().next().value, rowRect = rect(row);
        const images = Array.from(header.querySelectorAll("img"));
        if (images.length !== 2) return false;
        const avatars = images.map(image => {
            const wrapper = image.closest("span[role='link']"), bounds = rect(image);
            return wrapper && header.contains(wrapper) && rendered(wrapper) && rendered(image) && !row.contains(image) &&
                inside(bounds, headerRect) && bounds.width >= 16 && bounds.width <= 64 && bounds.height >= 16 && bounds.height <= 64 &&
                Math.abs(bounds.width - bounds.height) <= 4 && bounds.right <= rowRect.left + 4 ? bounds : null;
        });
        if (avatars.some(bounds => !bounds)) return false;
        const left = Math.min(...avatars.map(bounds => bounds.left)), right = Math.max(...avatars.map(bounds => bounds.right));
        const top = Math.min(...avatars.map(bounds => bounds.top)), bottom = Math.max(...avatars.map(bounds => bounds.bottom));
        if (right - left > 96 || bottom - top > 64 || rowRect.left - right > 32 ||
            Math.abs((rowRect.top + rowRect.bottom - top - bottom) / 2) > 24) return false;
        const publishedAt = originalPublication(article, route, other);
        return publishedAt ? { v: 1, profile: expectedOwner, shortcode: route.shortcode,
            original_author: other, published_at_utc: publishedAt } : false;
    }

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

    function splitPostScope(route, main, anchors, mediaElements, timed, owner, diagnostics, expectedCoauthor = null, association = null, expectedPrimaryOwner = null) {
        const count = (name, value) => { if (diagnostics) diagnostics[name] = value; };
        const refused = (stage, reason) => { count("scopeSplitRefusal", stage); return { reason }; };
        count("scopeSplitAttempted", 1);
        if (!timed.length) return refused(1, "The intended split post lacks an exact timed owner permalink.");
        if (timed.length > 8) return refused(2, "The intended split post exceeds bounded permalink inspection.");
        const children = node => node.children.length <= 12 ? Array.from(node.children).filter(rendered) : null;
        const rect = node => {
            const value = node.getBoundingClientRect();
            return [value.left, value.top, value.right, value.bottom, value.width, value.height]
                .every(number => Number.isFinite(number) && Math.abs(number) <= 1e9) ? value : null;
        };
        const sameBounds = (first, second) => first && second &&
            ["left", "top", "right", "bottom"].every(key => Math.abs(first[key] - second[key]) <= 4);
        const profileLink = anchor => {
            const url = instagramURL(anchor.href);
            const match = url && /^\/([A-Za-z0-9._]{1,30})\/?$/.exec(url.pathname);
            return match ? match[1].toLowerCase() : null;
        };
        const authorRefused = (field, stage, value) => {
            if (diagnostics) {
                try { diagnostics[field] = stage; } catch (_) { /* Snapshot-only sink. */ }
            }
            return value;
        };
        const sharedAuthorRow = (row, rowRect, rowLinks, images, name, hasAttribution, diagnoseGeometry = false) => {
            // A collaborator count is independent evidence only inside this
            // already fixed author row, beside an exact owner-name link. It
            // never grants access to another profile, post or media pane.
            // Count refusal: 1 cardinality/cap, 2 action identity/exposure,
            // 3 name/action bounds, 4 avatar bounds, 5 avatar cluster.
            if (rowLinks.length !== 2 || images.length !== 2 || row.querySelectorAll("*").length > 128) return authorRefused("scopeSplitCountRefusal", 1, false);
            const action = rowLinks.find(anchor => anchor !== name);
            const target = action && postRoute(action.href);
            const label = action?.innerText || "";
            const role = action?.getAttribute("role");
            if (!action || !target || target.shortcode !== route.shortcode ||
                (target.owner && target.owner.toLowerCase() !== owner) ||
                (role !== null && role !== "link") || action.getAttribute("aria-disabled") === "true" ||
                name.getAttribute("aria-disabled") === "true" || !visiblePoint(name) || !visiblePoint(action) ||
                label.length > 40 || !/^(?:외\s+[1-9][0-9]?\s*명|and\s+[1-9][0-9]?\s+others?)$/i.test(label.trim())) return authorRefused("scopeSplitCountRefusal", 2, false);
            const nameRect = rect(name), actionRect = rect(action);
            const inside = bounds => bounds && bounds.left >= rowRect.left - 2 && bounds.top >= rowRect.top - 2 &&
                bounds.right <= rowRect.right + 2 && bounds.bottom <= rowRect.bottom + 2;
            const badBoxes = !inside(nameRect) || !inside(actionRect) || nameRect.width < 8 || nameRect.height < 8 || nameRect.height > 48 ||
                actionRect.width < 8 || actionRect.width > 128 || actionRect.height < 8 || actionRect.height > 48 ||
                actionRect.left < nameRect.right - 2 ||
                Math.abs((actionRect.top + actionRect.bottom - nameRect.top - nameRect.bottom) / 2) > 16;
            const wideGap = !badBoxes && actionRect.left - nameRect.right > 32;
            const textBounds = wideGap && hasAttribution ? widerCountGap(name, action, nameRect, actionRect, inside) : null;
            if (badBoxes || (wideGap && !textBounds)) {
                if (diagnoseGeometry && diagnostics) {
                    try { countRowGeometryDiagnostics(name, action, nameRect, actionRect, inside, diagnostics); }
                    catch (_) { diagnostics.scopeSplitDiagnosticError = 1; }
                }
                return authorRefused("scopeSplitCountRefusal", 3, false);
            }
            const avatars = images.map(image => image.tagName === "IMG" && visible(image) ? rect(image) : null);
            if (avatars.some(bounds => !inside(bounds) || bounds.width < 16 || bounds.width > 64 ||
                bounds.height < 16 || bounds.height > 64 || Math.abs(bounds.width - bounds.height) > 4 ||
                bounds.right > nameRect.left + 4)) return authorRefused("scopeSplitCountRefusal", 4, false);
            const clusterLeft = Math.min(...avatars.map(bounds => bounds.left));
            const clusterRight = Math.max(...avatars.map(bounds => bounds.right));
            const clusterTop = Math.min(...avatars.map(bounds => bounds.top));
            const clusterBottom = Math.max(...avatars.map(bounds => bounds.bottom));
            const accepted = clusterRight - clusterLeft <= 96 && clusterBottom - clusterTop <= 64 &&
                nameRect.left - clusterRight <= 32;
            return accepted ? { textBounds } : authorRefused("scopeSplitCountRefusal", 5, false);
        };
        const attributionKind = link => {
            const href = link.href, url = href.length <= 2048 && instagramURL(href);
            const kind = url && url.origin === location.origin &&
                /^\/reels\/audio\/[0-9]{1,24}\/?$/.test(url.pathname) ? 1 :
                url && url.origin === location.origin &&
                /^\/explore\/locations\/[0-9]{1,24}(?:\/[^/]{1,160})?\/?$/.test(url.pathname) ? 2 : 3;
            return kind;
        };
        const authorLinkHazards = link => {
            const role = link.getAttribute("role");
            return ((role !== null && role !== "link") ||
                link.closest("[aria-disabled='true'],[disabled],button,[role='button'],[contenteditable]") ? 16 : 0) |
                (link.querySelector("img,video,audio,time,article,a[href],button,input,select,textarea,[role='button'],[role='link'],[tabindex],[contenteditable]") ? 32 : 0);
        };
        const authorRowLinks = (rawLinks, rowLinks, profiles) => {
            // HiddenMask: 1 original-profile copy, 2 second-author copy,
            // 4 recognized neutral metadata, 8 post, 16 other profile,
            // 32 unknown/external attribution, 64 unsafe role,
            // disabled state or embedded media/action/time. Only classified
            // non-rendered profile copies and neutral metadata may leave the
            // raw cardinality calculation.
            const renderedLinks = new Set(rowLinks), ignored = new Set();
            const originalPresent = profiles.some(link => profileLink(link) === owner);
            const other = profiles.length === 2 && originalPresent && profiles.map(profileLink).find(profile => profile !== owner);
            let hiddenCount = 0, hiddenMask = 0;
            for (const link of rawLinks) {
                if (renderedLinks.has(link)) continue;
                hiddenCount++;
                const href = link.href, url = href.length <= 2048 && instagramURL(href);
                const profile = url && url.origin === location.origin ? profileLink(link) : null;
                const target = postRoute(href), neutral = attributionKind(link), label = link.textContent || "";
                let kind = target ? 8 : !url || url.origin !== location.origin ? 32 : profile ?
                    profile === owner && originalPresent ? 1 : profile === other ? 2 : 16 :
                    neutral === 1 || neutral === 2 ? 4 : 32;
                if ((kind === 1 || kind === 2) && (label.length > 30 || (label.trim() && label.trim().toLowerCase() !== profile))) kind = 32;
                if (authorLinkHazards(link) || label.length > 160) kind |= 64;
                hiddenMask |= kind;
                if (kind === 1 || kind === 2 || kind === 4) ignored.add(link);
            }
            return { raw: rawLinks, ignored, count: rawLinks.length - ignored.size, hiddenCount, hiddenMask };
        };
        const authorAttribution = (rowRect, rowLinks, profiles, images, linkProof, summaryAction) => {
            if (rowLinks.length <= 2) return { link: null, kind: 0, refusal: 0 };
            // Neutral metadata is never clicked or used as author identity.
            // Kind: 0 none, 1 audio, 2 location, 3 unrecognized extra link.
            // Refusal bits: 1 row/link shape, 2 ambiguous candidates, 4 URL/
            // pathname, 8 visibility/bounds/read cap, 16 role/disabled,
            // 32 embedded media/actions/time. Snapshot adds 64 if the complete
            // otherwise unchanged author proof fails.
            const extra = rowLinks.filter(anchor => anchor !== summaryAction && profileLink(anchor) === null);
            let refusal = !rowRect || rowLinks.length !== 3 || profiles.length !== (summaryAction ? 1 : 2) || images.length !== 2 ||
                linkProof.count !== 3 ? 1 : 0;
            if (extra.length !== 1) return { link: null, kind: 3, refusal: refusal | 2 };
            const link = extra[0], kind = attributionKind(link);
            if (kind === 3) refusal |= 4;
            const bounds = rect(link), label = link.innerText || "";
            if (!rowRect || !bounds || !visiblePoint(link) || bounds.left < rowRect.left - 2 ||
                bounds.top < rowRect.top - 2 || bounds.right > rowRect.right + 2 || bounds.bottom > rowRect.bottom + 2 ||
                bounds.width < 8 || bounds.height < 8 || bounds.height > 48 || label.length > 160) refusal |= 8;
            refusal |= authorLinkHazards(link);
            return { link: refusal ? null : link, kind, refusal };
        };
        const explicitAuthorRow = (row, rowRect, rowLinks, images, attribution, linkProof) => {
            // Pair refusal: 1 cardinality/cap, 2 identities, 3 name bounds/
            // exposure, 4 name order/alignment, 5 connector row, 6 avatar bounds,
            // 7 avatar overlap/cluster alignment.
            if (rowLinks.length !== 2 || images.length !== 2 || linkProof.count !== (attribution ? 3 : 2) ||
                row.querySelectorAll("img,video").length !== 2 || row.querySelectorAll("*").length > 128) return authorRefused("scopeSplitPairRefusal", 1, null);
            const first = rowLinks.find(anchor => profileLink(anchor) === owner);
            const last = rowLinks.find(anchor => anchor !== first);
            const other = last && profileLink(last);
            if (!first || !other || other === owner || reservedProfiles.has(other) ||
                (association && other !== expectedCoauthor)) return authorRefused("scopeSplitPairRefusal", 2, null);
            const inside = bounds => bounds && bounds.left >= rowRect.left - 2 && bounds.top >= rowRect.top - 2 &&
                bounds.right <= rowRect.right + 2 && bounds.bottom <= rowRect.bottom + 2;
            for (const [anchor, name] of [[first, owner], [last, other]]) {
                const label = anchor.innerText || "", role = anchor.getAttribute("role");
                const bounds = rect(anchor);
                if (label.length > 30 || label.trim().toLowerCase() !== name ||
                    (role !== null && role !== "link") || anchor.getAttribute("aria-disabled") === "true" ||
                    !visiblePoint(anchor) || !inside(bounds) || bounds.width < 8 ||
                    bounds.height < 8 || bounds.height > 48) return authorRefused("scopeSplitPairRefusal", 3, null);
            }
            const firstRect = rect(first), lastRect = rect(last);
            if (lastRect.left < firstRect.right + 2 || lastRect.left - firstRect.right > 48 ||
                Math.abs((firstRect.top + firstRect.bottom - lastRect.top - lastRect.bottom) / 2) > 8) return authorRefused("scopeSplitPairRefusal", 4, null);
            let nameRow = null;
            for (let node = first.parentElement, depth = 0; node && row.contains(node) && depth < 8;
                node = node.parentElement, depth++) {
                if (!node.contains(last) || node.querySelector("time,article,video,button,[role='button']") ||
                    linkProof.raw.filter(anchor => node.contains(anchor) && !linkProof.ignored.has(anchor)).length !== 2) continue;
                const label = node.innerText || "", compact = label.replace(/\s+/g, "").toLowerCase();
                if (label.length > 90 || (compact !== owner + "및" + other &&
                    compact !== owner + "and" + other)) continue;
                const bounds = rect(node);
                if (!inside(bounds) || bounds.width < 60 || bounds.width > 640 || bounds.height < 12 || bounds.height > 96) continue;
                nameRow = node;
                break;
            }
            if (!nameRow) return authorRefused("scopeSplitPairRefusal", 5, null);
            const avatars = images.map(image => image.tagName === "IMG" && visible(image) ? rect(image) : null);
            if (avatars.some(bounds => !inside(bounds) || bounds.width < 16 || bounds.width > 64 ||
                bounds.height < 16 || bounds.height > 64 || Math.abs(bounds.width - bounds.height) > 4 ||
                bounds.right > firstRect.left + 4)) return authorRefused("scopeSplitPairRefusal", 6, null);
            const left = Math.min(...avatars.map(bounds => bounds.left)), right = Math.max(...avatars.map(bounds => bounds.right));
            const top = Math.min(...avatars.map(bounds => bounds.top)), bottom = Math.max(...avatars.map(bounds => bounds.bottom));
            if (right - left > 96 || bottom - top > 64 || firstRect.left - right > 32 ||
                Math.min(avatars[0].right, avatars[1].right) <= Math.max(avatars[0].left, avatars[1].left) ||
                Math.min(avatars[0].bottom, avatars[1].bottom) <= Math.max(avatars[0].top, avatars[1].top) ||
                Math.abs((firstRect.top + firstRect.bottom - top - bottom) / 2) > 24) return authorRefused("scopeSplitPairRefusal", 7, null);
            return { first, last, nameRow, other, attribution };
        };
        const sponsoredAuthorRow = (row, rowRect, rowLinks, avatar, avatarRect) => {
            // Sponsor refusal: 1 avatar/cap/row height, 2 owner cardinality,
            // 3 name/avatar geometry, 4 disclosure cardinality, 5 extra link.
            if (!avatar || !visible(avatar) || !avatarRect || rowRect.height > 144 ||
                row.querySelectorAll("*").length > 128) return authorRefused("scopeSplitSponsorRefusal", 1, null);
            const names = rowLinks.filter(anchor => profileLink(anchor) === owner &&
                (anchor.innerText || "").trim().toLowerCase() === owner && !anchor.querySelector("img,video,time"));
            if (names.length !== 1) return authorRefused("scopeSplitSponsorRefusal", 2, null);
            const name = names[0], nameRect = rect(name);
            const inside = bounds => bounds && bounds.left >= rowRect.left - 2 && bounds.top >= rowRect.top - 2 &&
                bounds.right <= rowRect.right + 2 && bounds.bottom <= rowRect.bottom + 2;
            if (!visiblePoint(name) || name.getAttribute("aria-disabled") === "true" || !inside(nameRect) ||
                nameRect.width < 8 || nameRect.height < 8 || nameRect.height > 48 || !inside(avatarRect) ||
                avatarRect.width < 16 || avatarRect.width > 64 || avatarRect.height < 16 || avatarRect.height > 64 ||
                Math.abs(avatarRect.width - avatarRect.height) > 4 || avatarRect.right > nameRect.left + 4 ||
                nameRect.left - avatarRect.right > 32) return authorRefused("scopeSplitSponsorRefusal", 3, null);
            const disclosures = Array.from(row.querySelectorAll("span,div,a")).flatMap(element => {
                if (!rendered(element) || element.contains(name) || element.querySelector("img,video,time,article")) return [];
                const label = (element.innerText || "").replace(/\s+/g, " ").trim();
                const match = label.length <= 90 &&
                    /^([A-Za-z0-9._]{1,30})\s*과\(와\) 함께하는 협찬 광고입니다\.?$/.exec(label);
                const sponsor = match && match[1].toLowerCase(), bounds = sponsor && rect(element);
                return sponsor && sponsor !== owner && !reservedProfiles.has(sponsor) && inside(bounds) &&
                    bounds.top >= nameRect.bottom - 2 && Math.abs(bounds.left - nameRect.left) <= 4 && visible(element)
                    ? [{ element, sponsor, bounds }] : [];
            });
            // Nested wrappers can expose the same disclosure text.
            const distinct = disclosures.filter(item => !disclosures.some(other =>
                other !== item && other.element.contains(item.element)));
            if (distinct.length !== 1) return authorRefused("scopeSplitSponsorRefusal", 4, null);
            const { element: disclosure, sponsor, bounds } = distinct[0];
            let sponsorLink = null, location = null, avatarLink = null;
            for (const anchor of rowLinks) {
                if (anchor === name) continue;
                if (!avatarLink && anchor.contains(avatar) && profileLink(anchor) === owner) {
                    avatarLink = anchor;
                    continue;
                }
                if (!sponsorLink && disclosure.contains(anchor) && profileLink(anchor) === sponsor &&
                    (anchor.innerText || "").trim().toLowerCase() === sponsor) {
                    sponsorLink = anchor;
                    continue;
                }
                const url = instagramURL(anchor.href), box = rect(anchor);
                if (!location && url && /^\/explore\/locations\/[0-9]{1,24}(?:\/[^/]{1,160})?\/?$/.test(url.pathname) &&
                    !anchor.querySelector("img,video,time") && visible(anchor) && inside(box) &&
                    box.top >= bounds.bottom - 2 && Math.abs(box.left - nameRect.left) <= 4) {
                    location = anchor;
                    continue;
                }
                return authorRefused("scopeSplitSponsorRefusal", 5, null);
            }
            return { name, disclosure, sponsor, sponsorLink, location, avatarLink };
        };
        const candidates = new Map();
        for (const seed of timed) {
            let found = false;
            let depth = 0;
            for (let card = seed.anchor.parentElement; card && card !== main && depth < 12;
                card = card.parentElement, depth++) {
                count("scopeSplitDepth", Math.max(diagnostics?.scopeSplitDepth || 0, depth + 1));
                if (!main.contains(card)) break;
                const columns = children(card);
                if (!columns) return refused(2, "The intended split post exceeds bounded child inspection.");
                if (columns.length !== 2) continue;
                columns.sort((first, second) => first.getBoundingClientRect().left - second.getBoundingClientRect().left);
                const [left, right] = columns;
                const leftRect = rect(left), rightRect = rect(right), cardRect = rect(card);
                if (!leftRect || !rightRect || !cardRect || left.contains(seed.anchor) || !right.contains(seed.anchor) ||
                    leftRect.width < 200 || rightRect.width < 180 || leftRect.height < 200 || rightRect.height < 200 ||
                    Math.abs(leftRect.top - rightRect.top) > 4 || Math.abs(leftRect.bottom - rightRect.bottom) > 4 ||
                    rightRect.left < leftRect.right - 2 || rightRect.left - leftRect.right > 32 ||
                    Math.abs(cardRect.left - leftRect.left) > 4 || Math.abs(cardRect.right - rightRect.right) > 4 ||
                    Math.abs(cardRect.top - leftRect.top) > 4 || Math.abs(cardRect.bottom - leftRect.bottom) > 4) continue;
                // This is a structural card boundary, independent of whether its
                // media is ready, exposed or even present. Never expand it later.
                let metadata = right;
                let rows = children(metadata);
                for (let wrappers = 0; rows && rows.length === 1 && wrappers < 4; wrappers++) {
                    if (!sameBounds(rect(metadata), rect(rows[0]))) break;
                    metadata = rows[0];
                    rows = children(metadata);
                }
                if (!rows || !rows.length) return refused(2, "The intended split post lacks bounded metadata rows.");
                const row = rows[0], rowRect = rect(row), metadataRect = rect(metadata);
                const rawRowLinks = Array.from(anchors).filter(anchor => row.contains(anchor));
                const rowLinks = rawRowLinks.filter(rendered);
                const profiles = rowLinks.filter(anchor => profileLink(anchor) !== null);
                const linkProof = authorRowLinks(rawRowLinks, rowLinks, profiles);
                const images = Array.from(mediaElements).filter(element => row.contains(element) && rendered(element));
                const avatar = images.length === 1 && images[0].tagName === "IMG" ? images[0] : null;
                const avatarRect = avatar && rect(avatar);
                const singleAuthor = !rowLinks.some(anchor => postRoute(anchor.href) || (profileLink(anchor) && profileLink(anchor) !== owner)) &&
                    avatar && visible(avatar) && avatarRect &&
                    avatarRect.width >= 16 && avatarRect.width <= 96 && avatarRect.height >= 16 && avatarRect.height <= 96 &&
                    Math.abs(avatarRect.width - avatarRect.height) <= 4;
                // Primary context only corroborates this independently timed
                // original owner; it never enables coauthor mapping.
                const primaryVisit = !route.owner && !association && expectedPrimaryOwner === owner;
                const retainedPair = !route.owner && association && expectedCoauthor === association.profile &&
                    owner === association.original_author && route.shortcode === association.shortcode;
                const summaryAction = profiles.length === 1 && (rowLinks.length === 2 || rowLinks.length === 3)
                    ? rowLinks.find(anchor => anchor !== profiles[0] && postRoute(anchor.href)) : null;
                const attribution = authorAttribution(rowRect, rowLinks, profiles, images, linkProof, summaryAction);
                const authorLinks = attribution.link ? rowLinks.filter(anchor => anchor !== attribution.link) : rowLinks;
                const explicit = rowRect && profiles.length === 2 && (primaryVisit || retainedPair)
                    ? explicitAuthorRow(row, rowRect, authorLinks, images, attribution.link, linkProof) : null;
                const sponsored = rowRect && primaryVisit && (!singleAuthor || profiles.length !== 1 || rowRect.height > 96)
                    ? sponsoredAuthorRow(row, rowRect, rowLinks, avatar, avatarRect) : null;
                const name = sponsored?.name || (profiles.length === 1 ? profiles[0] : explicit?.first);
                const nameText = name?.innerText || "";
                // Only a fully classified summary row may corroborate a retained
                // association or omit its one neutral attribution from geometry.
                const strictSummaryLinks = summaryAction && linkProof.count === rowLinks.length &&
                    (rowLinks.length === 2 || attribution.link) &&
                    [profiles[0], summaryAction].every(link => link.href.length <= 2048 &&
                        instagramURL(link.href)?.origin === route.url.origin && !authorLinkHazards(link) &&
                        (!link.target || link.target === "_self") && !link.hasAttribute("download"));
                const summaryLinks = strictSummaryLinks ? authorLinks : rowLinks;
                const hasSummaryAttribution = !!(strictSummaryLinks && attribution.link);
                const usesSummary = !singleAuthor && !explicit && !sponsored;
                if (diagnostics) {
                    try {
                        // Snapshot-only RowMask, bits 0..13 in the same order as
                        // the unchanged common refusal immediately below: rects,
                        // visibility, short/tall height, top/left/right alignment,
                        // missing/hidden/wrong-owner name, long/wrong label,
                        // nested time/article, no admitted author form.
                        const rowMask = [
                            !rowRect || !metadataRect, !visible(row), rowRect && rowRect.height < 24,
                            rowRect && rowRect.height > 96 && !sponsored,
                            rowRect && Math.abs(rowRect.top - rightRect.top) > 4,
                            rowRect && Math.abs(rowRect.left - rightRect.left) > 4,
                            rowRect && Math.abs(rowRect.right - rightRect.right) > 4,
                            !name, name && !visible(name), name && profileLink(name) !== owner,
                            nameText.length > 90, nameText.trim().toLowerCase() !== owner,
                            !!row.querySelector("time, article"),
                            usesSummary && !(name && sharedAuthorRow(row, rowRect, summaryLinks, images, name, hasSummaryAttribution))
                        ].reduce((mask, failed, index) => mask + (failed ? 2 ** index : 0), 0);
                        diagnostics.scopeSplitPairRefusal = 0;
                        diagnostics.scopeSplitCountRefusal = 0;
                        diagnostics.scopeSplitSponsorRefusal = 0;
                        // Structural shapes are diagnostic facts, not managed
                        // profile/association authority. Manual Inspect has none.
                        const exactName = rowLinks.find(anchor => profileLink(anchor) === owner &&
                            (anchor.innerText || "").trim().toLowerCase() === owner);
                        const pairShape = explicit || (rowRect && profiles.length === 2 && explicitAuthorRow(row, rowRect, authorLinks, images, attribution.link, linkProof));
                        const sponsorShape = sponsored || (rowRect && avatar &&
                            (!singleAuthor || profiles.length !== 1 || rowRect.height > 96) &&
                            sponsoredAuthorRow(row, rowRect, rowLinks, avatar, avatarRect));
                        const countShape = rowRect && exactName &&
                            sharedAuthorRow(row, rowRect, summaryLinks, images, exactName, hasSummaryAttribution, true);
                        // RowForms: 1 single, 2 count, 4 pair, 8 sponsor,
                        // 16 actual primary visit, 32 actual retained pair.
                        const forms = (singleAuthor ? 1 : 0) + (countShape ? 2 : 0) + (pairShape ? 4 : 0) +
                            (sponsorShape ? 8 : 0) + (primaryVisit ? 16 : 0) + (retainedPair ? 32 : 0);
                        const profileTargets = new Set(), ownerAvatarMedia = new Set(), allMedia = Array.from(mediaElements);
                        let ownerTextLinks = 0, ownerAvatarLinks = 0, otherTextLinks = 0, otherAvatarLinks = 0,
                            samePostLinks = 0, countLinks = 0, otherLinks = 0, countLabelMask = 0;
                        for (const anchor of rowLinks) {
                            const profile = profileLink(anchor), target = postRoute(anchor.href), label = anchor.innerText || "";
                            if (profile) profileTargets.add(profile);
                            const contained = images.filter(image => image.tagName === "IMG" && anchor.contains(image));
                            const profileText = !!profile && label.length <= 30 && label.trim().toLowerCase() === profile &&
                                !allMedia.some(element => anchor.contains(element)) && !anchor.querySelector("time");
                            const ownerText = profile === owner && profileText;
                            const role = anchor.getAttribute("role");
                            const profileAvatar = !!profile && !profileText && label.length <= 90 && !label.trim() && contained.length > 0 &&
                                (role === null || role === "link") && anchor.getAttribute("aria-disabled") !== "true" &&
                                allMedia.filter(element => anchor.contains(element)).every(element => contained.includes(element)) &&
                                !anchor.querySelector("time,article,button,[role='button'],[contenteditable],a[href]");
                            const ownerAvatar = profile === owner && profileAvatar;
                            const samePost = target && target.shortcode === route.shortcode && (!target.owner || target.owner.toLowerCase() === owner);
                            // CountLabelMask: 1 existing exact grammar; 2 compact
                            // whitespace-only shape. Compact-only is not a count
                            // link and never grants author or media authority.
                            const countLabel = samePost && label.length <= 40 && /^(?:외\s+[1-9][0-9]?\s*명|and\s+[1-9][0-9]?\s+others?)$/i.test(label.trim());
                            if (samePost && label.length <= 40 && /^(?:외[1-9][0-9]?명|and[1-9][0-9]?others?)$/i.test(label.replace(/\s+/g, ""))) countLabelMask |= 2;
                            if (countLabel) countLabelMask |= 1;
                            ownerTextLinks += Number(ownerText);
                            ownerAvatarLinks += Number(ownerAvatar);
                            otherTextLinks += Number(profile !== owner && profileText);
                            otherAvatarLinks += Number(profile !== owner && profileAvatar);
                            if (ownerAvatar) contained.forEach(image => ownerAvatarMedia.add(image));
                            samePostLinks += Number(!!samePost);
                            countLinks += Number(!!countLabel);
                            if (!ownerText && !ownerAvatar && !countLabel) otherLinks++;
                        }
                        let foreignPosts = 0, foreignOwners = 0, foreignRendered = 0;
                        for (const anchor of anchors) {
                            if (!card.contains(anchor)) continue;
                            const target = postRoute(anchor.href);
                            if (!target) continue;
                            const foreignPost = target.shortcode !== route.shortcode;
                            const foreignOwner = !!target.owner && target.owner.toLowerCase() !== owner;
                            foreignPosts += Number(foreignPost);
                            foreignOwners += Number(foreignOwner);
                            if ((foreignPost || foreignOwner) && rendered(anchor)) foreignRendered++;
                        }
                        const needsPublication = pairShape || sponsorShape ||
                            (strictSummaryLinks && countShape && (attribution.link || retainedPair));
                        const publication = needsPublication ? originalPublication(card, route, owner, null, diagnostics) : null;
                        // ConflictMask: 1 nested article, 2 foreign shortcode,
                        // 4 foreign prefixed owner, 8 publication proof missing,
                        // 16 retained-association instant mismatch.
                        const conflict = (card.querySelector("article") ? 1 : 0) + (foreignPosts ? 2 : 0) +
                            (foreignOwners ? 4 : 0) + (needsPublication && !publication ? 8 : 0) +
                            (retainedPair && publication && publication !== association.published_at_utc ? 16 : 0);
                        const rounded = value => Number.isFinite(value) ? Math.round(Math.max(-1e9, Math.min(1e9, value))) : 0;
                        Object.assign(diagnostics, {
                            scopeSplitRowMask: rowMask, scopeSplitRowForms: forms,
                            scopeSplitRawLinks: Math.min(513, rawRowLinks.length),
                            scopeSplitHiddenLinks: Math.min(513, linkProof.hiddenCount), scopeSplitHiddenMask: linkProof.hiddenMask,
                            scopeSplitMetadataKind: attribution.kind,
                            scopeSplitMetadataRefusal: attribution.refusal | (attribution.link && !pairShape && !countShape ? 64 : 0),
                            // Structural pair only; publication and managed
                            // profile/association authority remain independent.
                            scopeSplitMetadataPair: attribution.link && pairShape ? 1 : 0,
                            scopeSplitProfileTargets: Math.min(513, profileTargets.size), scopeSplitOwnerTextLinks: Math.min(513, ownerTextLinks),
                            scopeSplitOwnerAvatarLinks: Math.min(513, ownerAvatarLinks), scopeSplitOwnerAvatarMedia: Math.min(101, ownerAvatarMedia.size),
                            scopeSplitOtherTextLinks: Math.min(513, otherTextLinks), scopeSplitOtherAvatarLinks: Math.min(513, otherAvatarLinks),
                            scopeSplitSamePostLinks: Math.min(513, samePostLinks), scopeSplitCountLinks: Math.min(513, countLinks),
                            scopeSplitOtherLinks: Math.min(513, otherLinks), scopeSplitCountLabelMask: countLabelMask,
                            scopeSplitRowLinks: Math.min(513, rowLinks.length), scopeSplitRowProfiles: Math.min(513, profiles.length),
                            scopeSplitRowMedia: Math.min(101, images.length), scopeSplitRowHeight: Math.max(0, rounded(rowRect?.height)),
                            scopeSplitRowTopDelta: rounded(rowRect ? rowRect.top - rightRect.top : NaN),
                            scopeSplitRowLeftDelta: rounded(rowRect ? rowRect.left - rightRect.left : NaN),
                            scopeSplitRowRightDelta: rounded(rowRect ? rowRect.right - rightRect.right : NaN),
                            scopeSplitConflictMask: conflict, scopeSplitForeignPosts: Math.min(513, foreignPosts),
                            scopeSplitForeignOwners: Math.min(513, foreignOwners), scopeSplitForeignRendered: Math.min(513, foreignRendered)
                        });
                    } catch (_) {
                        try { diagnostics.scopeSplitDiagnosticError = 1; } catch (_) { /* Optional sink. */ }
                    }
                }
                const invalidRow = !rowRect || !metadataRect || !visible(row) || rowRect.height < 24 || (rowRect.height > 96 && !sponsored) ||
                    Math.abs(rowRect.top - rightRect.top) > 4 || Math.abs(rowRect.left - rightRect.left) > 4 ||
                    Math.abs(rowRect.right - rightRect.right) > 4 ||
                    !name || !visible(name) || profileLink(name) !== owner || nameText.length > 90 || nameText.trim().toLowerCase() !== owner ||
                    row.querySelector("time, article");
                const summaryProof = !invalidRow && usesSummary
                    ? sharedAuthorRow(row, rowRect, summaryLinks, images, name, hasSummaryAttribution) : null;
                if (invalidRow || (usesSummary && !summaryProof)) {
                    return refused(3, "The intended split post lacks one independent top author row.");
                }
                if (card.querySelector("article") || Array.from(anchors).some(anchor => {
                    if (!card.contains(anchor)) return false;
                    const target = postRoute(anchor.href);
                    return target && (target.shortcode !== route.shortcode || (target.owner && target.owner.toLowerCase() !== owner));
                })) return refused(4, "The intended split post contains conflicting post evidence.");
                const strictSummary = usesSummary && strictSummaryLinks;
                const needsPublication = explicit || sponsored || (strictSummary && (attribution.link || retainedPair));
                const publication = needsPublication ? originalPublication(card, route, owner, null) : null;
                if (needsPublication && (!publication || (retainedPair && publication !== association.published_at_utc))) {
                    return refused(4, "The intended split post contains conflicting post evidence.");
                }
                // A primary-author row proves only the owner named by the timed
                // permalink. Only a retained association can map to a coauthor.
                const coauthored = (explicit || strictSummary) && retainedPair;
                candidates.set(card, { scope: left, owner: coauthored ? expectedCoauthor : owner,
                    ...(coauthored ? { coauthored: true, association } : {}),
                    authorProof: { card, row, name, avatars: images,
                        action: usesSummary ? summaryAction : null,
                        publication, sponsored,
                        ...(summaryProof?.textBounds ? { summaryTextBounds: summaryProof.textBounds } : {}),
                        ...(strictSummary && attribution.link ? { attribution: attribution.link } : {}),
                        ...(explicit ? { coauthor: explicit.last, coauthorName: explicit.other, nameRow: explicit.nameRow,
                            attribution: explicit.attribution } : {}) } });
                found = true;
                break;
            }
            if (!found) return refused(5, "Cannot identify the intended split post's fixed card boundary.");
        }
        count("scopeSplitCandidates", candidates.size);
        if (candidates.size !== 1) return refused(6, "More than one intended split post card is plausible.");
        count("scopeSplitAccepted", 1);
        return candidates.values().next().value;
    }

    function articlelessScope(route, diagnostics, expectedCoauthor = null, association = null, expectedPrimaryOwner = null) {
        const count = (name, value) => { if (diagnostics) diagnostics[name] = value; };
        const refused = (stage, reason) => {
            count("scopeFallbackRefusal", stage);
            return { reason };
        };
        count("scopeFallbackAttempted", 1);
        const mains = Array.from(document.querySelectorAll("main")).filter(rendered);
        if (mains.length !== 1) return refused(1, "Cannot identify exactly one main for the intended post scope.");
        const main = mains[0];
        const anchors = main.querySelectorAll("a[href]");
        const mediaElements = main.querySelectorAll("img, video");
        count("scopeFallbackAnchors", Math.min(513, anchors.length));
        count("scopeFallbackMedia", Math.min(101, mediaElements.length));
        if (anchors.length > 512 || mediaElements.length > 100) {
            return refused(2, "The intended post scope exceeds bounded inspection limits.");
        }
        const owners = new Set();
        const seeds = [];
        for (const anchor of anchors) {
            if (!rendered(anchor)) continue;
            const target = postRoute(anchor.href);
            if (!target || target.shortcode !== route.shortcode || !target.owner ||
                !/^[A-Za-z0-9._]{1,30}$/.test(target.owner) || reservedProfiles.has(target.owner.toLowerCase())) continue;
            const owner = target.owner.toLowerCase();
            owners.add(owner);
            const times = anchor.querySelectorAll("time[datetime]");
            if (times.length > 100) return refused(2, "The intended post scope exceeds bounded inspection limits.");
            seeds.push({ anchor, owner, timed: Array.from(times).some(rendered) });
        }
        count("scopeFallbackSeeds", seeds.length);
        const timed = seeds.filter(seed => seed.timed);
        count("scopeFallbackTimedSeeds", timed.length);
        if (!seeds.length) return refused(3, "The intended post scope lacks exact owner permalink evidence.");
        if (owners.size !== 1 || (route.owner && !owners.has(route.owner.toLowerCase()))) {
            return refused(4, "The intended post scope has conflicting owner permalink evidence.");
        }
        const headers = main.querySelectorAll("header");
        count("scopeFallbackHeaders", Math.min(101, headers.length));
        if (headers.length > 100) return refused(2, "The intended post scope exceeds bounded inspection limits.");
        const owner = seeds[0].owner;
        const ownerHeaders = Array.from(headers).filter(header => {
            if (!rendered(header)) return false;
            const evidence = profileOwner(header);
            return !evidence.ambiguous && evidence.owner === owner;
        });
        count("scopeFallbackOwnerHeaders", ownerHeaders.length);
        if (!ownerHeaders.length) {
            const split = splitPostScope(route, main, anchors, mediaElements, timed, owner, diagnostics, expectedCoauthor, association, expectedPrimaryOwner);
            if (split.scope) return { ...split, scopeKind: "split_media_pane" };
            articlelessLayoutDiagnostics(main, anchors, mediaElements, seeds, owner, diagnostics);
            return refused(6, split.reason || "The intended post scope lacks an independent owner header boundary.");
        }
        const candidates = new Map();
        let maxDepth = 0;
        for (const seed of timed.length ? timed : seeds) {
            let depth = 0;
            let scope = seed.anchor.parentElement;
            for (; scope && scope !== main && depth < 16;
                scope = scope.parentElement, depth++) {
                maxDepth = Math.max(maxDepth, depth + 1);
                count("scopeFallbackDepth", maxDepth);
                if (!main.contains(scope) || scope === document.body || scope === document.documentElement) break;
                if (!ownerHeaders.some(header => scope.contains(header))) continue;
                // Fix the metadata boundary before observing media readiness. A
                // covered or empty post must never expand into a sibling's image.
                if (scope.closest("header")) break;
                candidates.set(scope, { scope, owner: seed.owner });
                break;
            }
            if (scope && scope !== main && depth === 16) {
                return refused(2, "The intended post scope exceeds bounded inspection limits.");
            }
            if (!scope || scope === main || !candidates.has(scope)) {
                return refused(6, "The intended post scope lacks an independent owner header boundary.");
            }
        }
        count("scopeFallbackCandidates", candidates.size);
        if (candidates.size !== 1) {
            return refused(5, "Cannot identify exactly one intended post scope from owner permalink evidence.");
        }
        const candidate = candidates.values().next().value;
        const scope = candidate.scope;
        if (scope.querySelector("article")) {
            count("scopeFallbackNestedArticle", 1);
            return refused(5, "The intended post scope contains an unrelated post article.");
        }
        if (Array.from(scope.querySelectorAll("a[href]")).some(anchor => {
            const target = postRoute(anchor.href);
            return target && target.shortcode !== route.shortcode;
        })) {
            count("scopeFallbackForeignPost", 1);
            return refused(5, "The intended post scope contains another post permalink.");
        }
        const header = profileOwner(scope);
        if (header.ambiguous || header.owner !== candidate.owner) {
            count("scopeFallbackOwnerConflict", 1);
            return refused(4, "The intended post scope has conflicting owner header evidence.");
        }
        if (!visible(scope)) return refused(7, "The intended post is outside the current viewport.");
        return candidate;
    }

    function articlelessPost(route, diagnostics, expectedCoauthor = null, association = null, expectedPrimaryOwner = null) {
        const candidate = articlelessScope(route, diagnostics, expectedCoauthor, association, expectedPrimaryOwner);
        if (!candidate.scope || candidate.reason) return candidate;
        const scope = candidate.scope;
        const count = (name, value) => { if (diagnostics) diagnostics[name] = value; };
        const refused = (stage, reason) => { count("scopeFallbackRefusal", stage); return { reason }; };
        const media = mediaIn(scope, route, diagnostics);
        count("scopeFallbackReadyMedia", media.length);
        if (media.length !== 1) {
            return refused(7, media.length ? "More than one displayed media item is plausible." : mediaNotReadyReason);
        }
        // A permalink thumbnail is never proof of the current post's media.
        if (media[0].element.closest("a[href]")) {
            count("scopeFallbackLinkedMedia", 1);
            return refused(8, "A linked thumbnail cannot establish the intended post media.");
        }
        count("scopeFallbackAccepted", 1);
        return { ...candidate, media };
    }

    function activePost(route, diagnostics = null, expectedCoauthor = null, association = null, requireReadyMedia = true, expectedPrimaryOwner = null) {
        const retainedAssociation = association === null ? null : checkedAssociation(association, route, expectedCoauthor);
        if (association !== null && !retainedAssociation) return { reason: "The shared-post association is invalid." };
        const dialogs = Array.from(document.querySelectorAll("[role='dialog']")).filter(visible);
        const postDialogs = dialogs.filter(dialog => dialog.querySelector("article"));
        if (postDialogs.length > 1) return { reason: "More than one post dialog is visible." };
        if (dialogs.length && !postDialogs.length) return { reason: "A dialog obscures the post; review the browser." };
        const scope = postDialogs[0] || document.querySelector("main") || document;
        const articles = Array.from(scope.querySelectorAll("article")).filter(article =>
            !article.parentElement.closest("article") && rendered(article));
        if (!articles.length && !dialogs.length) {
            // Preparation may use this independently proven fixed card before
            // its covered media is admitted. Ordinary observations remain strict.
            return requireReadyMedia ? articlelessPost(route, diagnostics, expectedCoauthor, retainedAssociation, expectedPrimaryOwner)
                : articlelessScope(route, diagnostics, expectedCoauthor, retainedAssociation, expectedPrimaryOwner);
        }
        const matching = articles.filter(article => Array.from(article.querySelectorAll("a[href]")).some(anchor => {
            const target = postRoute(anchor.href);
            return target && target.shortcode === route.shortcode;
        }));
        const candidates = matching.length ? matching : articles;
        if (candidates.length !== 1) return { reason: "Cannot identify exactly one intended post article." };
        const article = candidates[0];
        if (!visible(article)) return { reason: "The intended post is outside the current viewport." };
        if (diagnostics) {
            try { Object.assign(diagnostics, semanticHeaderCounts(article, route)); } catch (_) { /* Optional snapshot sink. */ }
        }
        // Semantic ARTICLE metadata remains owned when its genuine header scrolls
        // offscreen. This does not grant visibility to its media or controls.
        const owner = profileOwner(article, true);
        if (diagnostics) {
            try { collaboratorSummary(article, route, owner.owner, diagnostics); }
            catch (_) {
                try { diagnostics.scopeSemanticSummaryRefusal = 99; } catch (_) { /* Optional snapshot sink. */ }
            }
        }
        if (owner.ambiguous) {
            const captured = expectedCoauthor && semanticCoauthorAssociation(article, route, expectedCoauthor);
            if (!captured || (retainedAssociation &&
                (captured.original_author !== retainedAssociation.original_author ||
                    captured.published_at_utc !== retainedAssociation.published_at_utc))) {
                return { reason: "The post header has conflicting owner evidence." };
            }
            return { scope: article, owner: expectedCoauthor, coauthored: true, association: captured };
        }
        if (route.owner && owner.owner && route.owner.toLowerCase() !== owner.owner) {
            return { reason: "The post header does not match the owner in the current route." };
        }
        if (expectedCoauthor && corroboratedAssociation(article, route, expectedCoauthor, retainedAssociation, owner.owner)) {
            return { scope: article, owner: expectedCoauthor, coauthored: true };
        }
        return { scope: article, owner: owner.owner };
    }

    function wrongMediaLink(element, route) {
        const link = element.closest("a[href]");
        if (!link) return false;
        const linkURL = instagramURL(link.href);
        const target = postRoute(link.href);
        return !target || target.shortcode !== route.shortcode || !linkURL;
    }

    function belongsToPostScope(element, scope) {
        return scope.contains(element) && element.closest("article") === (scope.tagName === "ARTICLE" ? scope : null);
    }

    function mediaReadiness(element, route) {
        if (element.closest(excludedContainers)) return "excludedContainer";
        if (/(?:profile\s*(?:picture|photo)|avatar|프로필\s*사진)/i.test(element.getAttribute("alt") || "")) return "avatarLabel";
        if (wrongMediaLink(element, route)) return "wrongLink";
        const rect = element.getBoundingClientRect();
        if (rect.width < 100 || rect.height < 100) return "smallRect";
        if (element.tagName === "IMG" && (!element.complete || element.naturalWidth < 100 ||
            element.naturalHeight < 100 || !element.currentSrc)) return "incompleteImage";
        return null;
    }

    // Scope proof and its selected media belong to this synchronous observation.
    // Article-less scope admission already inspects its fixed media pane; reuse
    // that result rather than repeating ownership and exposure work afterward.
    function observePost(route, diagnostics = null, expectedCoauthor = null, association = null, expectedPrimaryOwner = null) {
        const active = activePost(route, diagnostics, expectedCoauthor, association, true, expectedPrimaryOwner);
        if (!active.scope || active.reason) return active;
        return { ...active, media: active.media || mediaIn(active.scope, route, diagnostics) };
    }

    function describeLargeMedia(counters, prefix, element, route, exposure) {
        const rounded = value => Number.isFinite(value) ? Math.round(Math.max(-1e9, Math.min(1e9, value))) : 0;
        const rect = element.getBoundingClientRect();
        const isImage = element.tagName === "IMG";
        const width = isImage ? element.naturalWidth : element.videoWidth;
        const height = isImage ? element.naturalHeight : element.videoHeight;
        const x = (Math.max(0, rect.left) + Math.min(innerWidth, rect.right)) / 2;
        const y = (Math.max(0, rect.top) + Math.min(innerHeight, rect.bottom)) / 2;
        const inViewport = visible(element);
        const hit = inViewport ? document.elementFromPoint(x, y) : null;
        const directHit = !!hit && (hit === element || element.contains(hit));
        const tag = hit?.tagName?.toUpperCase();
        const tagCode = !hit ? 0 : tag === "IMG" ? 1 : tag === "DIV" ? 2 : tag === "SVG" ? 3 : tag === "A" ? 4 : tag === "BUTTON" ? 5 : 6;
        const hitRect = hit?.getBoundingClientRect();
        const hitStyle = hit ? getComputedStyle(hit) : null;
        const background = hitStyle?.backgroundColor || "";
        const transparent = background === "transparent" || /^rgba\([^)]*,\s*0(?:\.0+)?\s*\)$/.test(background) || /\/\s*0(?:\.0+)?\s*\)$/.test(background);
        const stacked = inViewport && typeof document.elementsFromPoint === "function"
            ? document.elementsFromPoint(x, y).some(node => node === element || element.contains(node)) : directHit;
        const excluded = !!element.closest(excludedContainers);
        const avatar = /(?:profile\s*(?:picture|photo)|avatar|프로필\s*사진)/i.test(element.getAttribute("alt") || "");
        const wrongLink = wrongMediaLink(element, route);
        const small = rect.width < 100 || rect.height < 100;
        const incomplete = isImage && (!element.complete || width < 100 || height < 100 || !element.currentSrc);
        const values = {
            Present: 1, Kind: isImage ? 1 : 2,
            Top: rounded(rect.top), Bottom: rounded(rect.bottom), Left: rounded(rect.left), Right: rounded(rect.right),
            Width: rounded(rect.width), Height: rounded(rect.height),
            NaturalWidth: rounded(width || 0), NaturalHeight: rounded(height || 0),
            ExcludedContainer: excluded ? 1 : 0, NotVisible: inViewport ? 0 : 1,
            CenterCovered: inViewport && !directHit ? 1 : 0, AvatarLabel: avatar ? 1 : 0,
            WrongLink: wrongLink ? 1 : 0, SmallRect: small ? 1 : 0, IncompleteImage: incomplete ? 1 : 0,
            Accepted: !excluded && exposure.visible && !avatar && !wrongLink && !small && !incomplete ? 1 : 0,
            MediaVisible: exposure.visible ? 1 : 0, MediaCovered: exposure.hasArea && !exposure.visible ? 1 : 0,
            ClippedTop: rounded(exposure.clipped.top), ClippedLeft: rounded(exposure.clipped.left),
            ClippedWidth: rounded(exposure.clipped.width), ClippedHeight: rounded(exposure.clipped.height),
            HitTag: tagCode, HitWidth: rounded(hitRect?.width || 0), HitHeight: rounded(hitRect?.height || 0),
            HitSameParent: !!hit && hit.parentElement === element.parentElement ? 1 : 0,
            StackIncludesMedia: stacked ? 1 : 0, HitBackgroundTransparent: transparent ? 1 : 0,
            HitOpacityZero: hitStyle && Number(hitStyle.opacity) === 0 ? 1 : 0
        };
        for (const [key, value] of Object.entries(values)) counters[prefix + key] = value;
    }

    function mediaIn(scope, route, counters = null) {
        const result = [];
        let inspected = 0;
        let described = 0;
        for (const element of scope.querySelectorAll("img, video")) {
            const counted = counters && inspected < 100;
            let exposure = null;
            inspected++;
            if (counted) {
                counters.intendedArticleMedia++;
                try {
                    const rect = element.getBoundingClientRect();
                    if (described < 3 && rect.width >= 100 && rect.height >= 100 && rendered(element)) {
                        described++;
                        exposure = mediaVisibility(element, scope);
                        describeLargeMedia(counters, "candidate" + described, element, route, exposure);
                    }
                } catch (_) {
                    counters.mediaDiagnosticError = 1;
                }
            }
            if (counters && inspected > 100) counters.articleMediaCapped = 1;
            const refusal = mediaReadiness(element, route);
            if (refusal === "excludedContainer") { if (counted) counters.excludedContainer++; continue; }
            if (counted && visible(element) && !visiblePoint(element)) counters.centerCovered++;
            exposure = exposure || mediaVisibility(element, scope);
            if (!exposure.visible) {
                if (counted) {
                    const rect = exposure.original;
                    if (rect.width < 100 || rect.height < 100) counters.smallRect++;
                    else counters[exposure.hasArea ? "mediaCovered" : "notVisible"]++;
                }
                continue;
            }
            if (counted) counters.mediaVisible++;
            if (refusal) { if (counted) counters[refusal]++; continue; }
            const rect = element.getBoundingClientRect();
            const kind = element.tagName === "VIDEO" ? "video" : "image";
            const width = kind === "image" ? element.naturalWidth : element.videoWidth;
            const height = kind === "image" ? element.naturalHeight : element.videoHeight;
            if (counted) counters[kind === "image" ? "acceptedImage" : "acceptedVideo"]++;
            result.push({
                element,
                candidate: {
                    kind, source: element.currentSrc || "",
                    width: Math.max(0, Math.round(width || 0)), height: Math.max(0, Math.round(height || 0)),
                    renderedWidth: rect.width, renderedHeight: rect.height
                }
            });
        }
        return result;
    }

    function nextControlCandidates(scope, current) {
        if (!current) return { controls: [], capped: false };
        const mediaRect = current.element.getBoundingClientRect();
        const article = current.element.closest("article");
        const buttons = scope.querySelectorAll("button, [role='button']");
        if (buttons.length > 256) return { controls: [], capped: true };
        let capped = false;
        const controls = Array.from(buttons).filter(button => {
            if (!rendered(button) || button.closest(excludedContainers) || button.closest("article") !== article ||
                button.closest("a[href]")) return false;
            const labels = [button.getAttribute("aria-label"), button.getAttribute("title"), text(button)];
            const icons = button.querySelectorAll("[aria-label]");
            if (icons.length > 32) { capped = true; return false; }
            for (const icon of icons) labels.push(icon.getAttribute("aria-label"));
            if (!labels.some(label => /^(?:next(?:\s+(?:slide|photo|image))?|다음(?:\s*(?:슬라이드|사진|이미지))?)$/i.test((label || "").trim()))) return false;
            const rect = button.getBoundingClientRect();
            const x = rect.left + rect.width / 2;
            const y = rect.top + rect.height / 2;
            return [x, y, mediaRect.left, mediaRect.right, mediaRect.top, mediaRect.bottom].every(Number.isFinite) &&
                x >= mediaRect.left - 64 && x <= mediaRect.right + 64 &&
                y >= mediaRect.top - 64 && y <= mediaRect.bottom + 64;
        });
        return { controls, capped };
    }

    function actionableNextControl(control) {
        return !control.disabled && control.getAttribute("aria-disabled") !== "true" &&
            typeof control.click === "function" && !!visiblePoint(control);
    }

    function nextControls(scope, current) {
        const candidates = nextControlCandidates(scope, current);
        return candidates.capped ? [] : candidates.controls.filter(actionableNextControl);
    }

    function nextControlOcclusion(control, card = null, retainedPoint = null) {
        if (!visible(control)) return { point: null, hit: null, fixed: null, fixedCount: 0 };
        const bounds = control.getBoundingClientRect();
        const point = retainedPoint || { x: (Math.max(0, bounds.left) + Math.min(innerWidth, bounds.right)) / 2,
            y: (Math.max(0, bounds.top) + Math.min(innerHeight, bounds.bottom)) / 2 };
        if (![point.x, point.y].every(Number.isFinite) || point.x < 0 || point.x >= innerWidth ||
            point.y < 0 || point.y >= innerHeight) return { point: null, hit: null, fixed: null, fixedCount: 0 };
        const hit = document.elementFromPoint(point.x, point.y), fixed = [];
        const navigation = hit?.closest("nav, [role='navigation']");
        const modal = !!hit?.closest("[role='dialog'], [role='alertdialog'], [aria-modal='true']");
        const foreignArticle = !!hit?.closest("article");
        for (let node = hit, depth = 0; node && depth < 16; node = node.parentElement, depth++) {
            if (getComputedStyle(node).position !== "fixed" || !rendered(node)) continue;
            const rect = node.getBoundingClientRect();
            const finite = [rect.left, rect.top, rect.right, rect.bottom, rect.width, rect.height]
                .every(value => Number.isFinite(value) && Math.abs(value) <= 1e9);
            // Fixed CSS edges exclude classic scrollbars; inner dimensions do not.
            const viewportWidth = Math.min(innerWidth, document.documentElement.clientWidth || innerWidth);
            const viewportHeight = Math.min(innerHeight, document.documentElement.clientHeight || innerHeight);
            const bounded = finite && rect.height >= 1 && rect.height <= Math.min(160, viewportHeight / 2) &&
                Math.abs(rect.left) <= 2 && Math.abs(rect.right - viewportWidth) <= 2;
            const edge = bounded && Math.abs(rect.top) <= 2 ? 1
                : bounded && Math.abs(rect.bottom - viewportHeight) <= 2 ? 2 : 0;
            const insideCard = !!card?.contains(node), containsCard = !!card && node.contains(card);
            fixed.push({ element: node, rect, edge, navigation, modal, foreignArticle, insideCard, containsCard,
                eligible: edge === 2 && !!card && !!navigation && rendered(navigation) && !modal && !foreignArticle &&
                    point.x >= rect.left && point.x <= rect.right && point.y >= rect.top && point.y <= rect.bottom &&
                    !insideCard && !containsCard && !card.contains(navigation) && !navigation.contains(card) });
        }
        return { point, hit, fixed: fixed[0] || null, fixedCount: fixed.length };
    }

    function sameSplitAuthorProof(first, second) {
        const a = first.authorProof, b = second.authorProof;
        return first.scopeKind === "split_media_pane" && second.scopeKind === first.scopeKind && a && b &&
            a.card === b.card && a.row === b.row && a.name === b.name && a.action === b.action &&
            a.coauthor === b.coauthor && a.coauthorName === b.coauthorName && a.nameRow === b.nameRow &&
            a.attribution === b.attribution &&
            a.publication === b.publication && a.sponsored?.disclosure === b.sponsored?.disclosure &&
            a.sponsored?.sponsor === b.sponsored?.sponsor && a.sponsored?.sponsorLink === b.sponsored?.sponsorLink &&
            a.sponsored?.location === b.sponsored?.location && a.sponsored?.avatarLink === b.sponsored?.avatarLink &&
            a.avatars.length === b.avatars.length && a.avatars.every((avatar, index) => avatar === b.avatars[index]);
    }

    function authorProofSurvivesScroll(active, delta) {
        const proof = active.authorProof;
        if (active.scopeKind !== "split_media_pane" || !proof || !Number.isFinite(delta)) return false;
        if (proof.summaryTextBounds) {
            const width = Math.min(innerWidth, document.documentElement.clientWidth || innerWidth);
            const height = Math.min(innerHeight, document.documentElement.clientHeight || innerHeight);
            if (![width, height].every(Number.isFinite) || !proof.summaryTextBounds.every(bounds => {
                const top = bounds.top - delta, bottom = bounds.bottom - delta;
                // A reveal can settle within one pixel of the requested offset.
                // Keep the full text proof in view at either rounding edge.
                return [bounds.left, bounds.right, top, bottom].every(Number.isFinite) &&
                    bounds.left >= 0 && bounds.right <= width && top >= 1 && bottom <= height - 1;
            })) return false;
        }
        return [proof.row, proof.name, proof.coauthor, proof.nameRow, proof.attribution, proof.sponsored?.disclosure,
            proof.sponsored?.location, ...proof.avatars, proof.action].filter(Boolean).every(element => {
            if (!visible(element)) return false;
            const rect = element.getBoundingClientRect();
            return [rect.top, rect.bottom].every(Number.isFinite) && rect.bottom - delta > 1 && rect.top - delta < innerHeight - 1;
        });
    }

    function describeNextControl(counters, active, candidates) {
        let remaining = Math.max(0, 512 - Object.keys(counters).length);
        const put = (name, value) => {
            if (!Object.hasOwn(counters, name) && remaining-- <= 0) return;
            counters[name] = Number.isFinite(value) ? Math.round(Math.max(-1e9, Math.min(1e9, value))) : 0;
        };
        const describe = (prefix, element) => {
            put(prefix + "Present", element ? 1 : 0);
            if (!element) return;
            const rect = element.getBoundingClientRect();
            for (const key of ["left", "top", "right", "bottom", "width", "height"]) put(prefix + key[0].toUpperCase() + key.slice(1), rect[key]);
        };
        try {
            put("nextLayoutViewportWidth", document.documentElement.clientWidth);
            put("nextLayoutViewportHeight", document.documentElement.clientHeight);
            put("nextCandidateCount", candidates.controls.length);
            put("nextCandidatesCapped", candidates.capped ? 1 : 0);
            if (candidates.controls.length === 1) {
                const control = candidates.controls[0], state = nextControlOcclusion(control, active.authorProof?.card);
                describe("nextControl", control);
                const tags = ["IMG", "DIV", "SVG", "A", "BUTTON", "NAV"];
                put("nextHitTag", state.hit ? (tags.indexOf(state.hit.tagName.toUpperCase()) + 1 || 7) : 0);
                put("nextHitX", state.point?.x || 0); put("nextHitY", state.point?.y || 0);
                put("nextFixedCount", state.fixedCount);
                describe("nextFixed", state.fixed?.element);
                put("nextFixedEdge", state.fixed?.edge || 0);
                put("nextFixedNavigation", state.fixed?.navigation ? 1 : 0);
                put("nextFixedNavTag", state.fixed?.navigation?.tagName === "NAV" ? 1 : 0);
                put("nextFixedNavRole", state.fixed?.navigation?.getAttribute("role") === "navigation" ? 1 : 0);
                put("nextFixedModal", state.fixed?.modal ? 1 : 0);
                put("nextFixedForeignArticle", state.fixed?.foreignArticle ? 1 : 0);
                put("nextFixedInCard", state.fixed?.insideCard ? 1 : 0);
                put("nextFixedContainsCard", state.fixed?.containsCard ? 1 : 0);
                put("nextFixedEligible", state.fixed?.eligible && state.fixedCount === 1 ? 1 : 0);
            }
            const proof = active.authorProof;
            describe("nextAuthorRow", proof?.row); describe("nextAuthorName", proof?.name);
            describe("nextAuthorAvatar1", proof?.avatars[0]); describe("nextAuthorAvatar2", proof?.avatars[1]);
            describe("nextAuthorAction", proof?.action);
        } catch (_) { counters.diagnosticError = 1; }
    }

    function profileLinks() {
        const scope = document.querySelector("main") || document;
        const links = [];
        const seen = new Set();
        for (const anchor of scope.querySelectorAll("a[href]")) {
            if (anchor.closest(excludedContainers) || !visiblePoint(anchor)) continue;
            const route = postRoute(anchor.href);
            if (!route || seen.has(route.shortcode)) continue;
            seen.add(route.shortcode);
            links.push({ anchor, url: cleanURL(route.url) });
        }
        return links;
    }

    function structuralDiagnostics() {
        const limit = 100;
        const counts = {
            sampleLimit: limit, diagnosticError: 0,
            scopeSemanticAttempted: 0, scopeSemanticHeaderCount: 0,
            scopeSemanticRenderedLinks: 0, scopeSemanticProfileTargets: 0,
            scopeSemanticTextProfileLinks: 0, scopeSemanticAvatarLinks: 0,
            scopeSemanticImages: 0, scopeSemanticPrefixedOwners: 0, scopeSemanticCapped: 0,
            scopeSemanticSummaryRefusal: 0,
            scopeCollaboratorPopupRefusal: 0, scopeCollaboratorCloseRefusal: 0,
            scopeCollaboratorParticipantRefusal: 0, scopeCollaboratorProfiles: 0,
            scopeCollaboratorRenderedNames: 0, scopeCollaboratorHitNames: 0,
            article: 0, main: 0, roleMain: 0, dialogs: 0,
            mainFound: 0, mainTop: 0, mainBottom: 0, mainLeft: 0,
            mainRight: 0, mainWidth: 0, mainHeight: 0,
            mainRendered: 0, mainViewportVisible: 0,
            statusDocumentReady: 0, statusHasMain: 0, statusHasArticle: 0,
            sampledAnchors: 0, anchorsCapped: 0, allPostAnchors: 0,
            renderedPostAnchors: 0, visiblePostAnchors: 0, hitPostAnchors: 0,
            firstPostFound: 0, firstPostTop: 0, firstPostBottom: 0,
            firstPostLeft: 0, firstPostWidth: 0, firstPostHeight: 0,
            scrollY: 0, documentHeight: 0, viewportHeight: 0,
            sampledImages: 0, imagesCapped: 0, renderedImages: 0,
            visibleImages: 0, imagesWithSource: 0, mediaHitCenter: 0,
            hitIMG: 0, hitDIV: 0, hitSVG: 0, hitA: 0,
            hitBUTTON: 0, hitOther: 0, hitNone: 0,
            intendedArticleMedia: 0, articleMediaCapped: 0, mediaDiagnosticError: 0,
            scopeFallbackAttempted: 0, scopeFallbackAnchors: 0, scopeFallbackMedia: 0,
            scopeFallbackSeeds: 0, scopeFallbackTimedSeeds: 0, scopeFallbackDepth: 0,
            scopeFallbackCandidates: 0, scopeFallbackAccepted: 0, scopeFallbackRefusal: 0,
            scopeFallbackNestedArticle: 0, scopeFallbackForeignPost: 0,
            scopeFallbackOwnerConflict: 0, scopeFallbackReadyMedia: 0, scopeFallbackLinkedMedia: 0,
            scopeFallbackHeaders: 0, scopeFallbackOwnerHeaders: 0,
            scopeSplitAttempted: 0, scopeSplitDepth: 0, scopeSplitCandidates: 0,
            scopeSplitRefusal: 0, scopeSplitAccepted: 0,
            scopeSplitRowMask: 0, scopeSplitRowForms: 0, scopeSplitRowLinks: 0, scopeSplitRowProfiles: 0,
            scopeSplitRawLinks: 0, scopeSplitHiddenLinks: 0, scopeSplitHiddenMask: 0,
            scopeSplitMetadataKind: 0, scopeSplitMetadataRefusal: 0, scopeSplitMetadataPair: 0,
            scopeSplitProfileTargets: 0, scopeSplitOwnerTextLinks: 0, scopeSplitOwnerAvatarLinks: 0, scopeSplitOwnerAvatarMedia: 0,
            scopeSplitOtherTextLinks: 0, scopeSplitOtherAvatarLinks: 0,
            scopeSplitSamePostLinks: 0, scopeSplitCountLinks: 0, scopeSplitOtherLinks: 0, scopeSplitCountLabelMask: 0,
            scopeSplitRowMedia: 0, scopeSplitRowHeight: 0, scopeSplitRowTopDelta: 0,
            scopeSplitRowLeftDelta: 0, scopeSplitRowRightDelta: 0,
            scopeSplitPairRefusal: 0, scopeSplitCountRefusal: 0, scopeSplitSponsorRefusal: 0,
            scopeSplitConflictMask: 0, scopeSplitForeignPosts: 0, scopeSplitForeignOwners: 0, scopeSplitForeignRendered: 0,
            scopeSplitPublicationMask: 0, scopeSplitPublicationTimes: 0,
            scopeSplitPublicationPermalinks: 0, scopeSplitPublicationInstants: 0, scopeSplitDiagnosticError: 0,
            excludedContainer: 0, notVisible: 0, centerCovered: 0, mediaVisible: 0, mediaCovered: 0, avatarLabel: 0,
            wrongLink: 0, smallRect: 0, incompleteImage: 0, acceptedImage: 0, acceptedVideo: 0
        };
        try {
            const rounded = value => Number.isFinite(value) ? Math.round(Math.max(-1e9, Math.min(1e9, value))) : 0;
            counts.scrollY = rounded(window.scrollY);
            counts.documentHeight = rounded(Math.max(document.documentElement?.scrollHeight || 0, document.body?.scrollHeight || 0));
            counts.viewportHeight = rounded(innerHeight);
            counts.article = Math.min(limit, document.querySelectorAll("article").length);
            counts.main = Math.min(limit, document.querySelectorAll("main").length);
            counts.roleMain = Math.min(limit, document.querySelectorAll("[role='main']").length);
            counts.dialogs = Math.min(limit, document.querySelectorAll("[role='dialog']").length);

            // Diagnostic projection of page_status_script.js, not a navigation
            // admission rule. Real-WebKit fixtures compare these numeric facts
            // with that script's actual result, including an offscreen main.
            const statusVisible = element => {
                if (!element) return false;
                const rect = element.getBoundingClientRect();
                const width = Number(window.innerWidth || document.documentElement?.clientWidth || 0);
                const height = Number(window.innerHeight || document.documentElement?.clientHeight || 0);
                if (![rect.width, rect.height, rect.left, rect.right, rect.top, rect.bottom].every(Number.isFinite) ||
                    rect.width <= 0 || rect.height <= 0 || width <= 0 || height <= 0 ||
                    rect.right <= 0 || rect.bottom <= 0 || rect.left >= width || rect.top >= height) return false;
                for (let node = element; node; node = node.parentElement) {
                    const style = getComputedStyle(node);
                    if (node.hidden === true || node.inert === true ||
                        node.getAttribute?.("aria-hidden") === "true" ||
                        style.display === "none" || style.visibility === "hidden" ||
                        style.contentVisibility === "hidden" || Number(style.opacity) === 0) return false;
                }
                return true;
            };
            const main = document.querySelector("main");
            counts.statusDocumentReady = document.readyState !== "loading" ? 1 : 0;
            counts.statusHasMain = statusVisible(main) ? 1 : 0;
            counts.statusHasArticle = statusVisible(document.querySelector("article")) ? 1 : 0;
            if (main) {
                const rect = main.getBoundingClientRect();
                counts.mainFound = 1;
                counts.mainTop = rounded(rect.top);
                counts.mainBottom = rounded(rect.bottom);
                counts.mainLeft = rounded(rect.left);
                counts.mainRight = rounded(rect.right);
                counts.mainWidth = rounded(rect.width);
                counts.mainHeight = rounded(rect.height);
                counts.mainRendered = rendered(main) ? 1 : 0;
                counts.mainViewportVisible = visible(main) ? 1 : 0;
            }

            const anchors = document.querySelectorAll("a[href]");
            counts.sampledAnchors = Math.min(limit, anchors.length);
            counts.anchorsCapped = anchors.length > limit ? 1 : 0;
            for (let index = 0; index < counts.sampledAnchors; index++) {
                const anchor = anchors[index];
                if (!postRoute(anchor.href)) continue;
                counts.allPostAnchors++;
                if (rendered(anchor)) {
                    counts.renderedPostAnchors++;
                    if (!counts.firstPostFound) {
                        const rect = anchor.getBoundingClientRect();
                        counts.firstPostFound = 1;
                        counts.firstPostTop = rounded(rect.top);
                        counts.firstPostBottom = rounded(rect.bottom);
                        counts.firstPostLeft = rounded(rect.left);
                        counts.firstPostWidth = rounded(rect.width);
                        counts.firstPostHeight = rounded(rect.height);
                    }
                }
                if (visible(anchor)) counts.visiblePostAnchors++;
                if (visiblePoint(anchor)) counts.hitPostAnchors++;
            }

            const images = document.querySelectorAll("img");
            counts.sampledImages = Math.min(limit, images.length);
            counts.imagesCapped = images.length > limit ? 1 : 0;
            for (let index = 0; index < counts.sampledImages; index++) {
                const image = images[index];
                if (image.currentSrc) counts.imagesWithSource++;
                if (rendered(image)) counts.renderedImages++;
                if (!visible(image)) continue;
                counts.visibleImages++;
                const rect = image.getBoundingClientRect();
                const x = (Math.max(0, rect.left) + Math.min(innerWidth, rect.right)) / 2;
                const y = (Math.max(0, rect.top) + Math.min(innerHeight, rect.bottom)) / 2;
                const hit = document.elementFromPoint(x, y);
                if (hit && (hit === image || image.contains(hit))) counts.mediaHitCenter++;
                const tag = hit && hit.tagName ? hit.tagName.toUpperCase() : null;
                if (tag === null) counts.hitNone++;
                else if (tag === "IMG") counts.hitIMG++;
                else if (tag === "DIV") counts.hitDIV++;
                else if (tag === "SVG") counts.hitSVG++;
                else if (tag === "A") counts.hitA++;
                else if (tag === "BUTTON") counts.hitBUTTON++;
                else counts.hitOther++;
            }
        } catch (_) {
            // Diagnostics must remain available without exporting exception text or page data.
            counts.diagnosticError = 1;
        }
        return counts;
    }

    function snapshot() {
        const result = {
            url: location.href, readyState: document.readyState,
            visibility: document.visibilityState, width: Math.max(0, innerWidth), height: Math.max(0, innerHeight),
            hasFocus: document.hasFocus(), pageKind: "unsupported", shortcode: null, owner: null,
            blockReason: null, postLinks: [], media: [], canGoNext: false,
            diagnostics: structuralDiagnostics()
        };
        const url = instagramURL(location.href);
        if (!url) {
            result.blockReason = "Open a page on the HTTPS Instagram origin.";
            return result;
        }
        const blocked = blockingSurface(url);
        if (blocked) {
            result.pageKind = blocked.kind;
            result.blockReason = blocked.reason;
            return result;
        }
        const route = postRoute(url.href);
        if (!route) {
            const match = /^\/([A-Za-z0-9._]+)\/?$/.exec(url.pathname);
            result.pageKind = match && !reservedProfiles.has(match[1].toLowerCase()) ? "profile" : "unsupported";
            if (result.pageKind === "profile") result.postLinks = profileLinks().map(link => link.url);
            else result.blockReason = "Navigate to an Instagram profile or canonical post.";
            return result;
        }
        result.pageKind = "post";
        result.shortcode = route.shortcode;
        collaboratorPopupDiagnostics(route, result.diagnostics);
        const active = observePost(route, result.diagnostics);
        if (active.reason) {
            result.blockReason = active.reason;
            return result;
        }
        result.owner = active.owner;
        const media = active.media;
        result.media = media.map(item => item.candidate);
        if (media.length !== 1) {
            result.blockReason = media.length ? "More than one displayed media item is plausible." : mediaNotReadyReason;
            return result;
        }
        const candidates = nextControlCandidates(active.scope, media[0]);
        describeNextControl(result.diagnostics, active, candidates);
        result.canGoNext = !candidates.capped && candidates.controls.filter(actionableNextControl).length === 1;
        return result;
    }

    function openFirstPost() {
        const state = snapshot();
        if (state.blockReason || state.pageKind !== "profile") return { ok: false, message: state.blockReason || "Open a profile before choosing its first visible post." };
        const first = profileLinks()[0];
        if (!first) return { ok: false, message: "No visible, unobscured post link is available in this profile grid." };
        if (first.anchor.target && first.anchor.target !== "_self") return { ok: false, message: "The post link requests another browsing context." };
        first.anchor.click();
        return { ok: true, message: "Clicked the first visible Instagram post link; wait for the new route and media." };
    }

    function nextSlide(expectedShortcode, expectedSource) {
        const state = snapshot();
        if (state.blockReason || state.pageKind !== "post" || state.shortcode !== expectedShortcode ||
            typeof expectedSource !== "string" || !expectedSource || state.media.length !== 1 ||
            state.media[0].source !== expectedSource) {
            return { ok: false, message: state.blockReason || "The intended post or current media changed; inspect again before advancing." };
        }
        const route = postRoute(location.href);
        const active = activePost(route);
        if (!active.scope || active.reason) return { ok: false, message: active.reason || "The active post changed." };
        const media = mediaIn(active.scope, route);
        if (media.length !== 1 || media[0].candidate.source !== expectedSource) return { ok: false, message: "The current slide changed before its click guard." };
        const controls = nextControls(active.scope, media[0]);
        if (controls.length !== 1) return { ok: false, message: "Exactly one visible carousel Next control is required inside this post." };
        controls[0].click();
        return { ok: true, message: "Clicked the current post's carousel Next control; inspect the changed slide before saving." };
    }

    function transportObservation(expectedShortcode, expectedOwner, allowCoauthors = false, association = null, diagnostics = false,
        { proof = false, worklistPreflight = false } = {}) {
        function unavailable(stage, active = null) {
            const value = {kind:'loading', reason:'native_media_unavailable'};
            if (diagnostics !== true) return value;
            try {
                // Project only maintained literals and scalars from this failed
                // observation. Do not enable snapshot/layout diagnostic reads.
                const reasons = new Map([
                    ["Instagram requires identity or challenge verification.", "challenge"],
                    ["Log in manually in the browser before continuing.", "login_required"],
                    ["Instagram reports a restriction; stop and review the visible browser.", "restricted"],
                    ["The shared-post association is invalid.", "association_invalid"],
                    ["More than one post dialog is visible.", "post_dialog_not_unique"],
                    ["A dialog obscures the post; review the browser.", "dialog_obscured"],
                    ["Cannot identify exactly one intended post article.", "article_not_unique"],
                    ["The intended post is outside the current viewport.", "scope_offscreen"],
                    ["The post header has conflicting owner evidence.", "owner_conflict"],
                    ["The post header does not match the owner in the current route.", "route_owner_conflict"],
                    ["More than one displayed media item is plausible.", "media_ambiguous"],
                    [mediaNotReadyReason, "media_not_ready"],
                    ["A linked thumbnail cannot establish the intended post media.", "linked_thumbnail"],
                    ["The intended split post lacks an exact timed owner permalink.", "split_timed_owner_missing"],
                    ["The intended split post exceeds bounded permalink inspection.", "split_inspection_limit"],
                    ["The intended split post exceeds bounded child inspection.", "split_inspection_limit"],
                    ["The intended split post lacks bounded metadata rows.", "split_metadata_missing"],
                    ["The intended split post lacks one independent top author row.", "split_owner_row"],
                    ["The intended split post contains conflicting post evidence.", "split_post_conflict"],
                    ["Cannot identify the intended split post's fixed card boundary.", "split_card"],
                    ["More than one intended split post card is plausible.", "split_card_not_unique"],
                    ["Cannot identify exactly one main for the intended post scope.", "main_not_unique"],
                    ["The intended post scope exceeds bounded inspection limits.", "scope_inspection_limit"],
                    ["The intended post scope lacks exact owner permalink evidence.", "scope_owner_missing"],
                    ["The intended post scope has conflicting owner permalink evidence.", "scope_owner_conflict"],
                    ["The intended post scope lacks an independent owner header boundary.", "scope_owner_header"],
                    ["Cannot identify exactly one intended post scope from owner permalink evidence.", "scope_not_unique"],
                    ["The intended post scope contains an unrelated post article.", "scope_foreign_article"],
                    ["The intended post scope contains another post permalink.", "scope_foreign_post"],
                    ["The intended post scope has conflicting owner header evidence.", "scope_owner_conflict"]
                ]);
                const diagnostic = {stage, reason:reasons.get(active?.reason) || "unclassified"};
                if (active?.scopeKind === "split_media_pane") diagnostic.scope = "split_media_pane";
                if (Array.isArray(active?.media)) diagnostic.mediaCount = Math.min(10000, active.media.length);
                const scroll = window.scrollY, viewport = window.innerHeight;
                if (typeof scroll === "number" && Number.isFinite(scroll)) {
                    diagnostic.scrollY = Math.round(Math.max(-1e9, Math.min(1e9, scroll)));
                }
                if (typeof viewport === "number" && Number.isFinite(viewport) && viewport >= 0) {
                    diagnostic.viewportHeight = Math.round(Math.min(1e9, viewport));
                }
                value.diagnostic = diagnostic;
            } catch (_) {
                // Optional diagnostics cannot change the existing refusal.
            }
            return value;
        }
        const route = postRoute(location.href);
        if (!route || route.shortcode !== expectedShortcode) return {kind:'wrong_page'};
        const blocked = blockingSurface(route.url);
        if (blocked) {
            return unavailable("blocking_surface", blocked);
        }
        // The strict summary establishes the original author. The guarded
        // profile-link path must independently verify the selected coauthor.
        const needsGuardedProfile = worklistPreflight && route.owner === null ? candidate => {
            const author = candidate.authorProof;
            return candidate.scope && !candidate.reason && candidate.scopeKind === "split_media_pane" &&
                candidate.owner && candidate.owner !== expectedOwner && !candidate.association &&
                author?.action && author.attribution && author.publication;
        } : null;
        const active = observePost(route, null, allowCoauthors === true ? expectedOwner : null,
            allowCoauthors === true ? association : null, expectedOwner);
        if (!active.scope || active.reason) {
            if (needsGuardedProfile && active.reason === mediaNotReadyReason &&
                needsGuardedProfile(activePost(route, null, null, null, false, expectedOwner))) {
                return {kind:'loading', reason:'missing_post_owner'};
            }
            return unavailable("active_scope", active);
        }
        const records = active.media;
        if (records.length !== 1) return unavailable("media_cardinality", active);
        if (!active.owner) {
            return {kind:'loading', reason:'missing_post_owner'};
        }
        if (active.owner !== expectedOwner) {
            if (needsGuardedProfile?.(active)) {
                return {kind:'loading', reason:'missing_post_owner'};
            }
            return {kind:'wrong_owner', owner:active.owner};
        }
        const current = records[0];
        const kind = current.candidate.kind === 'image' ? 'photo' : 'video';
        const next = nextControlCandidates(active.scope, current);
        if (next.capped || next.controls.length > 1) return {kind:'loading', reason:'ambiguous_controls'};
        if (next.controls.length === 1 && !actionableNextControl(next.controls[0])) {
            return {kind:'loading', reason:'carousel_control_not_visible'};
        }
        const controls = next.controls;
        function token(raw) {
            if (typeof raw !== 'string' || !raw) return '';
            try {
                const parsed = new URL(raw, location.href);
                if (parsed.protocol === 'https:') return parsed.pathname || '';
                if (parsed.protocol === 'blob:') return 'blob:' + raw.split('#')[0].split('?')[0].slice(5);
            } catch (_) {}
            return '';
        }
        // The selected image's actual currentSrc is the only download source.
        const source = current.element.currentSrc || '';
        const strong = [], fallback = [];
        // Video blob URLs are renewable playback handles, not durable source
        // identity. A shared poster may corroborate them; conflicting HTTPS
        // sources remain strong. Photo identity is unchanged.
        const addSource = raw => {
            const value = token(raw);
            (kind === 'video' && value.startsWith('blob:') ? fallback : strong).push(value);
        };
        addSource(source);
        if (kind === 'video') {
            addSource(current.element.src);
            for (const child of current.element.querySelectorAll('source')) addSource(child.src);
            fallback.push(token(current.element.poster));
        }
        const unique = values => Array.from(new Set(values.filter(Boolean))).sort();
        const signature = {v:2, kind, strong:unique(strong), fallback:unique(fallback)};
        if (!signature.strong.length && !signature.fallback.length) {
            return {kind:'loading', reason:'missing_media_identity'};
        }
        if (kind === 'photo' && !source) return {kind:'loading', reason:'missing_photo_url'};
        let imageProvenance = null;
        if (proof && kind === 'photo') {
            // A missing marker does not establish an original photo.
            const player = current.element.closest(videoPlayerSelector);
            imageProvenance = player && belongsToPostScope(player, active.scope) ? 'video_player_cover' : 'unmarked_image';
        }
        return {kind, signature:JSON.stringify(signature), next:controls.length===1,
            nextCount:controls.length, owners:[active.owner],
            ...(proof ? {imageProvenance} : {}),
            ...(kind === 'photo' ? {url:source} : {}), _control:controls[0] || null};
    }

    function transportCarouselProofMedia(shortcode, owner) {
        const {kind, owners, next, nextCount, signature, imageProvenance} =
            transportObservation(shortcode, owner, false, null, false, { proof: true });
        return JSON.stringify({kind, owners, next, nextCount, signature, imageProvenance});
    }

    function transportMedia(shortcode, owner, allowCoauthors = false, association = null, diagnostics = false) {
        return encodeMedia(transportObservation(shortcode, owner, allowCoauthors, association, diagnostics));
    }

    function signedInOwnershipSurface(origin) {
        const controls = document.querySelectorAll('a[href="/direct/inbox/"], a[href="https://www.instagram.com/direct/inbox/"]');
        return controls.length <= 16 && Array.from(controls).some(link => {
            const url = instagramURL(link.href);
            return url?.origin === origin && url.pathname === "/direct/inbox/" &&
                !link.closest('main,article,[role="dialog"]') && visible(link);
        });
    }

    function transportProfileOwnershipHealth(owner) {
        try {
            const url = instagramURL(location.href);
            if (!url || url.origin !== "https://www.instagram.com" || url.pathname !== `/${owner}/`) {
                return "wrong_page";
            }
            const blocked = blockingSurface(url);
            if (blocked) return blocked.kind;
            return document.readyState !== "loading" && signedInOwnershipSurface(url.origin)
                ? "ready" : "unavailable";
        } catch (_) {
            return "unavailable";
        }
    }

    function semanticPostMissingAuthor(article, route) {
        if (article.tagName !== "ARTICLE" || article.closest("[aria-busy='true']")) return null;
        const dialogs = visibleDialogs();
        const dialog = article.closest("[role='dialog']");
        if (!dialogs || (dialog ? dialogs.length !== 1 || dialogs[0] !== dialog : dialogs.length !== 0)) return null;
        if (!dialog) {
            const mains = document.querySelectorAll("main");
            if (mains.length !== 1 || !mains[0].contains(article)) return null;
        }
        const root = dialog || article.closest("main");
        if (!root || !visible(root)) return null;
        const articles = root.querySelectorAll("article");
        if (articles.length !== 1 || articles[0] !== article) return null;

        const headers = article.querySelectorAll("header");
        if (headers.length !== 1 || !rendered(headers[0])) return null;
        const header = headers[0];
        if (header.matches("[aria-busy='true']") || header.querySelectorAll("*").length > 64 ||
            header.querySelector("a[href],button,[role='button'],[role='link'],[aria-busy='true']")) return null;
        const label = (header.innerText || "").trim();
        if (!label || label.length > 120 ||
            /(?:loading|skeleton|placeholder|collaborat|co[- ]?author|\band\b|\bwith\b|외\s*\d|공동|함께|및|불러오는|로딩|불러오기)/i.test(label)) return null;

        const links = article.querySelectorAll("a[href]");
        if (links.length === 0 || links.length > 128) return null;
        const postLinks = Array.from(links).filter(link => postRoute(link.href));
        if (postLinks.length !== 1) return null;
        const permalink = postLinks[0];
        if (permalink.href !== route.url.origin + route.url.pathname ||
            permalink.closest(excludedContainers) ||
            permalink.closest("[role='comment'],[role='listitem'],[aria-busy='true']") ||
            !visible(permalink)) return null;
        const times = permalink.querySelectorAll("time[datetime]");
        if (times.length !== 1) return null;
        const time = times[0];
        const instant = publicationInstant(time.getAttribute("datetime"));
        if (!instant || time.closest("a[href]") !== permalink ||
            time.closest("[aria-busy='true']") || !rendered(time)) return null;

        const media = article.querySelectorAll("img,video");
        if (media.length === 0 || media.length > 32) return null;
        const ready = mediaIn(article, route);
        if (ready.length !== 1) return null;
        const { element, candidate } = ready[0];
        if (element.closest("a[href],[aria-busy='true']") || (candidate.kind === "video" &&
            (element.readyState < 2 || element.videoWidth < 100 || element.videoHeight < 100))) return null;
        // This tuple stays local to the evaluation and grants no media authority.
        return [document, location.href, root, article, header, label, permalink, time, instant, element, element.currentSrc];
    }

    // Closed metadata-only evidence for the managed ownership skip check.
    // This result is never used to admit a photo, click, or association.
    function ownershipSkipObservation(shortcode, owner, profileLink) {
        try {
            const route = postRoute(location.href);
            if (!route || route.owner || route.url.origin !== "https://www.instagram.com" ||
                route.url.pathname !== `/p/${shortcode}/`) return "wrong_page";
            const blocked = blockingSurface(route.url);
            if (blocked) return blocked.kind;
            if (document.readyState === "loading") return "unavailable";
            if (!signedInOwnershipSurface(route.url.origin)) return "unavailable";

            const active = activePost(route, null, profileLink ? owner : null, null, false, owner);
            if (!active.scope || active.reason) return "unavailable";
            if (!active.owner) return semanticPostMissingAuthor(active.scope, route) || "unavailable";
            if (active.owner === owner) return "owned";
            const article = active.scope.tagName === "ARTICLE" ? active.scope : null;
            const metadata = active.authorProof?.card || active.scope;
            if (!originalPublication(metadata, route, active.owner, article)) return "unavailable";
            // A positive foreign-author proof still allows a genuine profile
            // link to establish collaborator evidence in its own visit.
            if (active.authorProof?.action || active.authorProof?.coauthor ||
                collaboratorSummary(active.scope, route, active.owner)) return "possible_collaborator";
            if (article) {
                const headers = article.querySelectorAll("header");
                if (headers.length !== 1 || !rendered(headers[0])) return "unavailable";
                const header = headers[0];
                const label = (header.innerText || "").trim();
                if (label.length > 512) return "unavailable";
                if (/(?:외\s+[1-9][0-9]?\s*명|\band\s+[1-9][0-9]?\s+others?\b)/i.test(label)) {
                    return "possible_collaborator";
                }
                const links = header.querySelectorAll("a[href]");
                if (links.length === 0 || links.length > 16 || Array.from(links).some(link => {
                    if (!rendered(link)) return false;
                    const url = instagramURL(link.href);
                    return url?.origin !== route.url.origin ||
                        ![`/${active.owner}/`, `/${active.owner}`].includes(url.pathname);
                })) return "possible_collaborator";
            }
            return "owner_unverified";
        } catch (_) {
            return "unavailable";
        }
    }

    function transportOwnershipSkipCheck(shortcode, owner, profileLink, stable = false) {
        const first = ownershipSkipObservation(shortcode, owner, profileLink);
        if (typeof first === "string") return first;
        if (stable !== true) return "owner_missing";
        return new Promise(resolve => setTimeout(() => {
            const second = ownershipSkipObservation(shortcode, owner, profileLink);
            resolve(Array.isArray(second) && first.every((value, index) => second[index] === value)
                ? "owner_missing" : "unavailable");
        }, 250));
    }

    // V2 session evidence is UI metadata only. It never broadens the legacy
    // ownership skip or acquisition predicates above.
    const membershipMainSelector = 'main,[role="main"]';
    // Existing absolute protocol ceiling, not a traversal or slide-selection rule.
    const membershipPermalinkSlideLimit = 10000;
    function membershipSessionSurface(origin) {
        const controls = document.querySelectorAll('a[href="/direct/inbox/"], a[href="https://www.instagram.com/direct/inbox/"]');
        if (controls.length > 16) return { refusal:"ambiguous" };
        let refusal = "authentication";
        for (const link of controls) {
            const url = instagramURL(link.href);
            if (url?.origin !== origin || url.pathname !== "/direct/inbox/" ||
                link.closest('article,[role="dialog"]')) continue;
            if (!visible(link)) { refusal = "not_visible"; continue; }
            if (link.closest('[aria-busy="true"]')) { refusal = "busy"; continue; }
            const main = link.closest(membershipMainSelector);
            if (!main) return { link, navigation:null };
            const navigation = link.closest('nav,[role="navigation"]');
            if (!navigation || !main.contains(navigation) || navigation.closest('article,[role="dialog"]')) continue;
            if (!visible(navigation)) { refusal = "not_visible"; continue; }
            const nodes = document.createTreeWalker(navigation, NodeFilter.SHOW_ELEMENT);
            let count = 0, node;
            while ((node = nodes.nextNode()) && ++count <= 64) {
                if (node.matches('[aria-busy="true"]')) { refusal = "busy"; break; }
            }
            if (count > 64) { refusal = "ambiguous"; continue; }
            if (node) continue;
            return { link, navigation };
        }
        return { refusal };
    }

    // Metadata-only classification for an already registered unresolved member.
    // HTTP status is supplied solely by the host's exact fresh-network binding.
    // Neither outcome establishes membership or permits acquisition.
    function transportMembershipCheck(shortcode, owner, responseStatus) {
        const refuse = reason => ({kind:`membership_refusal_${reason}`});
        const observe = () => {
            const route = postRoute(location.href);
            if (!route || route.owner || route.url.origin !== "https://www.instagram.com" ||
                route.url.pathname !== `/p/${shortcode}/`) return refuse("scope_mismatch");
            const blocked = blockingSurface(route.url);
            if (blocked) return {kind:blocked.kind};
            if (document.readyState === "loading") return refuse("busy");
            const session = membershipSessionSurface(route.url.origin);
            if (session.refusal) return refuse(session.refusal);
            const candidates = document.querySelectorAll(membershipMainSelector);
            if (candidates.length > 16) return refuse("ambiguous");
            const mains = Array.from(candidates).filter(rendered);
            if (mains.length !== 1) return refuse(mains.length ? "ambiguous" : candidates.length ? "not_visible" : "missing_main");
            const main = mains[0];
            if (!visible(main)) return refuse("not_visible");
            if (main.closest('[aria-busy="true"]')) return refuse("busy");

            // Inspect a finite metadata surface, without reading media sources,
            // author identities, comments outside this main, or acquisition state.
            const walker = document.createTreeWalker(main, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
            const words = [], permalinks = [], timestampPermalinks = [], headings = main.matches('h1,h2,[role="heading"],[role="alert"],[role="status"]') ? [main] : [];
            const koreanHomeActions = [];
            let count = 0, length = 0, times = 0, articles = 0, node;
            const excluded = 'nav,[role="navigation"],script,style,noscript,[aria-busy="true"]';
            while ((node = walker.nextNode())) {
                if (++count > 4096) return refuse("ambiguous");
                const element = node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement;
                if (!element || element.closest(excluded) || !rendered(element)) continue;
                if (node.nodeType === Node.TEXT_NODE) {
                    const value = node.nodeValue || "";
                    if (value.length > 16384 || (length += value.length) > 16384) return refuse("ambiguous");
                    words.push(value);
                    continue;
                }
                if (node.tagName === "ARTICLE") articles++;
                if (node.tagName === "TIME" && publicationInstant(node.getAttribute("datetime"))) {
                    times++;
                    const anchor = node.closest("a[href]"), target = anchor && postRoute(anchor.href);
                    const href = anchor?.getAttribute("href") || "";
                    const query = href.includes("?") ? href.slice(href.indexOf("?")) : "";
                    // Only a rendered timestamp permalink may carry the one
                    // canonical carousel query. Generic queried links stay out.
                    if (target && target.url.origin === route.url.origin && target.shortcode === shortcode &&
                        !target.url.hash && /^\?img_index=[1-9][0-9]*$/.test(query) &&
                        Number(query.slice("?img_index=".length)) <= membershipPermalinkSlideLimit &&
                        !/[\u0000-\u0020\u007f]/.test(href) && main.contains(anchor) && rendered(anchor) &&
                        !node.closest(`${excludedContainers},[role="comment"],[role="listitem"],[role="dialog"],[aria-busy="true"]`) &&
                        !timestampPermalinks.some(entry => entry.element === anchor)) {
                        if (timestampPermalinks.length >= 128) return refuse("ambiguous");
                        timestampPermalinks.push({element:anchor, target, time:node, href, datetime:node.getAttribute("datetime")});
                    }
                }
                if (node.matches('h1,h2,[role="heading"],[role="alert"],[role="status"]')) headings.push(node);
                if (node.tagName === "A" && node.hasAttribute("href")) {
                    if (/^Instagram으로 돌아가기\.?$/.test((node.innerText || "").trim()) &&
                        instagramURL(node.href)?.href === route.url.origin + "/" && visible(node))
                        koreanHomeActions.push(node);
                    const target = postRoute(node.href);
                    if (target && target.url.origin === route.url.origin && !target.url.search && !target.url.hash) {
                        if (permalinks.length >= 128) return refuse("ambiguous");
                        permalinks.push({element:node, target});
                    }
                }
            }
            const metadata = words.join(" ").replace(/\s+/g," ").trim();
            if (!metadata || (!times && (metadata.length < 8 || !/[\p{L}\p{N}]/u.test(metadata)))) return refuse("missing_metadata");
            let marker = null, markerURL = "", markerTime = null, markerHref = "", markerDatetime = "", ogNode = null, ogURL = "";
            if (![200,404,410].includes(responseStatus)) return refuse("scope_mismatch");
            let kind = "membership_unverified";
            if ([404,410].includes(responseStatus)) {
                if (articles) return refuse("ambiguous");
                if (main.querySelector('[aria-busy="true"]')) return refuse("busy");
                kind = "membership_unavailable";
            } else {
                // A rendered status shell is not substantive post metadata,
                // even if Instagram wraps that shell in ARTICLE. Match only
                // explicit complete UI labels, never an incidental caption phrase.
                const loading = /^(?:loading(?:\s+(?:posts?|content|page))?\s*(?:\.{1,3}|…)?|(?:게시물(?:을)?\s*)?불러오는\s*중(?:입니다)?\s*(?:\.{1,3}|…)?|로딩(?:\s*중)?\s*(?:\.{1,3}|…)?)$/i;
                const error = /^(?:something went wrong[.!…]*|(?:could not|couldn't|unable to|failed to) load(?: (?:this )?(?:post|content|page))?[.!…]*|an? error occurred[.!…]*|문제가 발생했습니다[.!…]*|일시적인 오류가 발생했습니다[.!…]*)$/i;
                const surfaces = headings.filter(visible).map(heading => (heading.innerText || "").replace(/\s+/g," ").trim());
                if (loading.test(metadata) || surfaces.some(value => loading.test(value))) return refuse("busy");
                if (error.test(metadata) || surfaces.some(value => error.test(value))) return refuse("generic_error_surface");
                // A positive, explicit error surface is distinct from absent or
                // unreadable media. Ordinary captions cannot establish this.
                const unavailable = /^(?:sorry,? this page (?:(?:isn't|is not) available|is unavailable)\.?|this page (?:isn't|is not) available\.?|죄송합니다\.?\s*(?:이\s*)?페이지를 사용할 수 없습니다\.?|페이지를 사용할 수 없습니다\.?)$/i;
                const errorHeadings = headings.filter(heading => visible(heading) && unavailable.test((heading.innerText || "").replace(/\s+/g," ").trim()));
                const koreanUnavailable = koreanHomeActions.length === 1 &&
                    /^죄송합니다\s*\.\s*페이지를 사용할 수 없습니다\s*\.\s*클릭하신 링크가 잘못되었거나 페이지가 삭제되었습니다\s*\.\s*Instagram으로 돌아가기\s*\.?$/.test(metadata);
                if (!articles && (errorHeadings.length === 1 || koreanUnavailable) &&
                    !times && !permalinks.length && !timestampPermalinks.length &&
                    !main.querySelector('img,video,[aria-busy="true"]') && metadata.length <= 1024) {
                    kind = "membership_unavailable";
                    if (koreanUnavailable) {
                        marker = koreanHomeActions[0];
                        markerURL = marker.href;
                    }
                } else if (unavailable.test(metadata)) {
                    return refuse("generic_error_surface");
                }
            }
            if (kind === "membership_unverified") {
                const canonical = document.head?.querySelectorAll('link[rel~="canonical"]') || [];
                const openGraph = document.head?.querySelectorAll('meta[property="og:url"]') || [];
                if (canonical.length > 1 || openGraph.length > 1) return refuse("ambiguous");
                if (openGraph.length === 1) {
                    ogNode = openGraph[0];
                    const ogValue = ogNode.getAttribute("content") || "";
                    if (!ogValue || ogValue.length > 2048 || ogValue.trim() !== ogValue ||
                        !/^https:\/\//i.test(ogValue) || /[\u0000-\u0020\u007f?#]/.test(ogValue)) return refuse("scope_mismatch");
                    const target = postRoute(ogValue);
                    if (!target || target.shortcode !== shortcode || target.url.origin !== route.url.origin ||
                        target.url.search || target.url.hash) return refuse("scope_mismatch");
                    ogURL = target.url.href;
                }
                if (canonical.length === 1) {
                    const target = postRoute(canonical[0].href);
                    if (!target || target.shortcode !== shortcode || target.url.origin !== route.url.origin ||
                        target.url.search || target.url.hash) return refuse("scope_mismatch");
                    marker = canonical[0]; markerURL = target.url.href;
                } else {
                    if (permalinks.some(entry => entry.target.shortcode !== shortcode)) return refuse("ambiguous");
                    const exact = permalinks.filter(entry => entry.target.shortcode === shortcode);
                    const selected = exact[0] || timestampPermalinks[0];
                    if (selected) {
                        marker = selected.element;
                        markerURL = selected.time ? cleanURL(selected.target.url) : selected.target.url.href;
                        markerTime = selected.time || null;
                        markerHref = selected.href || "";
                        markerDatetime = selected.datetime || "";
                    } else if (ogNode) {
                        marker = ogNode; markerURL = ogURL;
                    } else return refuse("missing_exact_marker");
                }
            }
            return {kind, document, main, marker, markerURL, markerTime, markerHref, markerDatetime, metadata, ogNode, ogURL, sessionLink:session.link, sessionNavigation:session.navigation};
        };
        try {
            const first = observe();
            if (!["membership_unverified","membership_unavailable"].includes(first.kind)) return first.kind;
            return new Promise(resolve => setTimeout(() => {
                try {
                    const second = observe();
                    if (["login","challenge","restricted"].includes(second.kind)) { resolve(second.kind); return; }
                    resolve(second.kind === first.kind && second.document === first.document && second.main === first.main &&
                        second.marker === first.marker && second.markerURL === first.markerURL && second.metadata === first.metadata &&
                        second.markerTime === first.markerTime && second.markerHref === first.markerHref && second.markerDatetime === first.markerDatetime &&
                        second.ogNode === first.ogNode && second.ogURL === first.ogURL &&
                        second.sessionLink === first.sessionLink && second.sessionNavigation === first.sessionNavigation
                        ? first.kind : "membership_refusal_context_changed");
                } catch (_) { resolve("membership_refusal_context_changed"); }
            }, 250));
        } catch (_) { return "membership_refusal_context_changed"; }
    }

    function transportWorklistMedia(shortcode, owner) {
        return encodeMedia(transportObservation(shortcode, owner, false, null, true, { worklistPreflight: true }));
    }

    function encodeMedia(value) {
        // Preserve an owner mismatch so the engine's strict owner boundary
        // stops the command rather than treating it as a readiness deferral.
        if (value.kind === 'wrong_owner') {
            return JSON.stringify({kind:'photo', signature:'invalid-owner', next:false,
                nextCount:0, owners:[value.owner], url:'about:blank'});
        }
        delete value._control;
        return JSON.stringify(value);
    }

    function revealNextControl(route, owner, active, media, allowCoauthors, association) {
        const scope = active.scope, candidates = nextControlCandidates(scope, media);
        if (candidates.capped || candidates.controls.length > 1) return "ambiguous";
        if (!candidates.controls.length) return "missing";
        const control = candidates.controls[0];
        if (control.disabled || control.getAttribute("aria-disabled") === "true") return "not_visible";
        if (actionableNextControl(control)) return "missing";
        const rect = control.getBoundingClientRect();
        if (rect.left + rect.width / 2 <= 0 || rect.left + rect.width / 2 >= innerWidth) return "not_visible";
        const offscreen = rect.bottom <= 0 || rect.top >= innerHeight;
        const splitOffscreen = offscreen && active.scopeKind === "split_media_pane";
        const occlusion = offscreen ? null : nextControlOcclusion(control, active.authorProof?.card);
        const obstruction = occlusion?.fixed;
        let edgeDelta = null;
        if (!offscreen) {
            if (active.scopeKind !== "split_media_pane" || !obstruction?.eligible || occlusion.fixedCount !== 1) return "not_visible";
            const clip = clippedMediaRect(control).clipped, point = occlusion.point;
            if (!(point.x > clip.left && point.x < clip.right && point.y > clip.top && point.y < clip.bottom)) return "not_visible";
            edgeDelta = point.y - obstruction.rect.top + 2;
            if (Math.abs(edgeDelta) < 1 || Math.abs(edgeDelta) > 164 || !authorProofSurvivesScroll(active, edgeDelta)) return "not_visible";
        }
        const originalDocument = document, originalRoute = location.href, element = media.element;
        const scrollX = window.scrollX, scrollY = window.scrollY, scrolling = document.scrollingElement;
        if (!scrolling || ![scrollX, scrollY, innerWidth, innerHeight, scrolling.scrollWidth, scrolling.scrollHeight]
            .every(value => Number.isFinite(value) && value >= 0 && value <= 1e12) || innerWidth < 100 || innerHeight < 100) return "not_visible";
        const identity = () => {
            const sources = element.querySelectorAll("source");
            if (sources.length > 32) return null;
            return JSON.stringify([element.currentSrc || "", element.src || "", element.poster || "",
                Array.from(sources, source => source.src || "")]);
        };
        const originalIdentity = identity();
        if (originalIdentity === null) return "ambiguous";
        const maxY = Math.max(0, scrolling.scrollHeight - innerHeight);
        const desired = scrollY + (edgeDelta ?? (rect.top + rect.height / 2 - innerHeight / 2));
        // A split card's author proof must survive this reveal. Generic
        // centering can discard it and consequently prevent guarded rollback.
        const target = splitOffscreen ? splitPaneRevealTarget(active, control, 16, scrollY, maxY)
            : Math.max(0, Math.min(maxY, desired));
        if (target === null) return "not_visible";
        if (obstruction && (Math.abs(target - desired) > 0.5 ||
            (active.authorProof?.summaryTextBounds && target !== desired &&
                !authorProofSurvivesScroll(active, target - scrollY)))) return "not_visible";
        const stillOwned = () => {
            if (document !== originalDocument || location.href !== originalRoute || !scope.isConnected || blockingSurface(route.url)) return false;
            const current = activePost(route, null, allowCoauthors === true ? owner : null,
                allowCoauthors === true ? association : null, true, owner);
            return !current.reason && current.scope === scope && current.owner === owner &&
                (!(obstruction || splitOffscreen) || sameSplitAuthorProof(active, current));
        };
        const sameFixedSurface = () => {
            if (!obstruction) return true;
            // Re-sample the original blocked point: unchanged bounds alone do
            // not preserve navigation semantics or modal/card containment.
            const fresh = nextControlOcclusion(control, active.authorProof.card, occlusion.point);
            if (fresh.fixedCount !== 1 || !fresh.fixed?.eligible || fresh.fixed.element !== obstruction.element ||
                fresh.fixed.navigation !== obstruction.navigation) return false;
            const current = fresh.fixed.rect;
            return ["left", "top", "right", "bottom", "width", "height"].every(key => Math.abs(current[key] - obstruction.rect[key]) <= 1);
        };
        let outcome = "not_visible";
        try {
            window.scrollTo({ left: scrollX, top: target, behavior: "instant" });
            if (stillOwned() && sameFixedSurface() && Math.abs(window.scrollX - scrollX) <= 1 &&
                (!(obstruction || splitOffscreen) || Math.abs(window.scrollY - target) <= 1) && identity() === originalIdentity) {
                const fresh = observePost(route, null, allowCoauthors === true ? owner : null,
                    allowCoauthors === true ? association : null, owner);
                if (!fresh.reason && fresh.scope === scope && fresh.owner === owner && fresh.media?.length === 1 &&
                    fresh.media[0].element === element && fresh.media[0].candidate.kind === media.candidate.kind &&
                    fresh.media[0].candidate.source === media.candidate.source) {
                    const next = nextControlCandidates(scope, fresh.media[0]);
                    if (!next.capped && next.controls.length === 1 && next.controls[0] === control && actionableNextControl(control)) {
                        outcome = "revealed";
                    }
                }
            }
        } finally {
            if (outcome !== "revealed" && stillOwned() && (Math.abs(window.scrollX - scrollX) > 1 || Math.abs(window.scrollY - scrollY) > 1)) {
                window.scrollTo({ left: scrollX, top: scrollY, behavior: "instant" });
            }
        }
        return outcome;
    }

    function splitPaneRevealTarget(active, element, minimumExposure, scrollY, maxScroll) {
        if (active.scopeKind !== "split_media_pane") return null;
        const viewport = Math.min(innerHeight, document.documentElement.clientHeight || innerHeight);
        const { clipped } = clippedMediaRect(element, false);
        if (![viewport, clipped.top, clipped.bottom, clipped.width, clipped.height].every(Number.isFinite) ||
            viewport < minimumExposure || clipped.width < minimumExposure || clipped.height < minimumExposure) return null;
        // Reveal only the smallest usable vertical strip. Centering a tall
        // medium/control can unnecessarily scroll the independent author proof away.
        let delta;
        if (clipped.top >= viewport) delta = Math.ceil(clipped.top - viewport + minimumExposure);
        else if (clipped.bottom <= 0) delta = Math.floor(clipped.bottom - minimumExposure);
        else return null;
        const desired = scrollY + delta, target = Math.max(0, Math.min(maxScroll, desired));
        if (Math.abs(target - desired) > 0.5 || Math.abs(target - scrollY) < 1 ||
            !authorProofSurvivesScroll(active, target - scrollY)) return null;
        return target;
    }

    function revealPhoto(route, owner, active, allowCoauthors, association) {
        const scope = active.scope;
        const split = active.scopeKind === "split_media_pane";
        const viewportHeight = split ? Math.min(innerHeight, document.documentElement.clientHeight || innerHeight) : innerHeight;
        const retainedAssociation = association || active.association || null;
        const currentMedia = () => {
            const elements = scope.querySelectorAll("img, video");
            if (elements.length > 100) return null;
            return Array.from(elements).filter(element => {
                if (!rendered(element) || (split ? !belongsToPostScope(element, scope) : element.closest("article") !== scope) || mediaReadiness(element, route) ||
                    (element.tagName === "IMG" && element.closest(videoPlayerSelector))) return false;
                // Only viewport Y may be repaired by a document scroll. Keep
                // horizontal carousel clipping and every nested clip in force.
                const { original, clipped } = clippedMediaRect(element, false);
                const x = original.left + original.width / 2;
                return [original.left, original.top, original.right, original.bottom, original.width, original.height]
                    .every(value => Number.isFinite(value) && Math.abs(value) <= 1e12) &&
                    x > 0 && x < innerWidth && clipped.width >= 100 && clipped.height >= 100;
            });
        };
        const candidates = currentMedia();
        if (!candidates || candidates.length > 1) return "ambiguous";
        if (!candidates.length || candidates[0].tagName !== "IMG") return "missing";
        const element = candidates[0], rect = element.getBoundingClientRect();
        if (!(rect.bottom <= 0 || rect.top >= viewportHeight)) return "not_visible";
        const originalDocument = document, originalRoute = location.href;
        const scrollX = window.scrollX, scrollY = window.scrollY, scrolling = document.scrollingElement;
        if (!scrolling || ![scrollX, scrollY, innerWidth, innerHeight, scrolling.scrollWidth, scrolling.scrollHeight]
            .every(value => Number.isFinite(value) && value >= 0 && value <= 1e12) || innerWidth < 100 || innerHeight < 100) return "not_visible";
        const source = element.currentSrc, width = element.naturalWidth, height = element.naturalHeight;
        const identity = () => JSON.stringify([element.currentSrc, element.src, element.srcset, element.sizes]);
        const originalIdentity = split ? identity() : null;
        const maxY = Math.max(0, scrolling.scrollHeight - viewportHeight);
        const target = split ? splitPaneRevealTarget(active, element, 100, scrollY, maxY)
            : Math.max(0, Math.min(maxY, scrollY + rect.top + rect.height / 2 - innerHeight / 2));
        if (target === null) return "not_visible";
        const stillOwned = () => {
            if (document !== originalDocument || location.href !== originalRoute || !scope.isConnected || blockingSurface(route.url)) return false;
            const current = activePost(route, null, allowCoauthors === true ? owner : null,
                allowCoauthors === true ? retainedAssociation : null, !split, owner);
            return !current.reason && current.scope === scope && current.owner === owner &&
                current.coauthored === active.coauthored && (!split || sameSplitAuthorProof(active, current));
        };
        let outcome = "not_visible";
        try {
            window.scrollTo({ left: scrollX, top: target, behavior: "instant" });
            if (stillOwned() && Math.abs(window.scrollX - scrollX) <= 1 && Math.abs(window.scrollY - scrollY) > 1 &&
                (!split || (Math.abs(window.scrollY - target) <= 1 && identity() === originalIdentity)) &&
                element.currentSrc === source && element.naturalWidth === width && element.naturalHeight === height) {
                const current = currentMedia();
                const fresh = observePost(route, null, allowCoauthors === true ? owner : null,
                    allowCoauthors === true ? retainedAssociation : null, owner);
                if (current?.length === 1 && current[0] === element && !fresh.reason && fresh.scope === scope &&
                    fresh.owner === owner && fresh.coauthored === active.coauthored &&
                    (!split || sameSplitAuthorProof(active, fresh)) &&
                    fresh.media?.length === 1 && fresh.media[0].element === element &&
                    fresh.media[0].candidate.kind === "image" && fresh.media[0].candidate.source === source) {
                    outcome = "photo_revealed";
                }
            }
        } finally {
            if (outcome !== "photo_revealed" && stillOwned() &&
                (Math.abs(window.scrollX - scrollX) > 1 || Math.abs(window.scrollY - scrollY) > 1)) {
                window.scrollTo({ left: scrollX, top: scrollY, behavior: "instant" });
            }
        }
        return outcome;
    }

    function transportPrepareMedia(shortcode, owner, allowCoauthors = false, association = null) {
        const route = postRoute(location.href);
        if (!route || route.shortcode !== shortcode) return "wrong_page";
        if (blockingSurface(route.url)) return "missing";
        const active = activePost(route, null, allowCoauthors === true ? owner : null,
            allowCoauthors === true ? association : null, false, owner);
        if (!active.scope || active.reason || !active.owner) return "missing";
        if (active.owner !== owner) return "wrong_owner";
        const scope = active.scope, admitted = active.media || mediaIn(scope, route);
        if (admitted.length > 1) return "ambiguous";
        if (admitted.length === 1) return revealNextControl(route, owner, active, admitted[0], allowCoauthors, association);
        // A generic metadata ancestor may include comment attachments. Only a
        // separately proven split media pane grants new articleless preparation.
        if (scope.tagName !== "ARTICLE" && active.scopeKind !== "split_media_pane") return "missing";
        if (scope.tagName === "ARTICLE") {
            const initialHeader = profileOwner(scope, true);
            if (initialHeader.ambiguous && !active.coauthored) return "ambiguous";
            // Semantic ownership survives genuine scrolling; media and controls
            // still require their separate exposure and hit-test guards.
            if (active.coauthored ? !rendered(scope.querySelector("header")) : initialHeader.owner !== owner) return "missing";
        }
        const photo = revealPhoto(route, owner, active, allowCoauthors, association);
        if (photo !== "missing") return photo;
        const videoCandidates = () => {
            const videos = scope.querySelectorAll("video");
            if (videos.length > 100) return null;
            return Array.from(videos).filter(video => {
                if (!rendered(video) || !belongsToPostScope(video, scope) || video.closest(excludedContainers) ||
                    video.closest("a[href]") || wrongMediaLink(video, route)) return false;
                const { original, clipped } = clippedMediaRect(video);
                return original.width >= 100 && original.height >= 100 && clipped.width >= 100 && clipped.height >= 100;
            });
        };
        const candidates = videoCandidates();
        if (!candidates) return "ambiguous";
        if (candidates.length !== 1) return candidates.length ? "ambiguous" : "missing";
        const video = candidates[0];
        const playCandidates = () => {
            const labelled = scope.querySelectorAll("button[aria-label], div[aria-label], [role='button'][aria-label]");
            if (labelled.length > 256) return null;
            return Array.from(labelled).filter(control => {
                const label = control.getAttribute("aria-label") || "";
                return label.length <= 40 && /^(?:play(?:\s*video)?|재생|동영상\s*재생)$/i.test(label.trim()) &&
                    rendered(control) && belongsToPostScope(control, scope) && !control.closest(excludedContainers) &&
                    !control.closest("a[href]") && !control.disabled && control.getAttribute("aria-disabled") !== "true" &&
                    getComputedStyle(control).cursor === "pointer" && typeof control.click === "function";
            });
        };
        const controls = playCandidates();
        if (!controls) return "ambiguous";
        if (controls.length !== 1) return controls.length ? "ambiguous" : "missing";
        const control = controls[0];
        const associated = () => {
            const bounds = video.getBoundingClientRect(), button = control.getBoundingClientRect();
            const group = control.closest("[role='group']"), groupBounds = group?.getBoundingClientRect();
            return group && belongsToPostScope(group, scope) &&
                group.getAttribute("aria-label") === "Video player" && groupBounds &&
                ["left", "top", "right", "bottom"].every(key => Math.abs(groupBounds[key] - bounds[key]) <= 4) &&
                button.width >= 16 && button.height >= 16 && button.width <= 192 && button.height <= 192 &&
                button.left >= bounds.left - 2 && button.right <= bounds.right + 2 &&
                button.top >= bounds.top - 2 && button.bottom <= bounds.bottom + 2 &&
                Math.abs(button.left + button.width / 2 - bounds.left - bounds.width / 2) <= bounds.width / 4 &&
                Math.abs(button.top + button.height / 2 - bounds.top - bounds.height / 2) <= bounds.height / 4;
        };
        if (!associated()) return "missing";
        const split = active.scopeKind === "split_media_pane";
        const viewportWidth = split ? Math.min(innerWidth, document.documentElement.clientWidth || innerWidth) : innerWidth;
        const viewportHeight = split ? Math.min(innerHeight, document.documentElement.clientHeight || innerHeight) : innerHeight;
        // A split-pane reveal must keep its independent metadata visible. An
        // on-screen covered target is not permission to scroll an arbitrary cover.
        const controlRect = control.getBoundingClientRect();
        const revealSplitPlay = split && !visiblePoint(control, viewportWidth, viewportHeight);
        if (revealSplitPlay && !(controlRect.bottom <= 0 || controlRect.top >= viewportHeight)) return "not_visible";
        const originalDocument = document, originalRoute = location.href;
        const scrollX = window.scrollX, scrollY = window.scrollY, scrolling = document.scrollingElement;
        if (!scrolling || ![scrollX, scrollY, innerWidth, innerHeight, scrolling.scrollWidth, scrolling.scrollHeight]
            .every(value => Number.isFinite(value) && value >= 0 && value <= 1e12) || innerWidth < 100 || innerHeight < 100) return "not_visible";
        const maxY = Math.max(0, scrolling.scrollHeight - viewportHeight);
        const source = video.src, poster = video.poster;
        const identity = () => {
            const sources = video.querySelectorAll("source");
            if (sources.length > 32) return null;
            return JSON.stringify([video.currentSrc || "", video.src || "", video.poster || "",
                Array.from(sources, source => source.src || "")]);
        };
        const originalIdentity = split ? identity() : null;
        if (split && originalIdentity === null) return "ambiguous";
        const splitTarget = revealSplitPlay ? splitPaneRevealTarget(active, control, 16, scrollY, maxY) : scrollY;
        if (splitTarget === null) return "not_visible";
        const stillOwned = () => {
            if (document !== originalDocument || location.href !== originalRoute || !scope.isConnected) return false;
            if (blockingSurface(route.url)) return false;
            const current = activePost(route, null, allowCoauthors === true ? owner : null,
                allowCoauthors === true ? association : null, false, owner);
            return !current.reason && current.scope === scope && current.owner === owner &&
                current.scopeKind === active.scopeKind && (!split || sameSplitAuthorProof(active, current));
        };
        const splitCandidatesUnchanged = () => {
            if (!split) return true;
            const videos = videoCandidates(), controls = playCandidates();
            const clipped = clippedMediaRect(control).clipped;
            return videos?.length === 1 && videos[0] === video && controls?.length === 1 && controls[0] === control &&
                Math.min(viewportWidth, clipped.right) - Math.max(0, clipped.left) >= 16 &&
                Math.min(viewportHeight, clipped.bottom) - Math.max(0, clipped.top) >= 16 && identity() === originalIdentity;
        };
        let outcome = "not_visible";
        try {
            const rect = control.getBoundingClientRect();
            const target = scope.tagName === "ARTICLE"
                ? Math.max(0, Math.min(maxY, scrollY + rect.top + rect.height / 2 - innerHeight / 2)) : splitTarget;
            if (Math.abs(target - scrollY) > 1) window.scrollTo({ left: scrollX, top: target, behavior: "instant" });
            if (stillOwned() && Math.abs(window.scrollX - scrollX) <= 1 &&
                (!split || Math.abs(window.scrollY - target) <= 1) && associated() && splitCandidatesUnchanged() &&
                rendered(video) && belongsToPostScope(video, scope) && video.src === source && video.poster === poster &&
                rendered(control) && !control.disabled && control.getAttribute("aria-disabled") !== "true" &&
                !mediaIn(scope, route).length && visiblePoint(control, viewportWidth, viewportHeight)) {
                control.click();
                outcome = "prepared";
            }
        } finally {
            if (outcome !== "prepared" && stillOwned() && (Math.abs(window.scrollX - scrollX) > 1 || Math.abs(window.scrollY - scrollY) > 1)) {
                window.scrollTo({ left: scrollX, top: scrollY, behavior: "instant" });
            }
        }
        return outcome;
    }

    function visibleDialogs() {
        const dialogs = document.querySelectorAll("[role='dialog']");
        return dialogs.length <= 16 ? Array.from(dialogs).filter(visible) : null;
    }

    function collaboratorSummary(article, route, originalOwner, diagnostics = null) {
        const record = code => {
            if (diagnostics) {
                try { diagnostics.scopeSemanticSummaryRefusal = code; } catch (_) { /* Optional snapshot sink. */ }
            }
        };
        const refused = code => { record(code); return null; };
        if (article.tagName !== "ARTICLE") return refused(2);
        if (typeof originalOwner !== "string" || !/^[a-z0-9._]{1,30}$/.test(originalOwner) ||
            reservedProfiles.has(originalOwner)) return refused(3);
        const postDialog = article.closest("[role='dialog']"), dialogs = visibleDialogs();
        if (!postDialog) return refused(4);
        if (!dialogs) return refused(5);
        if (dialogs.length !== 1 || dialogs[0] !== postDialog) return refused(6);
        const headers = article.querySelectorAll("header");
        if (headers.length > 16) return refused(7);
        const renderedHeaders = Array.from(headers).filter(header => belongsToPostScope(header, article) && rendered(header));
        if (renderedHeaders.length !== 1) return refused(8);
        const header = renderedHeaders[0];
        if (header.querySelectorAll("*").length > 128) return refused(9);
        let name = null, action = null, others = 0, hasAttribution = false;
        for (const link of header.querySelectorAll("a[href]")) {
            if (!rendered(link)) continue;
            if (!belongsToPostScope(link, article)) return refused(10);
            if (link.href.length > 2048) return refused(11);
            if (link.closest("[aria-disabled='true'],[disabled]")) return refused(12);
            const url = instagramURL(link.href), label = (link.innerText || "").trim();
            if (!url) return refused(13);
            if (url.origin !== route.url.origin) return refused(14);
            if (label.length > 40) return refused(15);
            const role = link.getAttribute("role");
            if (/^\/(?:explore\/locations|reels\/audio)\/[0-9]{1,24}\/$/.test(url.pathname)) {
                // Attribution is excluded from author, publication and action proof.
                if (hasAttribution) return refused(16);
                if (url.href !== url.origin + url.pathname) return refused(17);
                if (role !== null && role !== "link") return refused(18);
                if (link.querySelector("img,video,time,button,[role='button'],a[href]")) return refused(19);
                hasAttribution = true;
                continue;
            }
            const profile = /^\/([A-Za-z0-9._]{1,30})\/?$/.exec(url.pathname)?.[1]?.toLowerCase();
            if (profile === originalOwner) {
                if (!label && link.querySelector("img") && !link.querySelector("video,time,button,[role='button'],a[href]")) continue;
                if (name) return refused(20);
                if (label.toLowerCase() !== originalOwner) return refused(21);
                if (link.querySelector("img,video,time")) return refused(22);
                if (!visiblePoint(link)) return refused(23);
                name = link;
                continue;
            }
            const count = /^(?:외\s+([1-9][0-9]?)\s*명|and\s+([1-9][0-9]?)\s+others?)$/i.exec(label);
            const target = postRoute(link.href);
            if (action) return refused(24);
            if (!count) return refused(25);
            if (!target) return refused(26);
            if (target.shortcode !== route.shortcode) return refused(27);
            if (target.owner && target.owner.toLowerCase() !== originalOwner) return refused(28);
            if (role !== null && role !== "link") return refused(29);
            if (link.target && link.target !== "_self") return refused(30);
            if (link.hasAttribute("download")) return refused(31);
            if (link.querySelector("img,video,time,button,[role='button'],a[href]")) return refused(32);
            if (!visiblePoint(link)) return refused(33);
            action = link;
            others = Number(count[1] || count[2]);
        }
        if (!name) return refused(34);
        if (!action) return refused(35);
        const anchors = article.querySelectorAll("a[href]");
        if (anchors.length > 512) return refused(36);
        for (const anchor of anchors) {
            if (!belongsToPostScope(anchor, article) || !rendered(anchor)) continue;
            const target = postRoute(anchor.href);
            if (target?.shortcode !== route.shortcode) continue;
            if (target.url.origin !== route.url.origin) return refused(37);
            if (target.owner && target.owner.toLowerCase() !== originalOwner) return refused(38);
        }
        const timeFacts = diagnostics ? {} : null;
        const publishedAt = originalPublication(article, route, originalOwner, article, timeFacts);
        if (publishedAt) {
            record(1);
            return { postDialog, action, others, originalOwner, publishedAt };
        }
        if (!timeFacts) return null;
        const mask = timeFacts.scopeSplitPublicationMask || 0;
        if (mask & 1) return refused(39); // Raw or eligible time cap.
        if (mask & 2) return refused(40); // Invalid publication instant.
        if (mask & 4) return refused(41); // Conflicting timed permalink owner.
        if (timeFacts.scopeSplitPublicationTimes === 0) return refused(42);
        if (mask & 8) {
            if (timeFacts.scopeSplitPublicationPermalinks > 1) return refused(48);
            if (mask & 32) return refused(43); // Excluded container.
            if (mask & 64) return refused(44); // Nested article.
            if (mask & 128) return refused(45); // Unrendered time or link.
            if (mask & 256) return refused(46); // Other post or unlinked time.
            return refused(47); // No original-prefixed permalink.
        }
        if (mask & 16) return refused(timeFacts.scopeSplitPublicationInstants > 1 ? 50 : 49);
        return refused(51);
    }

    function collaboratorPopup(postDialog, diagnostics = null) {
        const refused = code => {
            if (diagnostics) diagnostics.scopeCollaboratorPopupRefusal = code;
            return null;
        };
        const dialogs = visibleDialogs();
        if (!dialogs) return refused(2);
        const others = dialogs.filter(dialog => dialog !== postDialog);
        if (others.length !== 1) return refused(4);
        const popup = others[0];
        if (popup.contains(postDialog) || popup.querySelector("article")) return refused(5);
        if (popup.querySelectorAll("*").length > 512) return refused(6);
        const headings = Array.from(popup.querySelectorAll("h1,h2,h3,h4,h5,h6,[role='heading']"))
            .filter(heading => heading.closest("[role='dialog']") === popup && rendered(heading));
        const title = (headings[0]?.getAttribute("aria-label") || headings[0]?.innerText || "").trim();
        if (headings.length !== 1) return refused(7);
        if (!["Collaborators", "공동 작업자", "공동 작업자 목록"].includes(title)) return refused(8);
        if (diagnostics) diagnostics.scopeCollaboratorPopupRefusal = 1;
        return popup;
    }

    function collaboratorCloseLabel(control) {
        const icons = control.querySelectorAll("svg[aria-label]");
        const label = (control.getAttribute("aria-label") || (control.innerText || "").trim() ||
            (icons.length === 1 ? icons[0].getAttribute("aria-label") : "") || "").trim();
        return ["Close", "Close dialog", "닫기", "대화 상자 닫기"].includes(label);
    }

    function collaboratorClose(popup, diagnostics = null) {
        let refusal = 2;
        const controls = Array.from(popup.querySelectorAll("button,[role='button']")).filter(control => {
            if (control.closest("[role='dialog']") !== popup) return false;
            if (control.closest("[aria-disabled='true'],[disabled],a[href],form") || control.querySelector("button,[role='button'],a[href]")) {
                if (diagnostics && collaboratorCloseLabel(control)) refusal = Math.max(refusal, 3);
                return false;
            }
            if (!visiblePoint(control)) {
                if (diagnostics && collaboratorCloseLabel(control)) refusal = 4;
                return false;
            }
            return collaboratorCloseLabel(control);
        });
        if (diagnostics) diagnostics.scopeCollaboratorCloseRefusal = controls.length === 1 ? 1 : controls.length > 1 ? 5 : refusal;
        return controls.length === 1 ? controls[0] : null;
    }

    function collaboratorParticipantEvidence(popup, route, diagnostics = null) {
        const profiles = new Set(), renderedNames = new Set();
        const hitNames = diagnostics ? new Set() : null;
        const record = code => {
            if (!diagnostics) return;
            diagnostics.scopeCollaboratorParticipantRefusal = code;
            diagnostics.scopeCollaboratorProfiles = Math.min(100, profiles.size);
            diagnostics.scopeCollaboratorRenderedNames = Math.min(100, renderedNames.size);
            diagnostics.scopeCollaboratorHitNames = Math.min(100, hitNames.size);
        };
        const refused = code => { record(code); return null; };
        for (const link of popup.querySelectorAll("a[href]")) {
            if (!rendered(link)) continue;
            if (link.closest("[role='dialog']") !== popup) return refused(2);
            if (link.href.length > 2048) return refused(3);
            if (link.closest("[aria-disabled='true'],[disabled]")) return refused(4);
            const url = instagramURL(link.href);
            const profile = url?.origin === route.url.origin &&
                /^\/([A-Za-z0-9._]{1,30})\/?$/.exec(url.pathname)?.[1]?.toLowerCase();
            if (!profile || reservedProfiles.has(profile)) return refused(5);
            profiles.add(profile);
            const label = link.innerText || "";
            if (label.length <= 30 && label.trim().toLowerCase() === profile) {
                // Participant identity is a read of rendered profile links.
                renderedNames.add(profile);
                if (hitNames && visiblePoint(link)) hitNames.add(profile);
            }
        }
        record(1);
        return { profiles, renderedNames };
    }

    function collaboratorParticipants(popup, route, summary, selectedOwner, diagnostics = null) {
        const evidence = collaboratorParticipantEvidence(popup, route, diagnostics);
        if (!evidence) return false;
        const { profiles, renderedNames } = evidence;
        return profiles.size === summary.others + 1 && profiles.has(summary.originalOwner) &&
            profiles.has(selectedOwner) && renderedNames.size === profiles.size;
    }

    function collaboratorPopupDiagnostics(route, diagnostics) {
        if (route.owner || !["www.instagram.com", "instagram.com"].includes(route.url.hostname)) return;
        try {
            const dialogs = document.querySelectorAll("[role='dialog']");
            if (dialogs.length < 2) return;
            diagnostics.scopeCollaboratorPopupRefusal = 99;
            if (dialogs.length > 16) { diagnostics.scopeCollaboratorPopupRefusal = 2; return; }
            // A hidden retained article identifies only the diagnostic reference.
            // It cannot supply ownership, participant count or action authority.
            let postDialog = null;
            for (const dialog of dialogs) {
                const articles = dialog.querySelectorAll("article");
                if (articles.length > 16) { diagnostics.scopeCollaboratorPopupRefusal = 3; return; }
                for (const article of articles) {
                    if (article.closest("[role='dialog']") !== dialog || article.parentElement.closest("article")) continue;
                    const anchors = article.querySelectorAll("a[href]");
                    if (anchors.length > 512) { diagnostics.scopeCollaboratorPopupRefusal = 3; return; }
                    const exact = Array.from(anchors).some(anchor => {
                        if (!belongsToPostScope(anchor, article) || anchor.href.length > 2048) return false;
                        const target = postRoute(anchor.href);
                        return target?.shortcode === route.shortcode && target.url.origin === route.url.origin;
                    });
                    if (!exact) continue;
                    if (postDialog) { diagnostics.scopeCollaboratorPopupRefusal = 3; return; }
                    postDialog = dialog;
                }
            }
            if (!postDialog) { diagnostics.scopeCollaboratorPopupRefusal = 3; return; }
            const popup = collaboratorPopup(postDialog, diagnostics);
            if (!popup) return;
            diagnostics.scopeCollaboratorCloseRefusal = 99;
            try { collaboratorClose(popup, diagnostics); } catch (_) { /* Optional snapshot observation. */ }
            diagnostics.scopeCollaboratorParticipantRefusal = 99;
            try { collaboratorParticipantEvidence(popup, route, diagnostics); } catch (_) { /* Optional snapshot observation. */ }
        } catch (_) {
            diagnostics.scopeCollaboratorPopupRefusal = 99;
        }
    }

    async function transportResolveCollaborators(shortcode, selectedOwner, diagnose = false, deadlineUnixMs = null) {
        const diagnostics = diagnose === true ? {
            scopeCollaboratorPopupRefusal: 0, scopeCollaboratorCloseRefusal: 0,
            scopeCollaboratorProfiles: 0, scopeCollaboratorRenderedNames: 0, scopeCollaboratorHitNames: 0
        } : diagnose === "managed" ? {scopeCollaboratorPopupRefusal: 0} : null;
        const manualDiagnostics = diagnose === true ? diagnostics : null;
        const began = performance.now();
        const wallStart = Date.now();
        const reply = (result, stage) => {
            if (!diagnostics) return JSON.stringify(result);
            if (diagnose === "managed") {
                return JSON.stringify({...result, diagnostics:{stage, popup:diagnostics.scopeCollaboratorPopupRefusal}});
            }
            const elapsed = performance.now() - began;
            return JSON.stringify({...result, diagnostics:{stage,
                popup:diagnostics.scopeCollaboratorPopupRefusal, close:diagnostics.scopeCollaboratorCloseRefusal,
                profiles:diagnostics.scopeCollaboratorProfiles, renderedNames:diagnostics.scopeCollaboratorRenderedNames,
                hitNames:diagnostics.scopeCollaboratorHitNames,
                elapsedMs:Number.isFinite(elapsed) ? Math.round(Math.max(0, Math.min(10000, elapsed))) : 0}});
        };
        const missing = stage => reply({kind:"missing"}, stage);
        const wrongPage = stage => reply({kind:"wrong_page"}, stage);
        const route = postRoute(location.href);
        if (!route || route.owner || route.shortcode !== shortcode || !/^[A-Za-z0-9_-]{1,64}$/.test(shortcode) ||
            !["www.instagram.com", "instagram.com"].includes(route.url.hostname)) return wrongPage("route_invalid");
        if (typeof selectedOwner !== "string" || !/^[a-z0-9._]{1,30}$/.test(selectedOwner) || reservedProfiles.has(selectedOwner)) return missing("selected_invalid");
        if (deadlineUnixMs === null ? diagnose === "managed" :
            !Number.isSafeInteger(deadlineUnixMs) || deadlineUnixMs <= wallStart || deadlineUnixMs - wallStart > 600000) {
            return missing("preclose_deadline");
        }
        const commandEnd = began + Math.min(6000, deadlineUnixMs === null ? Infinity : deadlineUnixMs - wallStart);
        const remaining = () => Math.min(commandEnd - performance.now(),
            deadlineUnixMs === null ? Infinity : deadlineUnixMs - Date.now());
        const closeReserve = 1350;
        const pause = async (deadline, reserve = 0) => {
            const delay = Math.min(75, deadline - performance.now(), remaining() - reserve);
            if (delay > 0) await new Promise(resolve => setTimeout(resolve, delay));
        };
        const page = document, href = location.href;
        const samePage = () => document === page && location.href === href;
        let failure = "preflight_error";
        const readPopup = postDialog => {
            failure = "popup_read_error";
            if (diagnostics) diagnostics.scopeCollaboratorPopupRefusal = 99;
            if (manualDiagnostics) {
                manualDiagnostics.scopeCollaboratorCloseRefusal = 0;
                manualDiagnostics.scopeCollaboratorProfiles = 0;
                manualDiagnostics.scopeCollaboratorRenderedNames = 0;
                manualDiagnostics.scopeCollaboratorHitNames = 0;
            }
            return collaboratorPopup(postDialog, diagnostics);
        };
        const readClose = popup => {
            failure = "close_read_error";
            if (manualDiagnostics) manualDiagnostics.scopeCollaboratorCloseRefusal = 99;
            return collaboratorClose(popup, manualDiagnostics);
        };
        try {
            if (blockingSurface(route.url)) return missing("preflight_blocked");
            const active = activePost(route, null, null, null, false);
            if (!active.scope || active.reason || !active.owner || active.owner === selectedOwner) return missing("preflight_scope");
            failure = "summary_read_error";
            const summary = collaboratorSummary(active.scope, route, active.owner);
            if (!summary) return missing("summary_refused");
            if (!samePage()) return missing("summary_route_changed");
            if (!visiblePoint(summary.action)) return missing("summary_hit_failed");
            const changedWrapper = () => manualDiagnostics && active.scope.isConnected && summary.postDialog.isConnected &&
                active.scope.closest("[role='dialog']") !== summary.postDialog;
            const openDeadline = performance.now() + 4000;
            failure = "summary_click_error";
            if (remaining() <= closeReserve) return missing("preclose_deadline");
            summary.action.click();
            let opened = null;
            let participantsReady = false;
            for (let poll = 0; poll < 54 && performance.now() < openDeadline && remaining() > closeReserve; poll++) {
                if (!samePage()) return wrongPage("open_route_changed");
                if (!active.scope.isConnected) return missing("open_article_detached");
                if (!summary.postDialog.isConnected) return missing("open_dialog_detached");
                const popup = readPopup(summary.postDialog);
                if (opened && opened !== popup) return missing(changedWrapper() ? "preclose_article_moved" : popup ? "popup_replaced" : "popup_lost");
                if (popup) {
                    opened = popup;
                    if (readClose(popup) && collaboratorParticipants(popup, route, summary, selectedOwner, manualDiagnostics) &&
                        performance.now() < openDeadline && remaining() > closeReserve) {
                        participantsReady = true;
                        break;
                    }
                }
                await pause(openDeadline, closeReserve);
            }
            if (!samePage()) return wrongPage("open_route_changed");
            if (remaining() <= 0) return missing("preclose_deadline");
            if (!opened) return missing(changedWrapper() ? "preclose_article_moved" : "popup_not_recognized");
            if (!active.scope.isConnected) return missing("preclose_article_detached");
            if (!summary.postDialog.isConnected) return missing("preclose_dialog_detached");
            if (active.scope.closest("[role='dialog']") !== summary.postDialog) return missing("preclose_article_moved");
            const popup = readPopup(summary.postDialog);
            if (popup !== opened) return missing(popup ? "preclose_popup_replaced" : "preclose_popup_lost");
            if (blockingSurface(route.url)) return missing("preclose_blocked");
            const close = readClose(opened);
            if (!close) return missing("close_refused");
            const participantsCurrent = collaboratorParticipants(opened, route, summary, selectedOwner, manualDiagnostics);
            const participantProof = participantsReady && participantsCurrent;
            failure = "close_click_error";
            if (remaining() <= 0) return missing("preclose_deadline");
            close.click();

            const closeDeadline = performance.now() + 1200;
            failure = "after_close_read_error";
            for (let poll = 0; poll < 16 && performance.now() < closeDeadline && remaining() > 0; poll++) {
                if (!samePage()) return wrongPage("close_route_changed");
                if (!active.scope.isConnected) return missing("close_article_detached");
                if (!summary.postDialog.isConnected) return missing("close_dialog_detached");
                const dialogs = visibleDialogs();
                if (!dialogs || dialogs.some(dialog => dialog !== summary.postDialog && dialog !== opened)) return missing("after_close_blocked");
                if (!rendered(opened) && dialogs.length === 1 && dialogs[0] === summary.postDialog) {
                    if (!participantProof) return missing("participants_refused");
                    if (blockingSurface(route.url)) return missing("after_close_blocked");
                    const fresh = activePost(route, null, null, null, false);
                    if (fresh.scope !== active.scope || fresh.reason || fresh.owner !== summary.originalOwner) return missing("after_close_scope");
                    const restored = collaboratorSummary(fresh.scope, route, fresh.owner);
                    if (!restored || restored.postDialog !== summary.postDialog || restored.others !== summary.others ||
                        restored.publishedAt !== summary.publishedAt) return missing("after_close_summary");
                    if (remaining() <= 0 || performance.now() >= closeDeadline) return missing("after_close_deadline");
                    return reply({kind:"association", association:{v:1, profile:selectedOwner, shortcode,
                        original_author:summary.originalOwner, published_at_utc:summary.publishedAt}}, "resolved");
                }
                await pause(closeDeadline);
            }
            return missing("after_close_deadline");
        } catch (_) {
            return samePage() ? missing(failure) : wrongPage(failure);
        }
    }

    function transportPublication(shortcode, owner, allowCoauthors = false, association = null) {
        const canonicalOrigin = url => ["www.instagram.com", "instagram.com"].includes(url.hostname);
        const route = postRoute(location.href);
        if (!route || route.shortcode !== shortcode || route.owner || !canonicalOrigin(route.url)) {
            return JSON.stringify({kind:"wrong_page"});
        }
        const loading = reason => JSON.stringify({kind:"loading", reason});
        const wrongOwner = () => JSON.stringify({kind:"wrong_owner"});
        try {
            if (blockingSurface(route.url)) return loading("missing_post_owner");
            const profileLink = allowCoauthors === true;
            const active = activePost(route, null, profileLink ? owner : null, association, false, owner);
            if (active.reason === "The shared-post association is invalid.") return loading("association_invalid");
            if (active.reason === "The post header has conflicting owner evidence.") return loading("owner_conflict");
            if (!active.scope || active.reason || !active.owner) return loading("missing_post_owner");
            if (active.owner !== owner) {
                if (profileLink && association === null && collaboratorSummary(active.scope, route, active.owner)) {
                    return JSON.stringify({kind:"collaborator_summary"});
                }
                return wrongOwner();
            }
            const publication = candidates => JSON.stringify({kind:"publication", candidates, owners:[owner]});
            if (active.coauthored) {
                // Keep the ready scope requirement for profile-link association.
                const proof = active.association || association;
                if (!proof || transportOwner(shortcode, owner, true, active.scope, association) !== "owned") {
                    return loading("missing_post_owner");
                }
                return publication([{source:"permalink_time", timestamp:proof.published_at_utc}]);
            }

            // The split layout binds its timestamp to the card, beside the
            // separately scoped media pane. Neither path scans a global article.
            const scope = active.authorProof?.card || active.scope;
            const anchors = scope.querySelectorAll("a[href]");
            if (anchors.length > 512) return loading("publication_inspection_limit");
            const candidates = [];
            const addTimestamp = (value, source) => {
                const timestamp = value?.trim();
                if (!timestamp) return true;
                if (timestamp.length > 64 || candidates.length >= 16) return false;
                candidates.push({source, timestamp});
                return true;
            };
            for (const anchor of anchors) {
                if (!belongsToPostScope(anchor, scope)) continue;
                const target = postRoute(anchor.href);
                if (!target || target.shortcode !== shortcode || !canonicalOrigin(target.url) ||
                    (target.owner && !/^[A-Za-z0-9._]{1,30}$/.test(target.owner)) || !rendered(anchor)) continue;
                if (target.owner && target.owner.toLowerCase() !== owner) return wrongOwner();
                const times = anchor.querySelectorAll("time[datetime]");
                if (times.length > 16) return loading("publication_inspection_limit");
                for (const time of times) {
                    if (!belongsToPostScope(time, scope) || time.closest("a[href]") !== anchor || !rendered(time)) continue;
                    if (!addTimestamp(time.getAttribute("datetime"), "permalink_time")) {
                        return loading("publication_inspection_limit");
                    }
                }
            }
            // Only fresh direct entry can use global document metadata. A
            // profile-link modal can retain the profile document's head.
            if (!profileLink) {
                const structured = document.head?.querySelectorAll(
                    'meta[property="article:published_time"], meta[name="article:published_time"]') || [];
                if (structured.length > 16) return loading("publication_inspection_limit");
                for (const element of structured) {
                    if (!addTimestamp(element.getAttribute("content"), "structured_meta")) {
                        return loading("publication_inspection_limit");
                    }
                }
            }
            return candidates.length ? publication(candidates) : loading("missing_publication_timestamp");
        } catch (_) {
            return loading("publication_dom_inspection_error");
        }
    }

    function transportOwner(shortcode, owner, allowCoauthors = false, expectedScope = null, association = null) {
        const route = postRoute(location.href);
        if (!route || route.shortcode !== shortcode) return "wrong_page";
        if (allowCoauthors !== true || !expectedScope || blockingSurface(route.url)) return "missing";
        const active = activePost(route, null, owner, association, true, owner);
        if (!active.scope || active.reason || !active.owner) return "missing";
        if (active.owner !== owner) return "wrong_owner";
        return active.coauthored === true && active.scope === expectedScope ? "owned" : "missing";
    }

    function transportAssociation(shortcode, owner, allowCoauthors = false) {
        const route = postRoute(location.href);
        if (!route || route.shortcode !== shortcode) return JSON.stringify({ kind: "wrong_page" });
        if (allowCoauthors !== true || blockingSurface(route.url)) return JSON.stringify({ kind: "missing" });
        const active = activePost(route, null, owner, null, true, owner);
        return JSON.stringify(active.scope && !active.reason && active.owner === owner && active.association
            ? { kind: "association", association: active.association } : { kind: "missing" });
    }

    function transportNext(shortcode, owner, expectedSignature, allowCoauthors = false, association = null) {
        const current = transportObservation(shortcode, owner, allowCoauthors, association);
        if (current.kind === 'wrong_page') return 'wrong_page';
        if (current.kind === 'wrong_owner') return 'wrong_owner';
        if (current.kind === 'loading') return 'missing';
        // All identity and visibility checks share this evaluation with click.
        if (current.signature !== expectedSignature) return 'already_changed';
        if (current.nextCount > 1) return 'ambiguous';
        if (!current._control) return 'missing';
        current._control.click();
        return 'clicked';
    }
    window.InstagramProbe = Object.freeze({ snapshot, openFirstPost, nextSlide, transportMedia, transportProfileOwnershipHealth, transportOwnershipSkipCheck, transportMembershipCheck, transportWorklistMedia, transportCarouselProofMedia, transportPrepareMedia, transportNext, transportOwner, transportAssociation, transportResolveCollaborators, transportPublication });
})();
