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

    // The one name that the timed permalinks of this post give. Nobody else proves whose it is.
    function permalinkAuthor(route) {
        const times = document.querySelectorAll("time[datetime]"), names = new Set();
        if (times.length > 512) return null;
        for (const time of times) {
            const target = rendered(time) && postRoute(time.closest("a[href]")?.href || "");
            if (target && target.shortcode === route.shortcode && target.owner) names.add(target.owner.toLowerCase());
        }
        return names.size === 1 ? names.values().next().value : null;
    }

    // Whose the open post is: the word that the engine gets and, of somebody else, the name. The
    // profile may be told beside that name, and the post is not its own for that. Such a word
    // needs the proof that a post of the profile needs: one author row, and the instant at the post's
    // own permalink under the same name. Whatever is missing leaves it unread.
    function ownershipObservation(shortcode, owner) {
        const unread = { kind: "unavailable" };
        try {
            const route = postRoute(location.href);
            if (!route || route.owner || route.url.origin !== instagramOrigin ||
                route.url.pathname !== `/p/${shortcode}/`) return { kind: "wrong_page" };
            const blocked = blockingSurface(route.url);
            if (blocked) return { kind: blocked.kind };
            if (document.readyState === "loading" || !signedInOwnershipSurface(route.url.origin)) return unread;
            const active = activePost(route, null, false, permalinkAuthor(route));
            if (!active.scope || active.reason || !active.owner) return unread;
            if (active.owner === owner) return { kind: "owned" };
            const article = active.scope.tagName === "ARTICLE" ? active.scope : null;
            if (!originalPublication(active.authorProof?.card || active.scope, route, active.owner, article)) return unread;
            // The profile may stand before that name without a link, or while the page is still filled.
            const row = active.authorProof?.row || active.scope.querySelector("header");
            const names = (row?.innerText || "").toLowerCase().split(/[^a-z0-9._]+/);
            const own = names.indexOf(owner), other = names.indexOf(active.owner);
            if (other < 0 || (own >= 0 && own < other)) return unread;
            return { kind: own < 0 ? "other_author" : "co_author", author: active.owner };
        } catch (_) {
            return unread;
        }
    }

    // A post of somebody else is never opened again, so the page has to say it twice.
    function transportOwnershipCheck(shortcode, owner) {
        const first = ownershipObservation(shortcode, owner);
        if (!first.author) return first.kind;
        return new Promise(resolve => setTimeout(() => {
            const second = ownershipObservation(shortcode, owner);
            resolve(second.author && second.author !== first.author ? "unavailable" : second.kind);
        }, 250));
    }

