export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

/** Asks again until there is an answer, and says what was missing when it never came. */
export async function until(what, seconds, probe, every = 500) {
  for (const end = Date.now() + seconds * 1000; ; await sleep(every)) {
    const found = await probe();
    if (found) return found;
    if (Date.now() > end) throw new Error(`${what} did not come within ${seconds} seconds`);
  }
}
