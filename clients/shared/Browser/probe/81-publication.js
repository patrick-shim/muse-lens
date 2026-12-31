    function transportPublication(shortcode, owner, allowCoauthors = false, association = null) {
        const canonicalOrigin = url => instagramHosts.includes(url.hostname);
        const route = postRoute(location.href);
        if (!route || route.shortcode !== shortcode || route.owner || !canonicalOrigin(route.url)) {
            return JSON.stringify({kind:"wrong_page"});
        }
        const loading = (reason, detail, shape) => JSON.stringify({kind:"loading", reason, detail, shape});
        // The fixed name of what is missing goes along, and nothing of what the page says.
        const noOwner = detail => JSON.stringify({kind:"loading", reason:"missing_post_owner", detail});
        const wrongOwner = () => JSON.stringify({kind:"wrong_owner"});
        try {
            const blocked = blockingSurface(route.url);
            if (blocked) return noOwner(refusalName(blocked.reason));
            const profileLink = allowCoauthors === true;
            const active = activePost(route, null, profileLink ? owner : null, association, false, owner);
            if (active.reason === "The shared-post association is invalid.") return loading("association_invalid");
            if (active.reason === "The post header has conflicting owner evidence.") {
                return loading("owner_conflict", active.step, profileLink ? authorPairShape(active.article, owner) : undefined);
            }
            if (!active.scope || active.reason) return noOwner(refusalName(active.reason));
            if (!active.owner) return noOwner("header_owner_missing");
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
                if (!proof) return noOwner("association_missing");
                if (transportOwner(shortcode, owner, true, active.scope, association) !== "owned") {
                    return noOwner("association_not_ready");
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
