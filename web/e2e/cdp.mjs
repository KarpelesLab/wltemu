// A minimal Chrome DevTools Protocol client: no dependency beyond Node's own
// WebSocket (Node >= 22) and a Chrome or Chromium already on the machine.
//
//   const b = await Browser.launch();        // headless, throwaway profile
//   const p = await b.page(url);             // a tab, navigated
//   await p.eval("document.title");          // Runtime.evaluate, awaited
//   await p.until("!!document.querySelector('.x')", "the x", 10_000);
//   await p.setFiles("input[type=file]", ["/path/to/file"]);
//   await b.close();

import { spawn } from "node:child_process";
import { existsSync, mkdtempSync, readFileSync, rmSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";

const CANDIDATES = [
  process.env.CHROME,
  "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
  "/Applications/Chromium.app/Contents/MacOS/Chromium",
  "/Applications/Google Chrome Canary.app/Contents/MacOS/Google Chrome Canary",
  "/usr/bin/google-chrome",
  "/usr/bin/google-chrome-stable",
  "/usr/bin/chromium",
  "/usr/bin/chromium-browser",
];

/** The Chrome to drive (`$CHROME` first), or null. */
export function findChrome() {
  return CANDIDATES.find((p) => p && existsSync(p)) ?? null;
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

class Conn {
  #seq = 0;
  #pending = new Map();
  #handlers = new Map();

  constructor(ws) {
    this.ws = ws;
    ws.addEventListener("message", (ev) => {
      const m = JSON.parse(ev.data);
      if (m.id !== undefined) {
        const p = this.#pending.get(m.id);
        if (!p) return;
        this.#pending.delete(m.id);
        m.error ? p.reject(new Error(`${p.method}: ${m.error.message}`)) : p.resolve(m.result);
      } else {
        for (const fn of this.#handlers.get(m.method) ?? []) fn(m.params);
      }
    });
    ws.addEventListener("close", () => {
      for (const p of this.#pending.values()) p.reject(new Error("DevTools connection closed"));
      this.#pending.clear();
    });
  }

  static open(url) {
    return new Promise((resolve, reject) => {
      const ws = new WebSocket(url);
      ws.addEventListener("open", () => resolve(new Conn(ws)));
      ws.addEventListener("error", () => reject(new Error(`cannot reach ${url}`)));
    });
  }

  send(method, params = {}) {
    const id = ++this.#seq;
    this.ws.send(JSON.stringify({ id, method, params }));
    return new Promise((resolve, reject) => this.#pending.set(id, { resolve, reject, method }));
  }

  on(method, fn) {
    if (!this.#handlers.has(method)) this.#handlers.set(method, []);
    this.#handlers.get(method).push(fn);
  }

  close() {
    this.ws.close();
  }
}

export class Page {
  /** Console lines and uncaught exceptions, for the report of a failure. */
  console = [];

  constructor(conn, port) {
    this.c = conn;
    this.port = port;
    conn.on("Runtime.consoleAPICalled", (p) =>
      this.console.push(`[${p.type}] ${p.args.map((a) => a.value ?? a.description ?? "").join(" ")}`),
    );
    conn.on("Runtime.exceptionThrown", (p) =>
      this.console.push(`[exception] ${p.exceptionDetails.exception?.description ?? p.exceptionDetails.text}`),
    );
  }

  async goto(url) {
    const loaded = new Promise((r) => this.c.on("Page.loadEventFired", r));
    await this.c.send("Page.navigate", { url });
    await loaded;
  }

  /** Evaluate `expr` in the page (promises awaited); its value, by JSON. */
  async eval(expr) {
    const r = await this.c.send("Runtime.evaluate", { expression: expr, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) {
      throw new Error(`${expr.slice(0, 120)}: ${r.exceptionDetails.exception?.description ?? r.exceptionDetails.text}`);
    }
    return r.result.value;
  }

  /** Poll `expr` until it is truthy; its value. Fails after `ms` with `what`. */
  async until(expr, what, ms = 15_000) {
    const t0 = Date.now();
    let last;
    for (;;) {
      try {
        last = await this.eval(expr);
        if (last) return last;
      } catch (e) {
        last = e.message;
      }
      if (Date.now() - t0 > ms) throw new Error(`timed out after ${ms} ms waiting for ${what} (last: ${JSON.stringify(last)})`);
      await sleep(100);
    }
  }

  /** Give the file input matching `selector` these files (fires its change event). */
  async setFiles(selector, files) {
    const r = await this.c.send("Runtime.evaluate", { expression: `document.querySelector(${JSON.stringify(selector)})` });
    if (!r.result.objectId) throw new Error(`no element ${selector}`);
    await this.c.send("DOM.setFileInputFiles", { files, objectId: r.result.objectId });
  }

  /** Run `source` in every document this tab loads, before the page's own scripts. */
  async addInitScript(source) {
    await this.c.send("Page.addScriptToEvaluateOnNewDocument", { source });
  }

  /**
   * Answer the page's requests whose URL matches one of `patterns` (CDP
   * wildcards: `*`, `?`) with `answer(url)`: `{status, body, type}`, sent
   * with CORS open as a CDN's are; `null` lets the request through.
   * Requests the patterns do not match never pause.
   */
  async route(patterns, answer) {
    this.c.on("Fetch.requestPaused", async (p) => {
      const r = answer(p.request.url);
      if (!r) return this.c.send("Fetch.continueRequest", { requestId: p.requestId }).catch(() => {});
      await this.c
        .send("Fetch.fulfillRequest", {
          requestId: p.requestId,
          responseCode: r.status ?? 200,
          responseHeaders: [
            { name: "Access-Control-Allow-Origin", value: "*" },
            { name: "Content-Type", value: r.type ?? "application/octet-stream" },
          ],
          body: Buffer.from(r.body).toString("base64"),
        })
        .catch(() => {});
    });
    await this.c.send("Fetch.enable", { patterns: patterns.map((urlPattern) => ({ urlPattern })) });
  }

  /** Save downloads (`a.download`) into `dir`. */
  async downloadsTo(dir) {
    await this.c.send("Browser.setDownloadBehavior", { behavior: "allow", downloadPath: dir }).catch(() =>
      this.c.send("Page.setDownloadBehavior", { behavior: "allow", downloadPath: dir }),
    );
  }

  async screenshot() {
    const r = await this.c.send("Page.captureScreenshot", { format: "png" });
    return Buffer.from(r.data, "base64");
  }

  async close() {
    this.c.close();
  }
}

export class Browser {
  constructor(proc, port, profile) {
    this.proc = proc;
    this.port = port;
    this.profile = profile;
  }

  static async launch({ chrome = findChrome(), headless = true } = {}) {
    if (!chrome) throw new Error("no Chrome or Chromium found; set $CHROME");
    const profile = mkdtempSync(join(tmpdir(), "wltemu-e2e-"));
    const args = [
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-background-networking",
      "--disable-component-update",
      "--disable-sync",
      "--disable-extensions",
      "--disable-features=Translate,MediaRouter",
      "--window-size=1600,1200",
      "about:blank",
    ];
    if (headless) args.unshift("--headless=new");
    // CI containers often cannot give Chrome its sandbox.
    if (process.env.CI) args.unshift("--no-sandbox");
    const proc = spawn(chrome, args, { stdio: "ignore" });
    const portFile = join(profile, "DevToolsActivePort");
    const t0 = Date.now();
    while (!existsSync(portFile) || !readFileSync(portFile, "utf8").includes("\n")) {
      if (Date.now() - t0 > 20_000) throw new Error(`${chrome} did not open its DevTools port`);
      await sleep(50);
    }
    const port = Number(readFileSync(portFile, "utf8").split("\n")[0]);
    return new Browser(proc, port, profile);
  }

  /** A new tab at `url`. */
  async page(url) {
    const r = await fetch(`http://127.0.0.1:${this.port}/json/new?about:blank`, { method: "PUT" });
    const t = await r.json();
    const c = await Conn.open(t.webSocketDebuggerUrl);
    await Promise.all([c.send("Page.enable"), c.send("Runtime.enable"), c.send("DOM.enable")]);
    const p = new Page(c, this.port);
    if (url) await p.goto(url);
    return p;
  }

  async close() {
    this.proc.kill();
    await new Promise((r) => (this.proc.exitCode !== null ? r() : this.proc.once("exit", r)));
    // Chrome may still be flushing its profile for a moment.
    for (let i = 0; i < 10; i++) {
      try {
        rmSync(this.profile, { recursive: true, force: true });
        return;
      } catch {
        await sleep(200);
      }
    }
  }
}
