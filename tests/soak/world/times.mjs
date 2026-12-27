// How long the steps of the photos took, from the lines the engine writes into the logs of the app.

const middle = (values) => values.toSorted((a, b) => a - b)[Math.floor(values.length / 2)];

/** One line for every step: how many photos, the middle and the longest time. */
export function times(entries) {
  const steps = new Map();
  for (const { fields } of entries) {
    if (fields?.code !== 'activity' || !/^Slide \d+: time /.test(fields.message)) continue;
    for (const [, step, ms] of fields.message.matchAll(/(\w+)_ms=(\d+)/g)) steps.set(step, [...(steps.get(step) ?? []), Number(ms)]);
  }
  return [...steps].map(([step, all]) => `${step}: ${all.length} photos, middle ${middle(all)} ms, longest ${Math.max(...all)} ms`);
}
