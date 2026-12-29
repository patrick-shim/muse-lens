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

    // The page offers one photo in several sizes, and the browser shows the one that fits its
    // place and scale. What is kept must not depend on either: the largest one is taken, from
    // the list of the image or from the data that the page itself came with. Only the same file
    // counts, because the list may belong to another photo already.
    function fileOf(url) {
        try {
            const { protocol, pathname } = new URL(url, document.baseURI);
            return protocol === "https:" ? pathname.split("/").pop() : "";
        } catch (_) {
            return "";
        }
    }

    // Every size of the file in some data, and the width that the owner of the photo sent.
    // What is passed over is only counted: a size of this photo under the name of another file,
    // and an address of this file without a width.
    function sizesIn(root, file) {
        const sizes = [];
        const renamed = [];
        const widthless = [];
        let original = 0;
        const seen = new Set();
        const open = [root];
        for (let steps = 0; open.length && steps < 200000; steps += 1) {
            const value = open.pop();
            if (seen.has(value) || value === window || value instanceof Node) continue;
            seen.add(value);
            const url = value.url || value.src;
            const width = value.width || value.config_width;
            const height = value.height || value.config_height;
            if (typeof url === "string" && Number.isInteger(width) && width < 100000 && fileOf(url) === file)
                sizes.push({ url, width, height: Number.isInteger(height) ? height : 0 });
            const versions = value.image_versions2?.candidates;
            if (Array.isArray(versions) && versions.some((one) => typeof one?.url === "string" && fileOf(one.url) === file)) {
                if (Number.isInteger(value.original_width) && value.original_width < 100000) original = value.original_width;
                for (const one of versions) {
                    if (typeof one?.url !== "string") continue;
                    if (!Number.isInteger(one.width)) {
                        if (fileOf(one.url) === file) widthless.push(one.url);
                    } else if (one.width > 0 && one.width < 100000 && fileOf(one.url) !== file) renamed.push(one.width);
                }
            }
            for (const key of Object.keys(value)) {
                const next = value[key];
                if (next && typeof next === "object") open.push(next);
            }
        }
        return { sizes, original, renamed, widthless };
    }

    // All that the page has about the file, from what it came with and from what it was drawn
    // from: what came later is only there, and one place may have fewer sizes than another.
    function pageData(image, file) {
        const all = { sizes: [], original: 0, from: [], renamed: [], widthless: [] };
        const add = (from, { sizes, original, renamed, widthless }) => {
            all.renamed.push(...renamed);
            all.widthless.push(...widthless);
            if (!sizes.length) return;
            all.sizes.push(...sizes);
            all.original = Math.max(all.original, original);
            if (!all.from.includes(from)) all.from.push(from);
        };
        for (const script of document.querySelectorAll('script[type="application/json"]')) {
            const text = script.textContent;
            if (text.length > 16777216 || !text.includes(file)) continue;
            try {
                add("document", sizesIn(JSON.parse(text), file));
            } catch (_) {}
        }
        let part = image[Object.keys(image).find((key) => key.startsWith("__reactFiber$"))];
        for (let up = 0; part && up < 40; up += 1, part = part.return) {
            const props = part.memoizedProps;
            if (!props || typeof props !== "object") continue;
            for (const key of Object.keys(props)) {
                const value = props[key];
                if (key === "children" || !value || typeof value !== "object") continue;
                for (const { image_versions2: versions, original_width } of [value, value.media, props].filter(Boolean)) {
                    if (!Array.isArray(versions?.candidates)) continue;
                    const candidates = versions.candidates.map((one) => ({ url: one?.url, width: one?.width, height: one?.height }));
                    add("drawn", sizesIn({ image_versions2: { candidates }, original_width }, file));
                }
            }
        }
        return all;
    }

    // Every answer that the page got is kept in one store, also those that this photo was not
    // drawn from, such as the one for the list. It is asked only when nothing else has the
    // photo as large as its owner sent it. Nothing is requested for that.
    function storedSizes(image, file) {
        const sizes = [];
        let stores = 0;
        let part = image[Object.keys(image).find((key) => key.startsWith("__reactFiber$"))];
        const seen = new Set();
        for (let up = 0; part && up < 1000; up += 1, part = part.return) {
            const props = part.memoizedProps;
            if (!props || typeof props !== "object") continue;
            for (const one of [props.environment, props.value, props.value?.environment]) {
                if (!one || typeof one !== "object" || seen.has(one) || typeof one.getStore !== "function") continue;
                seen.add(one);
                const source = one.getStore()?.getSource?.();
                if (typeof source?.getRecordIDs !== "function" || typeof source.get !== "function") continue;
                stores += 1;
                for (const id of source.getRecordIDs().slice(0, 200000)) {
                    const { url, width, height } = source.get(id) || {};
                    if (typeof url === "string" && Number.isInteger(width) && width > 0 && width < 100000 && fileOf(url) === file)
                        sizes.push({ url, width, height: Number.isInteger(height) ? height : 0 });
                }
            }
        }
        return { sizes, stores };
    }

    // What the page keeps of the screen. Of all cookies only these two, and only numbers.
    function screenCookie(name) {
        return new RegExp(`(?:^|;\\s*)${name}=([\\d.x]{1,24})(?:;|$)`).exec(document.cookie)?.[1] || "";
    }

    function largestSource(image) {
        const shown = image.currentSrc || "";
        const file = fileOf(shown);
        const list = image.getAttribute("srcset") || "";
        const listed = [];
        if (file && list.length <= 65536)
            for (const [, raw, width] of list.matchAll(/([^\s,]\S*)\s+(\d{1,5})w\s*(?:,|$)/g))
                if (fileOf(raw) === file) listed.push({ url: new URL(raw, document.baseURI).href, width: Number(width), height: 0 });
        let data = { sizes: [], original: 0, from: [], renamed: [], widthless: [] };
        try {
            if (file) data = pageData(image, file);
        } catch (_) {}
        const widest = Math.max(0, ...listed.map(({ width }) => width), ...data.sizes.map(({ width }) => width));
        let stores = 0;
        try {
            if (file && (!data.original || widest < data.original)) {
                const stored = storedSizes(image, file);
                stores = stored.stores;
                if (stored.sizes.length) data.from.push("stored");
                data.sizes.push(...stored.sizes);
            }
        } catch (_) {}
        const widths = (all) => [...new Set(all.map(({ width }) => width))].slice(0, 32);
        const offer = {
            listed: widths(listed),
            data: widths(data.sizes),
            original: data.original,
            natural: image.naturalWidth || 0,
            place: Math.round(image.getBoundingClientRect().width),
            sizes: (image.getAttribute("sizes") || "").replace(/[^\w ().,:%-]/g, "").slice(0, 120),
            page: window.innerWidth,
            sharp: Math.round((window.devicePixelRatio || 0) * 100),
            from: data.from,
            count: new Set(data.sizes.map(({ url }) => url)).size,
            stores,
            renamed: [...new Set(data.renamed)].slice(0, 32),
            widthless: new Set(data.widthless).size,
            over: !!image.closest('[role="dialog"]'),
            dpr: screenCookie("dpr"),
            wd: screenCookie("wd"),
        };
        if (!listed.length)
            offer.why = !file ? "no_address" : !list ? "no_list" : list.length > 65536 ? "too_long" :
                /\dw/.test(list) ? "other_photo" : "no_widths";
        const all = [...listed, ...data.sizes];
        if (!all.length) return { url: shown, width: 0, offer };
        const { url, width } = all.reduce((best, one) =>
            one.width > best.width || (one.width === best.width && one.height > best.height) ? one : best);
        return { url, width, offer };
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

