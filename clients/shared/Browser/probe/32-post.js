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
            const told = {}, captured = expectedCoauthor && semanticCoauthorAssociation(article, route, expectedCoauthor, told);
            if (!captured || (retainedAssociation &&
                (captured.original_author !== retainedAssociation.original_author ||
                    captured.published_at_utc !== retainedAssociation.published_at_utc))) {
                return { reason: "The post header has conflicting owner evidence.", step: captured ? "author_pair_changed" : told.step, article };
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

