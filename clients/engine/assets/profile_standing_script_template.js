(() => {
  // Why a profile shows no posts, told by what the page itself says. Read only after its list
  // could not be read. What is not said for certain stays unknown.
  const expectedProfile = __PROFILE__;
  const route = location.pathname.match(/^\/([A-Za-z0-9._]{1,30})\/?$/);
  if (!route || route[1].toLowerCase() !== expectedProfile) return 'unknown';
  const root = document.querySelector('main') || document.body;
  if (!root || root.querySelector('a[href*="/p/"], a[href*="/reel/"]')) return 'unknown';
  // The words of the owner of the profile stand in its header and prove nothing.
  const said = Array.from(root.querySelectorAll('h1, h2, h3, span, div, p')).filter(element => {
    if (element.closest('header, nav, footer, aside')) return false;
    const { width, height } = element.getBoundingClientRect();
    return width > 0 && height > 0 && getComputedStyle(element).visibility === 'visible';
  }).map(element => (element.innerText || '').replace(/\s+/g, ' ').trim()).filter(text => text.length <= 200);
  const says = words => said.some(text => words.test(text));
  if (says(/^(비공개 (계정|프로필)입니다|this (account|profile) is private)/i)) return 'private';
  if (performance.getEntriesByType('navigation')[0]?.responseStatus === 404 ||
      says(/(페이지|프로필)를?을? 사용할 수 없습니다|(page|profile) isn['’]t available/i)) return 'gone';
  return 'unknown';
})()
