    function visibleDialogs() {
        const dialogs = document.querySelectorAll("[role='dialog']");
        return dialogs.length <= 16 ? Array.from(dialogs).filter(visible) : null;
    }

    function collaboratorSummary(article, route, originalOwner, diagnostics = null) {
        const record = code => {
            if (diagnostics) {
                try { diagnostics.scopeSemanticSummaryRefusal = code; } catch (_) { /* Optional snapshot sink. */ }
            }
        };
        const refused = code => { record(code); return null; };
        if (article.tagName !== "ARTICLE") return refused(2);
        if (typeof originalOwner !== "string" || !/^[a-z0-9._]{1,30}$/.test(originalOwner) ||
            reservedProfiles.has(originalOwner)) return refused(3);
        const postDialog = article.closest("[role='dialog']"), dialogs = visibleDialogs();
        if (!postDialog) return refused(4);
        if (!dialogs) return refused(5);
        if (dialogs.length !== 1 || dialogs[0] !== postDialog) return refused(6);
        const headers = article.querySelectorAll("header");
        if (headers.length > 16) return refused(7);
        const renderedHeaders = Array.from(headers).filter(header => belongsToPostScope(header, article) && rendered(header));
        if (renderedHeaders.length !== 1) return refused(8);
        const header = renderedHeaders[0];
        if (header.querySelectorAll("*").length > 128) return refused(9);
        let name = null, action = null, others = 0, hasAttribution = false;
        for (const link of header.querySelectorAll("a[href]")) {
            if (!rendered(link)) continue;
            if (!belongsToPostScope(link, article)) return refused(10);
            if (link.href.length > 2048) return refused(11);
            if (link.closest("[aria-disabled='true'],[disabled]")) return refused(12);
            const url = instagramURL(link.href), label = (link.innerText || "").trim();
            if (!url) return refused(13);
            if (url.origin !== route.url.origin) return refused(14);
            if (label.length > 40) return refused(15);
            const role = link.getAttribute("role");
            if (/^\/(?:explore\/locations|reels\/audio)\/[0-9]{1,24}\/$/.test(url.pathname)) {
                // Attribution is excluded from author, publication and action proof.
                if (hasAttribution) return refused(16);
                if (url.href !== url.origin + url.pathname) return refused(17);
                if (role !== null && role !== "link") return refused(18);
                if (link.querySelector("img,video,time,button,[role='button'],a[href]")) return refused(19);
                hasAttribution = true;
                continue;
            }
            const profile = /^\/([A-Za-z0-9._]{1,30})\/?$/.exec(url.pathname)?.[1]?.toLowerCase();
            if (profile === originalOwner) {
                if (!label && link.querySelector("img") && !link.querySelector("video,time,button,[role='button'],a[href]")) continue;
                if (name) return refused(20);
                if (label.toLowerCase() !== originalOwner) return refused(21);
                if (link.querySelector("img,video,time")) return refused(22);
                if (!visiblePoint(link)) return refused(23);
                name = link;
                continue;
            }
            const count = /^(?:외\s+([1-9][0-9]?)\s*명|and\s+([1-9][0-9]?)\s+others?)$/i.exec(label);
            const target = postRoute(link.href);
            if (action) return refused(24);
            if (!count) return refused(25);
            if (!target) return refused(26);
            if (target.shortcode !== route.shortcode) return refused(27);
            if (target.owner && target.owner.toLowerCase() !== originalOwner) return refused(28);
            if (role !== null && role !== "link") return refused(29);
            if (link.target && link.target !== "_self") return refused(30);
            if (link.hasAttribute("download")) return refused(31);
            if (link.querySelector("img,video,time,button,[role='button'],a[href]")) return refused(32);
            if (!visiblePoint(link)) return refused(33);
            action = link;
            others = Number(count[1] || count[2]);
        }
        if (!name) return refused(34);
        if (!action) return refused(35);
        const anchors = article.querySelectorAll("a[href]");
        if (anchors.length > 512) return refused(36);
        for (const anchor of anchors) {
            if (!belongsToPostScope(anchor, article) || !rendered(anchor)) continue;
            const target = postRoute(anchor.href);
            if (target?.shortcode !== route.shortcode) continue;
            if (target.url.origin !== route.url.origin) return refused(37);
            if (target.owner && target.owner.toLowerCase() !== originalOwner) return refused(38);
        }
        const timeFacts = diagnostics ? {} : null;
        const publishedAt = originalPublication(article, route, originalOwner, article, timeFacts);
        if (publishedAt) {
            record(1);
            return { postDialog, action, others, originalOwner, publishedAt };
        }
        if (!timeFacts) return null;
        const mask = timeFacts.scopeSplitPublicationMask || 0;
        if (mask & 1) return refused(39); // Raw or eligible time cap.
        if (mask & 2) return refused(40); // Invalid publication instant.
        if (mask & 4) return refused(41); // Conflicting timed permalink owner.
        if (timeFacts.scopeSplitPublicationTimes === 0) return refused(42);
        if (mask & 8) {
            if (timeFacts.scopeSplitPublicationPermalinks > 1) return refused(48);
            if (mask & 32) return refused(43); // Excluded container.
            if (mask & 64) return refused(44); // Nested article.
            if (mask & 128) return refused(45); // Unrendered time or link.
            if (mask & 256) return refused(46); // Other post or unlinked time.
            return refused(47); // No original-prefixed permalink.
        }
        if (mask & 16) return refused(timeFacts.scopeSplitPublicationInstants > 1 ? 50 : 49);
        return refused(51);
    }

    function collaboratorPopup(postDialog, diagnostics = null) {
        const refused = code => {
            if (diagnostics) diagnostics.scopeCollaboratorPopupRefusal = code;
            return null;
        };
        const dialogs = visibleDialogs();
        if (!dialogs) return refused(2);
        const others = dialogs.filter(dialog => dialog !== postDialog);
        if (others.length !== 1) return refused(4);
        const popup = others[0];
        if (popup.contains(postDialog) || popup.querySelector("article")) return refused(5);
        if (popup.querySelectorAll("*").length > 512) return refused(6);
        const headings = Array.from(popup.querySelectorAll("h1,h2,h3,h4,h5,h6,[role='heading']"))
            .filter(heading => heading.closest("[role='dialog']") === popup && rendered(heading));
        const title = (headings[0]?.getAttribute("aria-label") || headings[0]?.innerText || "").trim();
        if (headings.length !== 1) return refused(7);
        if (!["Collaborators", "공동 작업자", "공동 작업자 목록"].includes(title)) return refused(8);
        if (diagnostics) diagnostics.scopeCollaboratorPopupRefusal = 1;
        return popup;
    }

    function collaboratorCloseLabel(control) {
        const icons = control.querySelectorAll("svg[aria-label]");
        const label = (control.getAttribute("aria-label") || (control.innerText || "").trim() ||
            (icons.length === 1 ? icons[0].getAttribute("aria-label") : "") || "").trim();
        return ["Close", "Close dialog", "닫기", "대화 상자 닫기"].includes(label);
    }

    function collaboratorClose(popup, diagnostics = null) {
        let refusal = 2;
        const controls = Array.from(popup.querySelectorAll("button,[role='button']")).filter(control => {
            if (control.closest("[role='dialog']") !== popup) return false;
            if (control.closest("[aria-disabled='true'],[disabled],a[href],form") || control.querySelector("button,[role='button'],a[href]")) {
                if (diagnostics && collaboratorCloseLabel(control)) refusal = Math.max(refusal, 3);
                return false;
            }
            if (!visiblePoint(control)) {
                if (diagnostics && collaboratorCloseLabel(control)) refusal = 4;
                return false;
            }
            return collaboratorCloseLabel(control);
        });
        if (diagnostics) diagnostics.scopeCollaboratorCloseRefusal = controls.length === 1 ? 1 : controls.length > 1 ? 5 : refusal;
        return controls.length === 1 ? controls[0] : null;
    }

    function collaboratorParticipantEvidence(popup, route, diagnostics = null) {
        const profiles = new Set(), renderedNames = new Set();
        const hitNames = diagnostics ? new Set() : null;
        const record = code => {
            if (!diagnostics) return;
            diagnostics.scopeCollaboratorParticipantRefusal = code;
            diagnostics.scopeCollaboratorProfiles = Math.min(100, profiles.size);
            diagnostics.scopeCollaboratorRenderedNames = Math.min(100, renderedNames.size);
            diagnostics.scopeCollaboratorHitNames = Math.min(100, hitNames.size);
        };
        const refused = code => { record(code); return null; };
        for (const link of popup.querySelectorAll("a[href]")) {
            if (!rendered(link)) continue;
            if (link.closest("[role='dialog']") !== popup) return refused(2);
            if (link.href.length > 2048) return refused(3);
            if (link.closest("[aria-disabled='true'],[disabled]")) return refused(4);
            const url = instagramURL(link.href);
            const profile = url?.origin === route.url.origin &&
                /^\/([A-Za-z0-9._]{1,30})\/?$/.exec(url.pathname)?.[1]?.toLowerCase();
            if (!profile || reservedProfiles.has(profile)) return refused(5);
            profiles.add(profile);
            const label = link.innerText || "";
            if (label.length <= 30 && label.trim().toLowerCase() === profile) {
                // Participant identity is a read of rendered profile links.
                renderedNames.add(profile);
                if (hitNames && visiblePoint(link)) hitNames.add(profile);
            }
        }
        record(1);
        return { profiles, renderedNames };
    }

    function collaboratorParticipants(popup, route, summary, selectedOwner, diagnostics = null) {
        const evidence = collaboratorParticipantEvidence(popup, route, diagnostics);
        if (!evidence) return false;
        const { profiles, renderedNames } = evidence;
        return profiles.size === summary.others + 1 && profiles.has(summary.originalOwner) &&
            profiles.has(selectedOwner) && renderedNames.size === profiles.size;
    }

    function collaboratorPopupDiagnostics(route, diagnostics) {
        if (route.owner || !instagramHosts.includes(route.url.hostname)) return;
        try {
            const dialogs = document.querySelectorAll("[role='dialog']");
            if (dialogs.length < 2) return;
            diagnostics.scopeCollaboratorPopupRefusal = 99;
            if (dialogs.length > 16) { diagnostics.scopeCollaboratorPopupRefusal = 2; return; }
            // A hidden retained article identifies only the diagnostic reference.
            // It cannot supply ownership, participant count or action authority.
            let postDialog = null;
            for (const dialog of dialogs) {
                const articles = dialog.querySelectorAll("article");
                if (articles.length > 16) { diagnostics.scopeCollaboratorPopupRefusal = 3; return; }
                for (const article of articles) {
                    if (article.closest("[role='dialog']") !== dialog || article.parentElement.closest("article")) continue;
                    const anchors = article.querySelectorAll("a[href]");
                    if (anchors.length > 512) { diagnostics.scopeCollaboratorPopupRefusal = 3; return; }
                    const exact = Array.from(anchors).some(anchor => {
                        if (!belongsToPostScope(anchor, article) || anchor.href.length > 2048) return false;
                        const target = postRoute(anchor.href);
                        return target?.shortcode === route.shortcode && target.url.origin === route.url.origin;
                    });
                    if (!exact) continue;
                    if (postDialog) { diagnostics.scopeCollaboratorPopupRefusal = 3; return; }
                    postDialog = dialog;
                }
            }
            if (!postDialog) { diagnostics.scopeCollaboratorPopupRefusal = 3; return; }
            const popup = collaboratorPopup(postDialog, diagnostics);
            if (!popup) return;
            diagnostics.scopeCollaboratorCloseRefusal = 99;
            try { collaboratorClose(popup, diagnostics); } catch (_) { /* Optional snapshot observation. */ }
            diagnostics.scopeCollaboratorParticipantRefusal = 99;
            try { collaboratorParticipantEvidence(popup, route, diagnostics); } catch (_) { /* Optional snapshot observation. */ }
        } catch (_) {
            diagnostics.scopeCollaboratorPopupRefusal = 99;
        }
    }

    async function transportResolveCollaborators(shortcode, selectedOwner, diagnose = false, deadlineUnixMs = null) {
        const diagnostics = diagnose === true ? {
            scopeCollaboratorPopupRefusal: 0, scopeCollaboratorCloseRefusal: 0,
            scopeCollaboratorProfiles: 0, scopeCollaboratorRenderedNames: 0, scopeCollaboratorHitNames: 0
        } : diagnose === "managed" ? {scopeCollaboratorPopupRefusal: 0} : null;
        const manualDiagnostics = diagnose === true ? diagnostics : null;
        const began = performance.now();
        const wallStart = Date.now();
        const reply = (result, stage) => {
            if (!diagnostics) return JSON.stringify(result);
            if (diagnose === "managed") {
                return JSON.stringify({...result, diagnostics:{stage, popup:diagnostics.scopeCollaboratorPopupRefusal}});
            }
            const elapsed = performance.now() - began;
            return JSON.stringify({...result, diagnostics:{stage,
                popup:diagnostics.scopeCollaboratorPopupRefusal, close:diagnostics.scopeCollaboratorCloseRefusal,
                profiles:diagnostics.scopeCollaboratorProfiles, renderedNames:diagnostics.scopeCollaboratorRenderedNames,
                hitNames:diagnostics.scopeCollaboratorHitNames,
                elapsedMs:Number.isFinite(elapsed) ? Math.round(Math.max(0, Math.min(10000, elapsed))) : 0}});
        };
        const missing = stage => reply({kind:"missing"}, stage);
        const wrongPage = stage => reply({kind:"wrong_page"}, stage);
        const route = postRoute(location.href);
        if (!route || route.owner || route.shortcode !== shortcode || !/^[A-Za-z0-9_-]{1,64}$/.test(shortcode) ||
            !instagramHosts.includes(route.url.hostname)) return wrongPage("route_invalid");
        if (typeof selectedOwner !== "string" || !/^[a-z0-9._]{1,30}$/.test(selectedOwner) || reservedProfiles.has(selectedOwner)) return missing("selected_invalid");
        if (deadlineUnixMs === null ? diagnose === "managed" :
            !Number.isSafeInteger(deadlineUnixMs) || deadlineUnixMs <= wallStart || deadlineUnixMs - wallStart > 600000) {
            return missing("preclose_deadline");
        }
        const commandEnd = began + Math.min(6000, deadlineUnixMs === null ? Infinity : deadlineUnixMs - wallStart);
        const remaining = () => Math.min(commandEnd - performance.now(),
            deadlineUnixMs === null ? Infinity : deadlineUnixMs - Date.now());
        const closeReserve = 1350;
        const pause = async (deadline, reserve = 0) => {
            const delay = Math.min(75, deadline - performance.now(), remaining() - reserve);
            if (delay > 0) await new Promise(resolve => setTimeout(resolve, delay));
        };
        const page = document, href = location.href;
        const samePage = () => document === page && location.href === href;
        let failure = "preflight_error";
        const readPopup = postDialog => {
            failure = "popup_read_error";
            if (diagnostics) diagnostics.scopeCollaboratorPopupRefusal = 99;
            if (manualDiagnostics) {
                manualDiagnostics.scopeCollaboratorCloseRefusal = 0;
                manualDiagnostics.scopeCollaboratorProfiles = 0;
                manualDiagnostics.scopeCollaboratorRenderedNames = 0;
                manualDiagnostics.scopeCollaboratorHitNames = 0;
            }
            return collaboratorPopup(postDialog, diagnostics);
        };
        const readClose = popup => {
            failure = "close_read_error";
            if (manualDiagnostics) manualDiagnostics.scopeCollaboratorCloseRefusal = 99;
            return collaboratorClose(popup, manualDiagnostics);
        };
        try {
            if (blockingSurface(route.url)) return missing("preflight_blocked");
            const active = activePost(route, null, null, null, false);
            if (!active.scope || active.reason || !active.owner || active.owner === selectedOwner) return missing("preflight_scope");
            failure = "summary_read_error";
            const summary = collaboratorSummary(active.scope, route, active.owner);
            if (!summary) return missing("summary_refused");
            if (!samePage()) return missing("summary_route_changed");
            if (!visiblePoint(summary.action)) return missing("summary_hit_failed");
            const changedWrapper = () => manualDiagnostics && active.scope.isConnected && summary.postDialog.isConnected &&
                active.scope.closest("[role='dialog']") !== summary.postDialog;
            const openDeadline = performance.now() + 4000;
            failure = "summary_click_error";
            if (remaining() <= closeReserve) return missing("preclose_deadline");
            summary.action.click();
            let opened = null;
            let participantsReady = false;
            for (let poll = 0; poll < 54 && performance.now() < openDeadline && remaining() > closeReserve; poll++) {
                if (!samePage()) return wrongPage("open_route_changed");
                if (!active.scope.isConnected) return missing("open_article_detached");
                if (!summary.postDialog.isConnected) return missing("open_dialog_detached");
                const popup = readPopup(summary.postDialog);
                if (opened && opened !== popup) return missing(changedWrapper() ? "preclose_article_moved" : popup ? "popup_replaced" : "popup_lost");
                if (popup) {
                    opened = popup;
                    if (readClose(popup) && collaboratorParticipants(popup, route, summary, selectedOwner, manualDiagnostics) &&
                        performance.now() < openDeadline && remaining() > closeReserve) {
                        participantsReady = true;
                        break;
                    }
                }
                await pause(openDeadline, closeReserve);
            }
            if (!samePage()) return wrongPage("open_route_changed");
            if (remaining() <= 0) return missing("preclose_deadline");
            if (!opened) return missing(changedWrapper() ? "preclose_article_moved" : "popup_not_recognized");
            if (!active.scope.isConnected) return missing("preclose_article_detached");
            if (!summary.postDialog.isConnected) return missing("preclose_dialog_detached");
            if (active.scope.closest("[role='dialog']") !== summary.postDialog) return missing("preclose_article_moved");
            const popup = readPopup(summary.postDialog);
            if (popup !== opened) return missing(popup ? "preclose_popup_replaced" : "preclose_popup_lost");
            if (blockingSurface(route.url)) return missing("preclose_blocked");
            const close = readClose(opened);
            if (!close) return missing("close_refused");
            const participantsCurrent = collaboratorParticipants(opened, route, summary, selectedOwner, manualDiagnostics);
            const participantProof = participantsReady && participantsCurrent;
            failure = "close_click_error";
            if (remaining() <= 0) return missing("preclose_deadline");
            close.click();

            const closeDeadline = performance.now() + 1200;
            failure = "after_close_read_error";
            for (let poll = 0; poll < 16 && performance.now() < closeDeadline && remaining() > 0; poll++) {
                if (!samePage()) return wrongPage("close_route_changed");
                if (!active.scope.isConnected) return missing("close_article_detached");
                if (!summary.postDialog.isConnected) return missing("close_dialog_detached");
                const dialogs = visibleDialogs();
                if (!dialogs || dialogs.some(dialog => dialog !== summary.postDialog && dialog !== opened)) return missing("after_close_blocked");
                if (!rendered(opened) && dialogs.length === 1 && dialogs[0] === summary.postDialog) {
                    if (!participantProof) return missing("participants_refused");
                    if (blockingSurface(route.url)) return missing("after_close_blocked");
                    const fresh = activePost(route, null, null, null, false);
                    if (fresh.scope !== active.scope || fresh.reason || fresh.owner !== summary.originalOwner) return missing("after_close_scope");
                    const restored = collaboratorSummary(fresh.scope, route, fresh.owner);
                    if (!restored || restored.postDialog !== summary.postDialog || restored.others !== summary.others ||
                        restored.publishedAt !== summary.publishedAt) return missing("after_close_summary");
                    if (remaining() <= 0 || performance.now() >= closeDeadline) return missing("after_close_deadline");
                    return reply({kind:"association", association:{v:1, profile:selectedOwner, shortcode,
                        original_author:summary.originalOwner, published_at_utc:summary.publishedAt}}, "resolved");
                }
                await pause(closeDeadline);
            }
            return missing("after_close_deadline");
        } catch (_) {
            return samePage() ? missing(failure) : wrongPage(failure);
        }
    }

