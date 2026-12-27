(() => {
  const expectedProfile = __PROFILE__;
  try {
__PROFILE_ROUTE_GUARD_HELPER__
    const guarded = exactProfileRoot(expectedProfile);
    if (guarded.kind !== 'profile') return guarded.kind;
    const scrolling = document.scrollingElement;
    const startY = Number(window.scrollY);
    if (!scrolling || !Number.isFinite(startY)) return 'loading';
    if (startY <= 1) return 'top';
    window.scrollTo({top:0, behavior:'auto'});
    return 'reset';
  } catch (_) {
    return 'loading';
  }
})()
