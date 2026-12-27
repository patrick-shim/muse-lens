(() => {
  const expectedProfile = __PROFILE__;
  const viewportFraction = __VIEWPORT_FRACTION__;
  try {
__PROFILE_ROUTE_GUARD_HELPER__
    const guarded = exactProfileRoot(expectedProfile);
    if (guarded.kind !== 'profile') return guarded.kind;
    const scrolling = document.scrollingElement;
    const viewport = Number(window.innerHeight);
    if (!scrolling || !Number.isFinite(viewport) || viewport <= 0) return 'loading';
    const maxScroll = Math.max(0, Number(scrolling.scrollHeight) - viewport);
    const startY = Math.min(maxScroll, Math.max(0, Number(window.scrollY) || 0));
    if (!Number.isFinite(maxScroll) || !Number.isFinite(startY)) return 'loading';
    if (startY >= maxScroll - 1) return 'bottom';
    const targetY = Math.min(maxScroll, startY + viewport * viewportFraction);
    if (!Number.isFinite(targetY) || targetY <= startY) return 'loading';
    window.scrollTo({top: targetY, behavior: 'smooth'});
    return 'scrolled';
  } catch (_) {
    return 'loading';
  }
})()
