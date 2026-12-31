    // The fixed name of a refusal, which may be logged. A text that it does not know gets none.
    function refusalName(reason) {
        const reasons = new Map([
            ["Instagram requires identity or challenge verification.", "challenge"],
            ["Log in manually in the browser before continuing.", "login_required"],
            ["Instagram reports a restriction; stop and review the visible browser.", "restricted"],
            ["Instagram asks to try again later without a reason.", "unclear_notice"],
            ["The shared-post association is invalid.", "association_invalid"],
            ["More than one post dialog is visible.", "post_dialog_not_unique"],
            ["A dialog obscures the post; review the browser.", "dialog_obscured"],
            ["Cannot identify exactly one intended post article.", "article_not_unique"],
            ["The intended post is outside the current viewport.", "scope_offscreen"],
            ["The post header has conflicting owner evidence.", "owner_conflict"],
            ["The post header does not match the owner in the current route.", "route_owner_conflict"],
            ["More than one displayed media item is plausible.", "media_ambiguous"],
            [mediaNotReadyReason, "media_not_ready"],
            ["A linked thumbnail cannot establish the intended post media.", "linked_thumbnail"],
            ["The intended split post lacks an exact timed owner permalink.", "split_timed_owner_missing"],
            ["The intended split post exceeds bounded permalink inspection.", "split_inspection_limit"],
            ["The intended split post exceeds bounded child inspection.", "split_inspection_limit"],
            ["The intended split post lacks bounded metadata rows.", "split_metadata_missing"],
            ["The intended split post lacks one independent top author row.", "split_owner_row"],
            ["The intended split post contains conflicting post evidence.", "split_post_conflict"],
            ["Cannot identify the intended split post's fixed card boundary.", "split_card"],
            ["More than one intended split post card is plausible.", "split_card_not_unique"],
            ["Cannot identify exactly one main for the intended post scope.", "main_not_unique"],
            ["The intended post scope exceeds bounded inspection limits.", "scope_inspection_limit"],
            ["The intended post scope lacks exact owner permalink evidence.", "scope_owner_missing"],
            ["The intended post scope has conflicting owner permalink evidence.", "scope_owner_conflict"],
            ["The intended post scope lacks an independent owner header boundary.", "scope_owner_header"],
            ["Cannot identify exactly one intended post scope from owner permalink evidence.", "scope_not_unique"],
            ["The intended post scope contains an unrelated post article.", "scope_foreign_article"],
            ["The intended post scope contains another post permalink.", "scope_foreign_post"],
            ["The intended post scope has conflicting owner header evidence.", "scope_owner_conflict"]
        ]);
        return reasons.get(reason) || "unclassified";
    }

    // What the row with the author looks like when it proves nobody: fixed names, and no name or
    // text of the page. First whose post its own link says it is, then the form of the row.
    function authorRowShape(route, owner) {
        const seen = {};
        activePost(route, seen, null, null, false, owner);
        const forms = seen.scopeSplitRowForms, mask = seen.scopeSplitRowMask;
        if (!Number.isInteger(forms) || !Number.isInteger(mask)) return ["author_row_not_read"];
        const form = forms & 4 ? "author_row_two_names" : forms & 2 ? "author_row_name_and_count" :
            forms & 8 ? "author_row_sponsored" : seen.scopeSplitProfileTargets > 1 ? "author_row_several_names" :
                mask & 8 ? "author_row_tall" : seen.scopeSplitRowMedia !== 1 ? "author_row_pictures" :
                    mask & 119 ? "author_row_place" : "author_row_other_form";
        return [forms & 16 ? "permalink_of_profile" : "permalink_of_another", form];
    }

    function transportObservation(expectedShortcode, expectedOwner, allowCoauthors = false, association = null, diagnostics = false,
        { proof = false, worklistPreflight = false } = {}) {
        function unavailable(stage, active = null) {
            const value = {kind:'loading', reason:'native_media_unavailable'};
            if (diagnostics !== true) return value;
            try {
                // Project only maintained literals and scalars from this failed
                // observation. Do not enable snapshot/layout diagnostic reads.
                const diagnostic = {stage, reason:refusalName(active?.reason)};
                if (active?.scopeKind === "split_media_pane") diagnostic.scope = "split_media_pane";
                if (Array.isArray(active?.media)) diagnostic.mediaCount = Math.min(10000, active.media.length);
                const scroll = window.scrollY, viewport = window.innerHeight;
                if (typeof scroll === "number" && Number.isFinite(scroll)) {
                    diagnostic.scrollY = Math.round(Math.max(-1e9, Math.min(1e9, scroll)));
                }
                if (typeof viewport === "number" && Number.isFinite(viewport) && viewport >= 0) {
                    diagnostic.viewportHeight = Math.round(Math.min(1e9, viewport));
                }
                if (worklistPreflight && diagnostic.reason === "split_owner_row") {
                    diagnostic.shape = authorRowShape(route, expectedOwner);
                }
                value.diagnostic = diagnostic;
            } catch (_) {
                // Optional diagnostics cannot change the existing refusal.
            }
            return value;
        }
        const route = postRoute(location.href);
        if (!route || route.shortcode !== expectedShortcode) return {kind:'wrong_page'};
        const blocked = blockingSurface(route.url);
        if (blocked) {
            return unavailable("blocking_surface", blocked);
        }
        // The strict summary establishes the original author. The guarded
        // profile-link path must independently verify the selected coauthor.
        const needsGuardedProfile = worklistPreflight && route.owner === null ? candidate => {
            const author = candidate.authorProof;
            return candidate.scope && !candidate.reason && candidate.scopeKind === "split_media_pane" &&
                candidate.owner && candidate.owner !== expectedOwner && !candidate.association &&
                author?.action && author.attribution && author.publication;
        } : null;
        const active = observePost(route, null, allowCoauthors === true ? expectedOwner : null,
            allowCoauthors === true ? association : null, expectedOwner);
        if (!active.scope || active.reason) {
            if (needsGuardedProfile && active.reason === mediaNotReadyReason &&
                needsGuardedProfile(activePost(route, null, null, null, false, expectedOwner))) {
                return {kind:'loading', reason:'missing_post_owner'};
            }
            return unavailable("active_scope", active);
        }
        const records = active.media;
        if (records.length !== 1) return unavailable("media_cardinality", active);
        if (!active.owner) {
            return {kind:'loading', reason:'missing_post_owner'};
        }
        if (active.owner !== expectedOwner) {
            if (needsGuardedProfile?.(active)) {
                return {kind:'loading', reason:'missing_post_owner'};
            }
            return {kind:'wrong_owner', owner:active.owner};
        }
        const current = records[0];
        const kind = current.candidate.kind === 'image' ? 'photo' : 'video';
        const next = nextControlCandidates(active.scope, current);
        if (next.capped || next.controls.length > 1) return {kind:'loading', reason:'ambiguous_controls'};
        if (next.controls.length === 1 && !actionableNextControl(next.controls[0])) {
            return {kind:'loading', reason:'carousel_control_not_visible'};
        }
        const controls = next.controls;
        function token(raw) {
            if (typeof raw !== 'string' || !raw) return '';
            try {
                const parsed = new URL(raw, location.href);
                if (parsed.protocol === 'https:') return parsed.pathname || '';
                if (parsed.protocol === 'blob:') return 'blob:' + raw.split('#')[0].split('?')[0].slice(5);
            } catch (_) {}
            return '';
        }
        // The photo is known by what the page shows. The same one is downloaded in its largest size.
        const source = current.element.currentSrc || '';
        const strong = [], fallback = [];
        // Video blob URLs are renewable playback handles, not durable source
        // identity. A shared poster may corroborate them; conflicting HTTPS
        // sources remain strong. Photo identity is unchanged.
        const addSource = raw => {
            const value = token(raw);
            (kind === 'video' && value.startsWith('blob:') ? fallback : strong).push(value);
        };
        addSource(source);
        if (kind === 'video') {
            addSource(current.element.src);
            for (const child of current.element.querySelectorAll('source')) addSource(child.src);
            fallback.push(token(current.element.poster));
        }
        const unique = values => Array.from(new Set(values.filter(Boolean))).sort();
        const signature = {v:2, kind, strong:unique(strong), fallback:unique(fallback)};
        if (!signature.strong.length && !signature.fallback.length) {
            return {kind:'loading', reason:'missing_media_identity'};
        }
        if (kind === 'photo' && !source) return {kind:'loading', reason:'missing_photo_url'};
        let imageProvenance = null;
        if (proof && kind === 'photo') {
            // A missing marker does not establish an original photo.
            const player = current.element.closest(videoPlayerSelector);
            imageProvenance = player && belongsToPostScope(player, active.scope) ? 'video_player_cover' : 'unmarked_image';
        }
        return {kind, signature:JSON.stringify(signature), next:controls.length===1,
            nextCount:controls.length, owners:[active.owner],
            ...(proof ? {imageProvenance} : {}),
            ...(kind === 'photo' ? largestSource(current.element) : {}), _control:controls[0] || null};
    }

    function transportCarouselProofMedia(shortcode, owner) {
        const {kind, owners, next, nextCount, signature, imageProvenance} =
            transportObservation(shortcode, owner, false, null, false, { proof: true });
        return JSON.stringify({kind, owners, next, nextCount, signature, imageProvenance});
    }

    function transportMedia(shortcode, owner, allowCoauthors = false, association = null, diagnostics = false) {
        return encodeMedia(transportObservation(shortcode, owner, allowCoauthors, association, diagnostics));
    }

