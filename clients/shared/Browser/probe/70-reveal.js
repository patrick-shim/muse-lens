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

