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

