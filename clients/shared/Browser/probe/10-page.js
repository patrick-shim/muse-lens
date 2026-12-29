    function instagramURL(value) {
        try {
            const url = new URL(value, location.href);
            const host = url.hostname.toLowerCase();
            if (url.protocol !== "https:" || (url.port && url.port !== "443") ||
                url.username || url.password ||
                !(host === instagramDomain || host.endsWith(`.${instagramDomain}`))) return null;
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
        if (/^\/(?:challenge|checkpoint)(?:\/|$)|^\/(?:auth_platform|consent)\/./.test(path) ||
            /^\/accounts\/(?:two_factor_authentication|confirm_email|confirm_phone|verify|suspicious_login|suspended|disabled)(?:\/|$)/.test(path) ||
            /^\/terms\/unblock(?:\/|$)/.test(path)) {
            return { kind: "challenge", reason: "Instagram requires identity or challenge verification." };
        }
        if (/^\/accounts\/login(?:\/|$)/.test(path) ||
            Array.from(document.querySelectorAll("input[type='password']")).some(visible)) {
            return { kind: "login", reason: "Log in manually in the browser before continuing." };
        }

        // A caption or what a profile says of itself is not Instagram speaking, so on a page that
        // shows one of them its own headings do not count.
        const content = Boolean(document.querySelector("article")) ||
            Array.from(document.querySelectorAll("main time[datetime], main header img")).some(visible);
        const surfaces = Array.from(document.querySelectorAll("[role='dialog'], [role='alert'], h1, h2, [role='heading']"))
            .filter(element => visible(element) && !(content && (element.closest("article") ||
                element.querySelector("article, time[datetime]") ||
                (element.closest("main") && !element.matches("[role='dialog'], [role='alert']"))))).map(text);
        // Full-page errors often have no heading.
        if (!content && document.body) surfaces.push(text(document.body));
        for (const value of surfaces) {
            if (/(?:confirm it[’']s you|verify your identity|help us confirm|suspicious login|security code|confirm (?:that )?you(?:[’']re| are) (?:a )?human|automated behavior|본인\s*확인|사람인지\s*확인|로봇이\s*아닙니다|자동화된\s*(?:활동|행동)|보안\s*코드|의심스러운\s*로그인)/i.test(value)) {
                return { kind: "challenge", reason: "Instagram requires identity or challenge verification." };
            }
            if (/(?:we restrict certain activity|temporarily blocked|활동이\s*제한|일시적으로\s*차단)/i.test(value)) {
                return { kind: "restricted", reason: "Instagram reports a restriction; stop and review the visible browser." };
            }
            // Something of Instagram's own may have failed, or it wants a pause. It does not say which.
            if (/(?:try again later|(?:나중에|잠시\s*후)\s*다시\s*시도)/i.test(value)) {
                return { kind: "unclear", reason: "Instagram asks to try again later without a reason." };
            }
            if (/(?:log in to (?:instagram|continue)|login to continue|계속하려면\s*로그인|Instagram에\s*로그인)/i.test(value)) {
                return { kind: "login", reason: "Log in manually in the browser before continuing." };
            }
        }
        return null;
    }

