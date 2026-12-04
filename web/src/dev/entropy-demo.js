// Synthetic TRNG counters for working on EntropyLeds before a board boots.
// Loaded only by `vite dev` with `?entropy-demo`; never part of a build.
export function start(getModel, set) {
  let counts = null;
  let id = null;
  setInterval(() => {
    const m = getModel();
    if (!m) return;
    if (m.id !== id) {
      id = m.id;
      counts = m.entropy.map(() => ({ draws: 0, delivered: 0, internal: 0 }));
    }
    counts = counts.map((c, i) => {
      const n = { ...c };
      // The MCU RNG is read in bursts of 4-byte words; SEs answer 32 bytes
      // now and then, and sometimes burn randomness internally (keygen).
      if (i === 0 && Math.random() < 0.3) { n.draws += 1; n.delivered += 4 * (1 + ((Math.random() * 8) | 0)); }
      if (i > 0 && Math.random() < 0.06) { n.draws += 1; n.delivered += 32; }
      if (i > 0 && Math.random() < 0.03) { n.draws += 1; n.internal += 32; }
      return n;
    });
    set(counts);
  }, 120);
}
