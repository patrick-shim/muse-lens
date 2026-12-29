    function signedInOwnershipSurface(origin) {
        const controls = document.querySelectorAll(inboxLinks);
        return controls.length <= 16 && Array.from(controls).some(link => {
            const url = instagramURL(link.href);
            return url?.origin === origin && url.pathname === "/direct/inbox/" &&
                !link.closest('main,article,[role="dialog"]') && visible(link);
        });
    }

    function transportProfileOwnershipHealth(owner) {
        try {
            const url = instagramURL(location.href);
            if (!url || url.origin !== instagramOrigin || url.pathname !== `/${owner}/`) {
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
            if (!route || route.owner || route.url.origin !== instagramOrigin ||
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

