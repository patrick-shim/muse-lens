(() => {
  const expectedProfile = __PROFILE__;
  const requestedY = __TARGET_Y__;
  try {
__PROFILE_ROUTE_GUARD_HELPER__
    const guarded = exactProfileRoot(expectedProfile);
    if (guarded.kind !== 'profile') return guarded.kind;
    const scrolling = document.scrollingElement;
    const viewport = Number(window.innerHeight);
    const height = Number(scrolling?.scrollHeight);
    const observedY = Number(window.scrollY);
    if (!scrolling || !Number.isFinite(viewport) || viewport <= 0 ||
        !Number.isFinite(height) || height < 0 ||
        !Number.isFinite(observedY) || !Number.isFinite(requestedY) ||
        requestedY < 0 || requestedY > 1e12) return 'loading';
    const maxScroll = Math.max(0, height - viewport);
    const startY = Math.min(maxScroll, Math.max(0, observedY));
    const targetY = Math.min(maxScroll, requestedY);
    if (Math.abs(targetY - startY) <= 1) return 'edge';
    // A previously visited position is only a scrolling hint. The engine must
    // reconcile this mutation and separately find/hit-test the exact post link.
    window.scrollTo({top: targetY, behavior:'auto'});
    return 'scrolled';
  } catch (_) {
    return 'loading';
  }
})()
