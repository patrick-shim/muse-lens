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

