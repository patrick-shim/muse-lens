    // V2 session evidence is UI metadata only. It never broadens the legacy
    // ownership skip or acquisition predicates above.
    const membershipMainSelector = 'main,[role="main"]';
    // Existing absolute protocol ceiling, not a traversal or slide-selection rule.
    const membershipPermalinkSlideLimit = 10000;
    function membershipSessionSurface(origin) {
        const controls = document.querySelectorAll(inboxLinks);
        if (controls.length > 16) return { refusal:"ambiguous" };
        let refusal = "authentication";
        for (const link of controls) {
            const url = instagramURL(link.href);
            if (url?.origin !== origin || url.pathname !== "/direct/inbox/" ||
                link.closest('article,[role="dialog"]')) continue;
            if (!visible(link)) { refusal = "not_visible"; continue; }
            if (link.closest('[aria-busy="true"]')) { refusal = "busy"; continue; }
            const main = link.closest(membershipMainSelector);
            if (!main) return { link, navigation:null };
            const navigation = link.closest('nav,[role="navigation"]');
            if (!navigation || !main.contains(navigation) || navigation.closest('article,[role="dialog"]')) continue;
            if (!visible(navigation)) { refusal = "not_visible"; continue; }
            const nodes = document.createTreeWalker(navigation, NodeFilter.SHOW_ELEMENT);
            let count = 0, node;
            while ((node = nodes.nextNode()) && ++count <= 64) {
                if (node.matches('[aria-busy="true"]')) { refusal = "busy"; break; }
            }
            if (count > 64) { refusal = "ambiguous"; continue; }
            if (node) continue;
            return { link, navigation };
        }
        return { refusal };
    }

    // Metadata-only classification for an already registered unresolved member.
    // HTTP status is supplied solely by the host's exact fresh-network binding.
    // Neither outcome establishes membership or permits acquisition.
    function transportMembershipCheck(shortcode, owner, responseStatus) {
        const refuse = reason => ({kind:`membership_refusal_${reason}`});
        const observe = () => {
            const route = postRoute(location.href);
            if (!route || route.owner || route.url.origin !== instagramOrigin ||
                route.url.pathname !== `/p/${shortcode}/`) return refuse("scope_mismatch");
            const blocked = blockingSurface(route.url);
            if (blocked) return {kind:blocked.kind};
            if (document.readyState === "loading") return refuse("busy");
            const session = membershipSessionSurface(route.url.origin);
            if (session.refusal) return refuse(session.refusal);
            const candidates = document.querySelectorAll(membershipMainSelector);
            if (candidates.length > 16) return refuse("ambiguous");
            const mains = Array.from(candidates).filter(rendered);
            if (mains.length !== 1) return refuse(mains.length ? "ambiguous" : candidates.length ? "not_visible" : "missing_main");
            const main = mains[0];
            if (!visible(main)) return refuse("not_visible");
            if (main.closest('[aria-busy="true"]')) return refuse("busy");

            // Inspect a finite metadata surface, without reading media sources,
            // author identities, comments outside this main, or acquisition state.
            const walker = document.createTreeWalker(main, NodeFilter.SHOW_ELEMENT | NodeFilter.SHOW_TEXT);
            const words = [], permalinks = [], timestampPermalinks = [], headings = main.matches('h1,h2,[role="heading"],[role="alert"],[role="status"]') ? [main] : [];
            const koreanHomeActions = [];
            let count = 0, length = 0, times = 0, articles = 0, node;
            const excluded = 'nav,[role="navigation"],script,style,noscript,[aria-busy="true"]';
            while ((node = walker.nextNode())) {
                if (++count > 4096) return refuse("ambiguous");
                const element = node.nodeType === Node.ELEMENT_NODE ? node : node.parentElement;
                if (!element || element.closest(excluded) || !rendered(element)) continue;
                if (node.nodeType === Node.TEXT_NODE) {
                    const value = node.nodeValue || "";
                    if (value.length > 16384 || (length += value.length) > 16384) return refuse("ambiguous");
                    words.push(value);
                    continue;
                }
                if (node.tagName === "ARTICLE") articles++;
                if (node.tagName === "TIME" && publicationInstant(node.getAttribute("datetime"))) {
                    times++;
                    const anchor = node.closest("a[href]"), target = anchor && postRoute(anchor.href);
                    const href = anchor?.getAttribute("href") || "";
                    const query = href.includes("?") ? href.slice(href.indexOf("?")) : "";
                    // Only a rendered timestamp permalink may carry the one
                    // canonical carousel query. Generic queried links stay out.
                    if (target && target.url.origin === route.url.origin && target.shortcode === shortcode &&
                        !target.url.hash && /^\?img_index=[1-9][0-9]*$/.test(query) &&
                        Number(query.slice("?img_index=".length)) <= membershipPermalinkSlideLimit &&
                        !/[\u0000-\u0020\u007f]/.test(href) && main.contains(anchor) && rendered(anchor) &&
                        !node.closest(`${excludedContainers},[role="comment"],[role="listitem"],[role="dialog"],[aria-busy="true"]`) &&
                        !timestampPermalinks.some(entry => entry.element === anchor)) {
                        if (timestampPermalinks.length >= 128) return refuse("ambiguous");
                        timestampPermalinks.push({element:anchor, target, time:node, href, datetime:node.getAttribute("datetime")});
                    }
                }
                if (node.matches('h1,h2,[role="heading"],[role="alert"],[role="status"]')) headings.push(node);
                if (node.tagName === "A" && node.hasAttribute("href")) {
                    if (/^Instagram으로 돌아가기\.?$/.test((node.innerText || "").trim()) &&
                        instagramURL(node.href)?.href === route.url.origin + "/" && visible(node))
                        koreanHomeActions.push(node);
                    const target = postRoute(node.href);
                    if (target && target.url.origin === route.url.origin && !target.url.search && !target.url.hash) {
                        if (permalinks.length >= 128) return refuse("ambiguous");
                        permalinks.push({element:node, target});
                    }
                }
            }
            const metadata = words.join(" ").replace(/\s+/g," ").trim();
            if (!metadata || (!times && (metadata.length < 8 || !/[\p{L}\p{N}]/u.test(metadata)))) return refuse("missing_metadata");
            let marker = null, markerURL = "", markerTime = null, markerHref = "", markerDatetime = "", ogNode = null, ogURL = "";
            if (![200,404,410].includes(responseStatus)) return refuse("scope_mismatch");
            let kind = "membership_unverified";
            if ([404,410].includes(responseStatus)) {
                if (articles) return refuse("ambiguous");
                if (main.querySelector('[aria-busy="true"]')) return refuse("busy");
                kind = "membership_unavailable";
            } else {
                // A rendered status shell is not substantive post metadata,
                // even if Instagram wraps that shell in ARTICLE. Match only
                // explicit complete UI labels, never an incidental caption phrase.
                const loading = /^(?:loading(?:\s+(?:posts?|content|page))?\s*(?:\.{1,3}|…)?|(?:게시물(?:을)?\s*)?불러오는\s*중(?:입니다)?\s*(?:\.{1,3}|…)?|로딩(?:\s*중)?\s*(?:\.{1,3}|…)?)$/i;
                const error = /^(?:something went wrong[.!…]*|(?:could not|couldn't|unable to|failed to) load(?: (?:this )?(?:post|content|page))?[.!…]*|an? error occurred[.!…]*|문제가 발생했습니다[.!…]*|일시적인 오류가 발생했습니다[.!…]*)$/i;
                const surfaces = headings.filter(visible).map(heading => (heading.innerText || "").replace(/\s+/g," ").trim());
                if (loading.test(metadata) || surfaces.some(value => loading.test(value))) return refuse("busy");
                if (error.test(metadata) || surfaces.some(value => error.test(value))) return refuse("generic_error_surface");
                // A positive, explicit error surface is distinct from absent or
                // unreadable media. Ordinary captions cannot establish this.
                const unavailable = /^(?:sorry,? this page (?:(?:isn't|is not) available|is unavailable)\.?|this page (?:isn't|is not) available\.?|죄송합니다\.?\s*(?:이\s*)?페이지를 사용할 수 없습니다\.?|페이지를 사용할 수 없습니다\.?)$/i;
                const errorHeadings = headings.filter(heading => visible(heading) && unavailable.test((heading.innerText || "").replace(/\s+/g," ").trim()));
                const koreanUnavailable = koreanHomeActions.length === 1 &&
                    /^죄송합니다\s*\.\s*페이지를 사용할 수 없습니다\s*\.\s*클릭하신 링크가 잘못되었거나 페이지가 삭제되었습니다\s*\.\s*Instagram으로 돌아가기\s*\.?$/.test(metadata);
                if (!articles && (errorHeadings.length === 1 || koreanUnavailable) &&
                    !times && !permalinks.length && !timestampPermalinks.length &&
                    !main.querySelector('img,video,[aria-busy="true"]') && metadata.length <= 1024) {
                    kind = "membership_unavailable";
                    if (koreanUnavailable) {
                        marker = koreanHomeActions[0];
                        markerURL = marker.href;
                    }
                } else if (unavailable.test(metadata)) {
                    return refuse("generic_error_surface");
                }
            }
            if (kind === "membership_unverified") {
                const canonical = document.head?.querySelectorAll('link[rel~="canonical"]') || [];
                const openGraph = document.head?.querySelectorAll('meta[property="og:url"]') || [];
                if (canonical.length > 1 || openGraph.length > 1) return refuse("ambiguous");
                if (openGraph.length === 1) {
                    ogNode = openGraph[0];
                    const ogValue = ogNode.getAttribute("content") || "";
                    if (!ogValue || ogValue.length > 2048 || ogValue.trim() !== ogValue ||
                        !/^https:\/\//i.test(ogValue) || /[\u0000-\u0020\u007f?#]/.test(ogValue)) return refuse("scope_mismatch");
                    const target = postRoute(ogValue);
                    if (!target || target.shortcode !== shortcode || target.url.origin !== route.url.origin ||
                        target.url.search || target.url.hash) return refuse("scope_mismatch");
                    ogURL = target.url.href;
                }
                if (canonical.length === 1) {
                    const target = postRoute(canonical[0].href);
                    if (!target || target.shortcode !== shortcode || target.url.origin !== route.url.origin ||
                        target.url.search || target.url.hash) return refuse("scope_mismatch");
                    marker = canonical[0]; markerURL = target.url.href;
                } else {
                    if (permalinks.some(entry => entry.target.shortcode !== shortcode)) return refuse("ambiguous");
                    const exact = permalinks.filter(entry => entry.target.shortcode === shortcode);
                    const selected = exact[0] || timestampPermalinks[0];
                    if (selected) {
                        marker = selected.element;
                        markerURL = selected.time ? cleanURL(selected.target.url) : selected.target.url.href;
                        markerTime = selected.time || null;
                        markerHref = selected.href || "";
                        markerDatetime = selected.datetime || "";
                    } else if (ogNode) {
                        marker = ogNode; markerURL = ogURL;
                    } else return refuse("missing_exact_marker");
                }
            }
            return {kind, document, main, marker, markerURL, markerTime, markerHref, markerDatetime, metadata, ogNode, ogURL, sessionLink:session.link, sessionNavigation:session.navigation};
        };
        try {
            const first = observe();
            if (!["membership_unverified","membership_unavailable"].includes(first.kind)) return first.kind;
            return new Promise(resolve => setTimeout(() => {
                try {
                    const second = observe();
                    if (["login","challenge","restricted","unclear"].includes(second.kind)) { resolve(second.kind); return; }
                    resolve(second.kind === first.kind && second.document === first.document && second.main === first.main &&
                        second.marker === first.marker && second.markerURL === first.markerURL && second.metadata === first.metadata &&
                        second.markerTime === first.markerTime && second.markerHref === first.markerHref && second.markerDatetime === first.markerDatetime &&
                        second.ogNode === first.ogNode && second.ogURL === first.ogURL &&
                        second.sessionLink === first.sessionLink && second.sessionNavigation === first.sessionNavigation
                        ? first.kind : "membership_refusal_context_changed");
                } catch (_) { resolve("membership_refusal_context_changed"); }
            }, 250));
        } catch (_) { return "membership_refusal_context_changed"; }
    }

    function transportWorklistMedia(shortcode, owner) {
        return encodeMedia(transportObservation(shortcode, owner, false, null, true, { worklistPreflight: true }));
    }

    function encodeMedia(value) {
        // Preserve an owner mismatch so the engine's strict owner boundary
        // stops the command rather than treating it as a readiness deferral.
        if (value.kind === 'wrong_owner') {
            return JSON.stringify({kind:'photo', signature:'invalid-owner', next:false,
                nextCount:0, owners:[value.owner], url:'about:blank'});
        }
        delete value._control;
        return JSON.stringify(value);
    }

