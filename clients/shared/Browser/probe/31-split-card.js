    function splitPostScope(route, main, anchors, mediaElements, timed, owner, diagnostics, expectedCoauthor = null, association = null, expectedPrimaryOwner = null) {
        const count = (name, value) => { if (diagnostics) diagnostics[name] = value; };
        const refused = (stage, reason) => { count("scopeSplitRefusal", stage); return { reason }; };
        count("scopeSplitAttempted", 1);
        if (!timed.length) return refused(1, "The intended split post lacks an exact timed owner permalink.");
        if (timed.length > 8) return refused(2, "The intended split post exceeds bounded permalink inspection.");
        const children = node => node.children.length <= 12 ? Array.from(node.children).filter(rendered) : null;
        const rect = node => {
            const value = node.getBoundingClientRect();
            return [value.left, value.top, value.right, value.bottom, value.width, value.height]
                .every(number => Number.isFinite(number) && Math.abs(number) <= 1e9) ? value : null;
        };
        const sameBounds = (first, second) => first && second &&
            ["left", "top", "right", "bottom"].every(key => Math.abs(first[key] - second[key]) <= 4);
        const profileLink = anchor => {
            const url = instagramURL(anchor.href);
            const match = url && /^\/([A-Za-z0-9._]{1,30})\/?$/.exec(url.pathname);
            return match ? match[1].toLowerCase() : null;
        };
        const authorRefused = (field, stage, value) => {
            if (diagnostics) {
                try { diagnostics[field] = stage; } catch (_) { /* Snapshot-only sink. */ }
            }
            return value;
        };
        const sharedAuthorRow = (row, rowRect, rowLinks, images, name, hasAttribution, diagnoseGeometry = false) => {
            // A collaborator count is independent evidence only inside this
            // already fixed author row, beside an exact owner-name link. It
            // never grants access to another profile, post or media pane.
            // Count refusal: 1 cardinality/cap, 2 action identity/exposure,
            // 3 name/action bounds, 4 avatar bounds, 5 avatar cluster.
            if (rowLinks.length !== 2 || images.length !== 2 || row.querySelectorAll("*").length > 128) return authorRefused("scopeSplitCountRefusal", 1, false);
            const action = rowLinks.find(anchor => anchor !== name);
            const target = action && postRoute(action.href);
            const label = action?.innerText || "";
            const role = action?.getAttribute("role");
            if (!action || !target || target.shortcode !== route.shortcode ||
                (target.owner && target.owner.toLowerCase() !== owner) ||
                (role !== null && role !== "link") || action.getAttribute("aria-disabled") === "true" ||
                name.getAttribute("aria-disabled") === "true" || !visiblePoint(name) || !visiblePoint(action) ||
                label.length > 40 || !/^(?:외\s+[1-9][0-9]?\s*명|and\s+[1-9][0-9]?\s+others?)$/i.test(label.trim())) return authorRefused("scopeSplitCountRefusal", 2, false);
            const nameRect = rect(name), actionRect = rect(action);
            const inside = bounds => bounds && bounds.left >= rowRect.left - 2 && bounds.top >= rowRect.top - 2 &&
                bounds.right <= rowRect.right + 2 && bounds.bottom <= rowRect.bottom + 2;
            const badBoxes = !inside(nameRect) || !inside(actionRect) || nameRect.width < 8 || nameRect.height < 8 || nameRect.height > 48 ||
                actionRect.width < 8 || actionRect.width > 128 || actionRect.height < 8 || actionRect.height > 48 ||
                actionRect.left < nameRect.right - 2 ||
                Math.abs((actionRect.top + actionRect.bottom - nameRect.top - nameRect.bottom) / 2) > 16;
            const wideGap = !badBoxes && actionRect.left - nameRect.right > 32;
            const textBounds = wideGap && hasAttribution ? widerCountGap(name, action, nameRect, actionRect, inside) : null;
            if (badBoxes || (wideGap && !textBounds)) {
                if (diagnoseGeometry && diagnostics) {
                    try { countRowGeometryDiagnostics(name, action, nameRect, actionRect, inside, diagnostics); }
                    catch (_) { diagnostics.scopeSplitDiagnosticError = 1; }
                }
                return authorRefused("scopeSplitCountRefusal", 3, false);
            }
            const avatars = images.map(image => image.tagName === "IMG" && visible(image) ? rect(image) : null);
            if (avatars.some(bounds => !inside(bounds) || bounds.width < 16 || bounds.width > 64 ||
                bounds.height < 16 || bounds.height > 64 || Math.abs(bounds.width - bounds.height) > 4 ||
                bounds.right > nameRect.left + 4)) return authorRefused("scopeSplitCountRefusal", 4, false);
            const clusterLeft = Math.min(...avatars.map(bounds => bounds.left));
            const clusterRight = Math.max(...avatars.map(bounds => bounds.right));
            const clusterTop = Math.min(...avatars.map(bounds => bounds.top));
            const clusterBottom = Math.max(...avatars.map(bounds => bounds.bottom));
            const accepted = clusterRight - clusterLeft <= 96 && clusterBottom - clusterTop <= 64 &&
                nameRect.left - clusterRight <= 32;
            return accepted ? { textBounds } : authorRefused("scopeSplitCountRefusal", 5, false);
        };
        const attributionKind = link => {
            const href = link.href, url = href.length <= 2048 && instagramURL(href);
            const kind = url && url.origin === location.origin &&
                /^\/reels\/audio\/[0-9]{1,24}\/?$/.test(url.pathname) ? 1 :
                url && url.origin === location.origin &&
                /^\/explore\/locations\/[0-9]{1,24}(?:\/[^/]{1,160})?\/?$/.test(url.pathname) ? 2 : 3;
            return kind;
        };
        const authorLinkHazards = link => {
            const role = link.getAttribute("role");
            return ((role !== null && role !== "link") ||
                link.closest("[aria-disabled='true'],[disabled],button,[role='button'],[contenteditable]") ? 16 : 0) |
                (link.querySelector("img,video,audio,time,article,a[href],button,input,select,textarea,[role='button'],[role='link'],[tabindex],[contenteditable]") ? 32 : 0);
        };
        const authorRowLinks = (rawLinks, rowLinks, profiles) => {
            // HiddenMask: 1 original-profile copy, 2 second-author copy,
            // 4 recognized neutral metadata, 8 post, 16 other profile,
            // 32 unknown/external attribution, 64 unsafe role,
            // disabled state or embedded media/action/time. Only classified
            // non-rendered profile copies and neutral metadata may leave the
            // raw cardinality calculation.
            const renderedLinks = new Set(rowLinks), ignored = new Set();
            const originalPresent = profiles.some(link => profileLink(link) === owner);
            const other = profiles.length === 2 && originalPresent && profiles.map(profileLink).find(profile => profile !== owner);
            let hiddenCount = 0, hiddenMask = 0;
            for (const link of rawLinks) {
                if (renderedLinks.has(link)) continue;
                hiddenCount++;
                const href = link.href, url = href.length <= 2048 && instagramURL(href);
                const profile = url && url.origin === location.origin ? profileLink(link) : null;
                const target = postRoute(href), neutral = attributionKind(link), label = link.textContent || "";
                let kind = target ? 8 : !url || url.origin !== location.origin ? 32 : profile ?
                    profile === owner && originalPresent ? 1 : profile === other ? 2 : 16 :
                    neutral === 1 || neutral === 2 ? 4 : 32;
                if ((kind === 1 || kind === 2) && (label.length > 30 || (label.trim() && label.trim().toLowerCase() !== profile))) kind = 32;
                if (authorLinkHazards(link) || label.length > 160) kind |= 64;
                hiddenMask |= kind;
                if (kind === 1 || kind === 2 || kind === 4) ignored.add(link);
            }
            return { raw: rawLinks, ignored, count: rawLinks.length - ignored.size, hiddenCount, hiddenMask };
        };
        const authorAttribution = (rowRect, rowLinks, profiles, images, linkProof, summaryAction) => {
            if (rowLinks.length <= 2) return { link: null, kind: 0, refusal: 0 };
            // Neutral metadata is never clicked or used as author identity.
            // Kind: 0 none, 1 audio, 2 location, 3 unrecognized extra link.
            // Refusal bits: 1 row/link shape, 2 ambiguous candidates, 4 URL/
            // pathname, 8 visibility/bounds/read cap, 16 role/disabled,
            // 32 embedded media/actions/time. Snapshot adds 64 if the complete
            // otherwise unchanged author proof fails.
            const extra = rowLinks.filter(anchor => anchor !== summaryAction && profileLink(anchor) === null);
            let refusal = !rowRect || rowLinks.length !== 3 || profiles.length !== (summaryAction ? 1 : 2) || images.length !== 2 ||
                linkProof.count !== 3 ? 1 : 0;
            if (extra.length !== 1) return { link: null, kind: 3, refusal: refusal | 2 };
            const link = extra[0], kind = attributionKind(link);
            if (kind === 3) refusal |= 4;
            const bounds = rect(link), label = link.innerText || "";
            if (!rowRect || !bounds || !visiblePoint(link) || bounds.left < rowRect.left - 2 ||
                bounds.top < rowRect.top - 2 || bounds.right > rowRect.right + 2 || bounds.bottom > rowRect.bottom + 2 ||
                bounds.width < 8 || bounds.height < 8 || bounds.height > 48 || label.length > 160) refusal |= 8;
            refusal |= authorLinkHazards(link);
            return { link: refusal ? null : link, kind, refusal };
        };
        const explicitAuthorRow = (row, rowRect, rowLinks, images, attribution, linkProof) => {
            // Pair refusal: 1 cardinality/cap, 2 identities, 3 name bounds/
            // exposure, 4 name order/alignment, 5 connector row, 6 avatar bounds,
            // 7 avatar overlap/cluster alignment.
            if (rowLinks.length !== 2 || images.length !== 2 || linkProof.count !== (attribution ? 3 : 2) ||
                row.querySelectorAll("img,video").length !== 2 || row.querySelectorAll("*").length > 128) return authorRefused("scopeSplitPairRefusal", 1, null);
            const first = rowLinks.find(anchor => profileLink(anchor) === owner);
            const last = rowLinks.find(anchor => anchor !== first);
            const other = last && profileLink(last);
            if (!first || !other || other === owner || reservedProfiles.has(other) ||
                (association && other !== expectedCoauthor)) return authorRefused("scopeSplitPairRefusal", 2, null);
            const inside = bounds => bounds && bounds.left >= rowRect.left - 2 && bounds.top >= rowRect.top - 2 &&
                bounds.right <= rowRect.right + 2 && bounds.bottom <= rowRect.bottom + 2;
            for (const [anchor, name] of [[first, owner], [last, other]]) {
                const label = anchor.innerText || "", role = anchor.getAttribute("role");
                const bounds = rect(anchor);
                if (label.length > 30 || label.trim().toLowerCase() !== name ||
                    (role !== null && role !== "link") || anchor.getAttribute("aria-disabled") === "true" ||
                    !visiblePoint(anchor) || !inside(bounds) || bounds.width < 8 ||
                    bounds.height < 8 || bounds.height > 48) return authorRefused("scopeSplitPairRefusal", 3, null);
            }
            const firstRect = rect(first), lastRect = rect(last);
            if (lastRect.left < firstRect.right + 2 || lastRect.left - firstRect.right > 48 ||
                Math.abs((firstRect.top + firstRect.bottom - lastRect.top - lastRect.bottom) / 2) > 8) return authorRefused("scopeSplitPairRefusal", 4, null);
            let nameRow = null;
            for (let node = first.parentElement, depth = 0; node && row.contains(node) && depth < 8;
                node = node.parentElement, depth++) {
                if (!node.contains(last) || node.querySelector("time,article,video,button,[role='button']") ||
                    linkProof.raw.filter(anchor => node.contains(anchor) && !linkProof.ignored.has(anchor)).length !== 2) continue;
                const label = node.innerText || "", compact = label.replace(/\s+/g, "").toLowerCase();
                if (label.length > 90 || (compact !== owner + "및" + other &&
                    compact !== owner + "and" + other)) continue;
                const bounds = rect(node);
                if (!inside(bounds) || bounds.width < 60 || bounds.width > 640 || bounds.height < 12 || bounds.height > 96) continue;
                nameRow = node;
                break;
            }
            if (!nameRow) return authorRefused("scopeSplitPairRefusal", 5, null);
            const avatars = images.map(image => image.tagName === "IMG" && visible(image) ? rect(image) : null);
            if (avatars.some(bounds => !inside(bounds) || bounds.width < 16 || bounds.width > 64 ||
                bounds.height < 16 || bounds.height > 64 || Math.abs(bounds.width - bounds.height) > 4 ||
                bounds.right > firstRect.left + 4)) return authorRefused("scopeSplitPairRefusal", 6, null);
            const left = Math.min(...avatars.map(bounds => bounds.left)), right = Math.max(...avatars.map(bounds => bounds.right));
            const top = Math.min(...avatars.map(bounds => bounds.top)), bottom = Math.max(...avatars.map(bounds => bounds.bottom));
            if (right - left > 96 || bottom - top > 64 || firstRect.left - right > 32 ||
                Math.min(avatars[0].right, avatars[1].right) <= Math.max(avatars[0].left, avatars[1].left) ||
                Math.min(avatars[0].bottom, avatars[1].bottom) <= Math.max(avatars[0].top, avatars[1].top) ||
                Math.abs((firstRect.top + firstRect.bottom - top - bottom) / 2) > 24) return authorRefused("scopeSplitPairRefusal", 7, null);
            return { first, last, nameRow, other, attribution };
        };
        const sponsoredAuthorRow = (row, rowRect, rowLinks, avatar, avatarRect) => {
            // Sponsor refusal: 1 avatar/cap/row height, 2 owner cardinality,
            // 3 name/avatar geometry, 4 disclosure cardinality, 5 extra link.
            if (!avatar || !visible(avatar) || !avatarRect || rowRect.height > 144 ||
                row.querySelectorAll("*").length > 128) return authorRefused("scopeSplitSponsorRefusal", 1, null);
            const names = rowLinks.filter(anchor => profileLink(anchor) === owner &&
                (anchor.innerText || "").trim().toLowerCase() === owner && !anchor.querySelector("img,video,time"));
            if (names.length !== 1) return authorRefused("scopeSplitSponsorRefusal", 2, null);
            const name = names[0], nameRect = rect(name);
            const inside = bounds => bounds && bounds.left >= rowRect.left - 2 && bounds.top >= rowRect.top - 2 &&
                bounds.right <= rowRect.right + 2 && bounds.bottom <= rowRect.bottom + 2;
            if (!visiblePoint(name) || name.getAttribute("aria-disabled") === "true" || !inside(nameRect) ||
                nameRect.width < 8 || nameRect.height < 8 || nameRect.height > 48 || !inside(avatarRect) ||
                avatarRect.width < 16 || avatarRect.width > 64 || avatarRect.height < 16 || avatarRect.height > 64 ||
                Math.abs(avatarRect.width - avatarRect.height) > 4 || avatarRect.right > nameRect.left + 4 ||
                nameRect.left - avatarRect.right > 32) return authorRefused("scopeSplitSponsorRefusal", 3, null);
            const disclosures = Array.from(row.querySelectorAll("span,div,a")).flatMap(element => {
                if (!rendered(element) || element.contains(name) || element.querySelector("img,video,time,article")) return [];
                const label = (element.innerText || "").replace(/\s+/g, " ").trim();
                const match = label.length <= 90 &&
                    /^([A-Za-z0-9._]{1,30})\s*과\(와\) 함께하는 협찬 광고입니다\.?$/.exec(label);
                const sponsor = match && match[1].toLowerCase(), bounds = sponsor && rect(element);
                return sponsor && sponsor !== owner && !reservedProfiles.has(sponsor) && inside(bounds) &&
                    bounds.top >= nameRect.bottom - 2 && Math.abs(bounds.left - nameRect.left) <= 4 && visible(element)
                    ? [{ element, sponsor, bounds }] : [];
            });
            // Nested wrappers can expose the same disclosure text.
            const distinct = disclosures.filter(item => !disclosures.some(other =>
                other !== item && other.element.contains(item.element)));
            if (distinct.length !== 1) return authorRefused("scopeSplitSponsorRefusal", 4, null);
            const { element: disclosure, sponsor, bounds } = distinct[0];
            let sponsorLink = null, location = null, avatarLink = null;
            for (const anchor of rowLinks) {
                if (anchor === name) continue;
                if (!avatarLink && anchor.contains(avatar) && profileLink(anchor) === owner) {
                    avatarLink = anchor;
                    continue;
                }
                if (!sponsorLink && disclosure.contains(anchor) && profileLink(anchor) === sponsor &&
                    (anchor.innerText || "").trim().toLowerCase() === sponsor) {
                    sponsorLink = anchor;
                    continue;
                }
                const url = instagramURL(anchor.href), box = rect(anchor);
                if (!location && url && /^\/explore\/locations\/[0-9]{1,24}(?:\/[^/]{1,160})?\/?$/.test(url.pathname) &&
                    !anchor.querySelector("img,video,time") && visible(anchor) && inside(box) &&
                    box.top >= bounds.bottom - 2 && Math.abs(box.left - nameRect.left) <= 4) {
                    location = anchor;
                    continue;
                }
                return authorRefused("scopeSplitSponsorRefusal", 5, null);
            }
            return { name, disclosure, sponsor, sponsorLink, location, avatarLink };
        };
        const candidates = new Map();
        for (const seed of timed) {
            let found = false;
            let depth = 0;
            for (let card = seed.anchor.parentElement; card && card !== main && depth < 12;
                card = card.parentElement, depth++) {
                count("scopeSplitDepth", Math.max(diagnostics?.scopeSplitDepth || 0, depth + 1));
                if (!main.contains(card)) break;
                const columns = children(card);
                if (!columns) return refused(2, "The intended split post exceeds bounded child inspection.");
                if (columns.length !== 2) continue;
                columns.sort((first, second) => first.getBoundingClientRect().left - second.getBoundingClientRect().left);
                const [left, right] = columns;
                const leftRect = rect(left), rightRect = rect(right), cardRect = rect(card);
                if (!leftRect || !rightRect || !cardRect || left.contains(seed.anchor) || !right.contains(seed.anchor) ||
                    leftRect.width < 200 || rightRect.width < 180 || leftRect.height < 200 || rightRect.height < 200 ||
                    Math.abs(leftRect.top - rightRect.top) > 4 || Math.abs(leftRect.bottom - rightRect.bottom) > 4 ||
                    rightRect.left < leftRect.right - 2 || rightRect.left - leftRect.right > 32 ||
                    Math.abs(cardRect.left - leftRect.left) > 4 || Math.abs(cardRect.right - rightRect.right) > 4 ||
                    Math.abs(cardRect.top - leftRect.top) > 4 || Math.abs(cardRect.bottom - leftRect.bottom) > 4) continue;
                // This is a structural card boundary, independent of whether its
                // media is ready, exposed or even present. Never expand it later.
                let metadata = right;
                let rows = children(metadata);
                for (let wrappers = 0; rows && rows.length === 1 && wrappers < 4; wrappers++) {
                    if (!sameBounds(rect(metadata), rect(rows[0]))) break;
                    metadata = rows[0];
                    rows = children(metadata);
                }
                if (!rows || !rows.length) return refused(2, "The intended split post lacks bounded metadata rows.");
                const row = rows[0], rowRect = rect(row), metadataRect = rect(metadata);
                const rawRowLinks = Array.from(anchors).filter(anchor => row.contains(anchor));
                const rowLinks = rawRowLinks.filter(rendered);
                const profiles = rowLinks.filter(anchor => profileLink(anchor) !== null);
                const linkProof = authorRowLinks(rawRowLinks, rowLinks, profiles);
                const images = Array.from(mediaElements).filter(element => row.contains(element) && rendered(element));
                const avatar = images.length === 1 && images[0].tagName === "IMG" ? images[0] : null;
                const avatarRect = avatar && rect(avatar);
                const singleAuthor = !rowLinks.some(anchor => postRoute(anchor.href) || (profileLink(anchor) && profileLink(anchor) !== owner)) &&
                    avatar && visible(avatar) && avatarRect &&
                    avatarRect.width >= 16 && avatarRect.width <= 96 && avatarRect.height >= 16 && avatarRect.height <= 96 &&
                    Math.abs(avatarRect.width - avatarRect.height) <= 4;
                // Primary context only corroborates this independently timed
                // original owner; it never enables coauthor mapping.
                const primaryVisit = !route.owner && !association && expectedPrimaryOwner === owner;
                const retainedPair = !route.owner && association && expectedCoauthor === association.profile &&
                    owner === association.original_author && route.shortcode === association.shortcode;
                const summaryAction = profiles.length === 1 && (rowLinks.length === 2 || rowLinks.length === 3)
                    ? rowLinks.find(anchor => anchor !== profiles[0] && postRoute(anchor.href)) : null;
                const attribution = authorAttribution(rowRect, rowLinks, profiles, images, linkProof, summaryAction);
                const authorLinks = attribution.link ? rowLinks.filter(anchor => anchor !== attribution.link) : rowLinks;
                const explicit = rowRect && profiles.length === 2 && (primaryVisit || retainedPair)
                    ? explicitAuthorRow(row, rowRect, authorLinks, images, attribution.link, linkProof) : null;
                const sponsored = rowRect && primaryVisit && (!singleAuthor || profiles.length !== 1 || rowRect.height > 96)
                    ? sponsoredAuthorRow(row, rowRect, rowLinks, avatar, avatarRect) : null;
                const name = sponsored?.name || (profiles.length === 1 ? profiles[0] : explicit?.first);
                const nameText = name?.innerText || "";
                // Only a fully classified summary row may corroborate a retained
                // association or omit its one neutral attribution from geometry.
                const strictSummaryLinks = summaryAction && linkProof.count === rowLinks.length &&
                    (rowLinks.length === 2 || attribution.link) &&
                    [profiles[0], summaryAction].every(link => link.href.length <= 2048 &&
                        instagramURL(link.href)?.origin === route.url.origin && !authorLinkHazards(link) &&
                        (!link.target || link.target === "_self") && !link.hasAttribute("download"));
                const summaryLinks = strictSummaryLinks ? authorLinks : rowLinks;
                const hasSummaryAttribution = !!(strictSummaryLinks && attribution.link);
                const usesSummary = !singleAuthor && !explicit && !sponsored;
                if (diagnostics) {
                    try {
                        // Snapshot-only RowMask, bits 0..13 in the same order as
                        // the unchanged common refusal immediately below: rects,
                        // visibility, short/tall height, top/left/right alignment,
                        // missing/hidden/wrong-owner name, long/wrong label,
                        // nested time/article, no admitted author form.
                        const rowMask = [
                            !rowRect || !metadataRect, !visible(row), rowRect && rowRect.height < 24,
                            rowRect && rowRect.height > 96 && !sponsored,
                            rowRect && Math.abs(rowRect.top - rightRect.top) > 4,
                            rowRect && Math.abs(rowRect.left - rightRect.left) > 4,
                            rowRect && Math.abs(rowRect.right - rightRect.right) > 4,
                            !name, name && !visible(name), name && profileLink(name) !== owner,
                            nameText.length > 90, nameText.trim().toLowerCase() !== owner,
                            !!row.querySelector("time, article"),
                            usesSummary && !(name && sharedAuthorRow(row, rowRect, summaryLinks, images, name, hasSummaryAttribution))
                        ].reduce((mask, failed, index) => mask + (failed ? 2 ** index : 0), 0);
                        diagnostics.scopeSplitPairRefusal = 0;
                        diagnostics.scopeSplitCountRefusal = 0;
                        diagnostics.scopeSplitSponsorRefusal = 0;
                        // Structural shapes are diagnostic facts, not managed
                        // profile/association authority. Manual Inspect has none.
                        const exactName = rowLinks.find(anchor => profileLink(anchor) === owner &&
                            (anchor.innerText || "").trim().toLowerCase() === owner);
                        const pairShape = explicit || (rowRect && profiles.length === 2 && explicitAuthorRow(row, rowRect, authorLinks, images, attribution.link, linkProof));
                        const sponsorShape = sponsored || (rowRect && avatar &&
                            (!singleAuthor || profiles.length !== 1 || rowRect.height > 96) &&
                            sponsoredAuthorRow(row, rowRect, rowLinks, avatar, avatarRect));
                        const countShape = rowRect && exactName &&
                            sharedAuthorRow(row, rowRect, summaryLinks, images, exactName, hasSummaryAttribution, true);
                        // RowForms: 1 single, 2 count, 4 pair, 8 sponsor,
                        // 16 actual primary visit, 32 actual retained pair.
                        const forms = (singleAuthor ? 1 : 0) + (countShape ? 2 : 0) + (pairShape ? 4 : 0) +
                            (sponsorShape ? 8 : 0) + (primaryVisit ? 16 : 0) + (retainedPair ? 32 : 0);
                        const profileTargets = new Set(), ownerAvatarMedia = new Set(), allMedia = Array.from(mediaElements);
                        let ownerTextLinks = 0, ownerAvatarLinks = 0, otherTextLinks = 0, otherAvatarLinks = 0,
                            samePostLinks = 0, countLinks = 0, otherLinks = 0, countLabelMask = 0;
                        for (const anchor of rowLinks) {
                            const profile = profileLink(anchor), target = postRoute(anchor.href), label = anchor.innerText || "";
                            if (profile) profileTargets.add(profile);
                            const contained = images.filter(image => image.tagName === "IMG" && anchor.contains(image));
                            const profileText = !!profile && label.length <= 30 && label.trim().toLowerCase() === profile &&
                                !allMedia.some(element => anchor.contains(element)) && !anchor.querySelector("time");
                            const ownerText = profile === owner && profileText;
                            const role = anchor.getAttribute("role");
                            const profileAvatar = !!profile && !profileText && label.length <= 90 && !label.trim() && contained.length > 0 &&
                                (role === null || role === "link") && anchor.getAttribute("aria-disabled") !== "true" &&
                                allMedia.filter(element => anchor.contains(element)).every(element => contained.includes(element)) &&
                                !anchor.querySelector("time,article,button,[role='button'],[contenteditable],a[href]");
                            const ownerAvatar = profile === owner && profileAvatar;
                            const samePost = target && target.shortcode === route.shortcode && (!target.owner || target.owner.toLowerCase() === owner);
                            // CountLabelMask: 1 existing exact grammar; 2 compact
                            // whitespace-only shape. Compact-only is not a count
                            // link and never grants author or media authority.
                            const countLabel = samePost && label.length <= 40 && /^(?:외\s+[1-9][0-9]?\s*명|and\s+[1-9][0-9]?\s+others?)$/i.test(label.trim());
                            if (samePost && label.length <= 40 && /^(?:외[1-9][0-9]?명|and[1-9][0-9]?others?)$/i.test(label.replace(/\s+/g, ""))) countLabelMask |= 2;
                            if (countLabel) countLabelMask |= 1;
                            ownerTextLinks += Number(ownerText);
                            ownerAvatarLinks += Number(ownerAvatar);
                            otherTextLinks += Number(profile !== owner && profileText);
                            otherAvatarLinks += Number(profile !== owner && profileAvatar);
                            if (ownerAvatar) contained.forEach(image => ownerAvatarMedia.add(image));
                            samePostLinks += Number(!!samePost);
                            countLinks += Number(!!countLabel);
                            if (!ownerText && !ownerAvatar && !countLabel) otherLinks++;
                        }
                        let foreignPosts = 0, foreignOwners = 0, foreignRendered = 0;
                        for (const anchor of anchors) {
                            if (!card.contains(anchor)) continue;
                            const target = postRoute(anchor.href);
                            if (!target) continue;
                            const foreignPost = target.shortcode !== route.shortcode;
                            const foreignOwner = !!target.owner && target.owner.toLowerCase() !== owner;
                            foreignPosts += Number(foreignPost);
                            foreignOwners += Number(foreignOwner);
                            if ((foreignPost || foreignOwner) && rendered(anchor)) foreignRendered++;
                        }
                        const needsPublication = pairShape || sponsorShape ||
                            (strictSummaryLinks && countShape && (attribution.link || retainedPair));
                        const publication = needsPublication ? originalPublication(card, route, owner, null, diagnostics) : null;
                        // ConflictMask: 1 nested article, 2 foreign shortcode,
                        // 4 foreign prefixed owner, 8 publication proof missing,
                        // 16 retained-association instant mismatch.
                        const conflict = (card.querySelector("article") ? 1 : 0) + (foreignPosts ? 2 : 0) +
                            (foreignOwners ? 4 : 0) + (needsPublication && !publication ? 8 : 0) +
                            (retainedPair && publication && publication !== association.published_at_utc ? 16 : 0);
                        const rounded = value => Number.isFinite(value) ? Math.round(Math.max(-1e9, Math.min(1e9, value))) : 0;
                        Object.assign(diagnostics, {
                            scopeSplitRowMask: rowMask, scopeSplitRowForms: forms,
                            scopeSplitRawLinks: Math.min(513, rawRowLinks.length),
                            scopeSplitHiddenLinks: Math.min(513, linkProof.hiddenCount), scopeSplitHiddenMask: linkProof.hiddenMask,
                            scopeSplitMetadataKind: attribution.kind,
                            scopeSplitMetadataRefusal: attribution.refusal | (attribution.link && !pairShape && !countShape ? 64 : 0),
                            // Structural pair only; publication and managed
                            // profile/association authority remain independent.
                            scopeSplitMetadataPair: attribution.link && pairShape ? 1 : 0,
                            scopeSplitProfileTargets: Math.min(513, profileTargets.size), scopeSplitOwnerTextLinks: Math.min(513, ownerTextLinks),
                            scopeSplitOwnerAvatarLinks: Math.min(513, ownerAvatarLinks), scopeSplitOwnerAvatarMedia: Math.min(101, ownerAvatarMedia.size),
                            scopeSplitOtherTextLinks: Math.min(513, otherTextLinks), scopeSplitOtherAvatarLinks: Math.min(513, otherAvatarLinks),
                            scopeSplitSamePostLinks: Math.min(513, samePostLinks), scopeSplitCountLinks: Math.min(513, countLinks),
                            scopeSplitOtherLinks: Math.min(513, otherLinks), scopeSplitCountLabelMask: countLabelMask,
                            scopeSplitRowLinks: Math.min(513, rowLinks.length), scopeSplitRowProfiles: Math.min(513, profiles.length),
                            scopeSplitRowMedia: Math.min(101, images.length), scopeSplitRowHeight: Math.max(0, rounded(rowRect?.height)),
                            scopeSplitRowTopDelta: rounded(rowRect ? rowRect.top - rightRect.top : NaN),
                            scopeSplitRowLeftDelta: rounded(rowRect ? rowRect.left - rightRect.left : NaN),
                            scopeSplitRowRightDelta: rounded(rowRect ? rowRect.right - rightRect.right : NaN),
                            scopeSplitConflictMask: conflict, scopeSplitForeignPosts: Math.min(513, foreignPosts),
                            scopeSplitForeignOwners: Math.min(513, foreignOwners), scopeSplitForeignRendered: Math.min(513, foreignRendered)
                        });
                    } catch (_) {
                        try { diagnostics.scopeSplitDiagnosticError = 1; } catch (_) { /* Optional sink. */ }
                    }
                }
                const invalidRow = !rowRect || !metadataRect || !visible(row) || rowRect.height < 24 || (rowRect.height > 96 && !sponsored) ||
                    Math.abs(rowRect.top - rightRect.top) > 4 || Math.abs(rowRect.left - rightRect.left) > 4 ||
                    Math.abs(rowRect.right - rightRect.right) > 4 ||
                    !name || !visible(name) || profileLink(name) !== owner || nameText.length > 90 || nameText.trim().toLowerCase() !== owner ||
                    row.querySelector("time, article");
                const summaryProof = !invalidRow && usesSummary
                    ? sharedAuthorRow(row, rowRect, summaryLinks, images, name, hasSummaryAttribution) : null;
                if (invalidRow || (usesSummary && !summaryProof)) {
                    return refused(3, "The intended split post lacks one independent top author row.");
                }
                if (card.querySelector("article") || Array.from(anchors).some(anchor => {
                    if (!card.contains(anchor)) return false;
                    const target = postRoute(anchor.href);
                    return target && (target.shortcode !== route.shortcode || (target.owner && target.owner.toLowerCase() !== owner));
                })) return refused(4, "The intended split post contains conflicting post evidence.");
                const strictSummary = usesSummary && strictSummaryLinks;
                const needsPublication = explicit || sponsored || (strictSummary && (attribution.link || retainedPair));
                const publication = needsPublication ? originalPublication(card, route, owner, null) : null;
                if (needsPublication && (!publication || (retainedPair && publication !== association.published_at_utc))) {
                    return refused(4, "The intended split post contains conflicting post evidence.");
                }
                // A primary-author row proves only the owner named by the timed
                // permalink. Only a retained association can map to a coauthor.
                const coauthored = (explicit || strictSummary) && retainedPair;
                candidates.set(card, { scope: left, owner: coauthored ? expectedCoauthor : owner,
                    ...(coauthored ? { coauthored: true, association } : {}),
                    authorProof: { card, row, name, avatars: images,
                        action: usesSummary ? summaryAction : null,
                        publication, sponsored,
                        ...(summaryProof?.textBounds ? { summaryTextBounds: summaryProof.textBounds } : {}),
                        ...(strictSummary && attribution.link ? { attribution: attribution.link } : {}),
                        ...(explicit ? { coauthor: explicit.last, coauthorName: explicit.other, nameRow: explicit.nameRow,
                            attribution: explicit.attribution } : {}) } });
                found = true;
                break;
            }
            if (!found) return refused(5, "Cannot identify the intended split post's fixed card boundary.");
        }
        count("scopeSplitCandidates", candidates.size);
        if (candidates.size !== 1) return refused(6, "More than one intended split post card is plausible.");
        count("scopeSplitAccepted", 1);
        return candidates.values().next().value;
    }

