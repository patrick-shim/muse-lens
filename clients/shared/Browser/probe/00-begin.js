(() => {
    "use strict";

    // The addresses of Instagram that this script knows. Nothing below spells them out.
    const instagramDomain = "instagram.com";
    const instagramHosts = [`www.${instagramDomain}`, instagramDomain];
    const instagramOrigin = `https://${instagramHosts[0]}`;
    const inboxLinks = `a[href="/direct/inbox/"], a[href="${instagramOrigin}/direct/inbox/"]`;

    const postPath = /^\/(?:(?<owner>[A-Za-z0-9._]+)\/)?(?<kind>p|reel|tv)\/(?<code>[A-Za-z0-9_-]+)\/?$/;
    const reservedProfiles = new Set(["accounts", "challenge", "checkpoint", "direct", "explore", "reels", "p", "reel", "tv"]);
    const excludedContainers = "header, footer, nav, aside, [role='navigation']";
    const videoPlayerSelector = "[role='group'][aria-label='Video player']";
    const mediaNotReadyReason = "No ready, unobscured post media is visible.";

