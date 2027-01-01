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
        // Snapshot-only counts, never evidence of ownership. Each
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

    // Neutral links beside the names of the authors: 1 audio, 2 location, 3 anything else.
    function attributionKind(link) {
        const href = link.href, url = href.length <= 2048 && instagramURL(href);
        return url && url.origin === location.origin &&
            /^\/reels\/audio\/[0-9]{1,24}\/?$/.test(url.pathname) ? 1 :
            url && url.origin === location.origin &&
            /^\/explore\/locations\/[0-9]{1,24}(?:\/[^/]{1,160})?\/?$/.test(url.pathname) ? 2 : 3;
    }

    function authorLinkHazards(link) {
        const role = link.getAttribute("role");
        return ((role !== null && role !== "link") ||
            link.closest("[aria-disabled='true'],[disabled],button,[role='button'],[contenteditable]") ? 16 : 0) |
            (link.querySelector("img,video,audio,time,article,a[href],button,input,select,textarea,[role='button'],[role='link'],[tabindex],[contenteditable]") ? 32 : 0);
    }

    // Whose a post of several names is: the first name in its header, when the timed permalink of the
    // post names the same one. The names alone prove nothing, nor does a header that is not whole.
    function firstAuthor(article, route) {
        const headers = Array.from(article.querySelectorAll("header")).filter(header =>
            header.closest("article") === article && rendered(header));
        if (headers.length !== 1 || headers[0].querySelectorAll("*").length > 128) return null;
        for (const link of headers[0].querySelectorAll("a[href]")) {
            const url = rendered(link) && instagramURL(link.href), text = (link.innerText || "").trim().toLowerCase();
            const name = url && /^\/([A-Za-z0-9._]{1,30})\/?$/.exec(url.pathname)?.[1].toLowerCase();
            // A picture beside the names may lead to the same profile, and a place is no name.
            if (!name || reservedProfiles.has(name) || !text) continue;
            return text === name && originalPublication(article, route, name) ? name : null;
        }
        return null;
    }

    // What the header of a shared post looks like when its two names prove nothing: fixed words, and
    // no name, address or text of the page. It is only for the log and grants nothing.
    function authorPairShape(article, expectedOwner) {
        const seen = new Set(), say = (word, when = true) => { if (when) seen.add(`pair_${word}`); };
        try {
            const headers = Array.from(article.querySelectorAll("header")).filter(header =>
                header.closest("article") === article && rendered(header));
            if (headers.length !== 1 || headers[0].querySelectorAll("*").length > 512) return [];
            const header = headers[0], links = Array.from(header.querySelectorAll("a[href]")).filter(rendered);
            say(`links_${links.length < 2 ? "fewer" : links.length === 2 ? "two" : links.length === 3 ? "three" : "more"}`);
            const named = new Map();
            for (const link of links) {
                const url = link.href.length <= 2048 && instagramURL(link.href), kind = attributionKind(link);
                const name = url && /^\/([A-Za-z0-9._]{1,30})\/?$/.exec(url.pathname)?.[1].toLowerCase();
                if (name && !reservedProfiles.has(name)) {
                    if ((link.innerText || "").trim().toLowerCase() !== name) continue;
                    say("name_twice", named.has(name));
                    if (!named.has(name)) named.set(name, link);
                } else say(kind === 1 ? "has_audio" : kind === 2 ? "has_place" : !url ? "has_outside" : postRoute(link.href) ? "has_post" :
                    url.pathname.startsWith("/explore/tags/") ? "has_tag" : "has_other");
            }
            say("without_profile", !named.has(expectedOwner));
            if (named.size !== 2) return Array.from(seen);
            const [[one, first], [two, last]] = named;
            let row = first.parentElement;
            while (row !== header && !row.contains(last)) row = row.parentElement;
            if (row === header) { say("row_none"); return Array.from(seen); }
            const children = Array.from(row.children), before = children.findIndex(child => child.contains(first));
            const between = children.slice(before + 1, children.findIndex(child => child.contains(last)));
            const flat = text => text.replace(/\s+/g, "").toLowerCase();
            const loose = Array.from(row.childNodes).filter(node => node.nodeType === 3).map(node => node.textContent).join("");
            const word = flat(between.map(child => child.innerText || "").join("") + loose), said = flat(row.innerText || "");
            say(`row_${children.length === 2 ? "two" : children.length === 3 ? "three" : "more"}_parts`);
            say("row_other_tags", children.some(child => child.tagName !== "DIV"));
            say("row_loose_text", !!loose.trim());
            say(word === "및" || word === "and" ? "row_word" : word ? "row_other_word" : "row_no_word");
            say("row_more_links", row.querySelectorAll("a[href]").length !== 2);
            say("row_pictures", !!row.querySelector("img,video,time,svg"));
            say("row_button", !!row.querySelector("button,[role='button']"));
            say("row_more_text", said !== one + word + two);
            const [bounds, left, right] = [row, first, last].map(element => element.getBoundingClientRect());
            say("row_low", bounds.height < 12);
            say("row_tall", bounds.height > 48);
            say("row_wide", bounds.width > 480);
            say("row_indented", Math.abs(left.left - bounds.left) > 4);
            say("row_wider_than_names", Math.abs(right.right - bounds.right) > 4);
            say("row_names_apart", right.left - left.right > 44 || right.left < left.right);
            say("row_names_uneven", Math.abs((left.top + left.bottom - right.top - right.bottom) / 2) > 8);
        } catch (_) { /* What it saw before still helps. */ }
        return Array.from(seen);
    }
