// Making a Trezor bootloader that is not published (src/firmware/index.js,
// `derivedBootloader`): `wltemu_derive_bootloader` (src/wasm.rs) runs the
// release that installs it for up to 10 s of virtual time, synchronously,
// so it gets a worker of its own and the page stays responsive.
//
// The page posts { module, model, version, installer, base } and gets back
// { bytes } or { error }.

const utf8 = new TextDecoder();
const enc = new TextEncoder();

// The module's imports: a scenario run's host calls (src/wasm/scenarios.rs),
// which this call never makes; they only have to exist.
const NO_HOST = {
  wltemu_host: {
    event() {},
    done() {},
    frame() {},
    file() {},
    now: () => performance.now(),
    post: () => -1,
    take() {},
    prefix_keep() {},
  },
};

self.onmessage = async ({ data }) => {
  try {
    const e = (await WebAssembly.instantiate(data.module, NO_HOST)).exports;
    const put = (bytes) => {
      const p = e.wltemu_alloc(bytes.length);
      new Uint8Array(e.memory.buffer, p, bytes.length).set(bytes);
      return [p, bytes.length];
    };
    const args = [enc.encode(data.model), enc.encode(data.version), data.installer, data.base].flatMap(put);
    const ok = e.wltemu_derive_bootloader(...args);
    const len = e.wltemu_result_len();
    const out = new Uint8Array(e.memory.buffer, e.wltemu_result_ptr(), len).slice();
    if (ok) postMessage({ bytes: out }, [out.buffer]);
    else postMessage({ error: JSON.parse(utf8.decode(out)).error });
  } catch (err) {
    postMessage({ error: `the emulator stopped: ${err.message}` });
  }
};
