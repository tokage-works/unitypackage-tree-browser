// Talking to a page over the Chrome DevTools Protocol, without any
// dependency (Node 22 or later: WebSocket and fetch are built in), and a
// browser without a window to open pages in.
//
// Nothing here opens a window: a check that uses it never takes the
// keyboard from whatever the user is working in.
import { spawn } from "node:child_process";
import { createServer } from "node:http";
import { existsSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { extname, join, normalize, resolve, sep } from "node:path";

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

/**
 * Connects to a page behind a debugging port (a WebView2 started with
 * WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=<port>, or
 * a browser started with that argument).
 *
 * `ready` is an expression that is true once the page can be used; `pick`
 * chooses the page among the targets (the first http page by default).
 */
export async function connectPage(port, { ready = "document.readyState === 'complete'", pick, seconds = 20 } = {}) {
  const choose = pick ?? ((t) => t.type === "page" && t.url.startsWith("http"));
  let page;
  for (const until = Date.now() + seconds * 1000; Date.now() < until && !page; ) {
    try {
      const list = await (await fetch(`http://127.0.0.1:${port}/json`)).json();
      page = list.find(choose);
    } catch {
      // Not listening yet.
    }
    if (!page) await sleep(200);
  }
  if (!page) throw new Error("the debugging port did not answer with a page");
  const ws = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise((done, fail) => {
    ws.onopen = done;
    ws.onerror = () => fail(new Error("cannot connect to the page"));
  });
  let next = 1;
  const waiting = new Map();
  /** Exceptions nobody caught and what the page wrote with console.error. */
  const errors = [];
  ws.onmessage = (ev) => {
    const m = JSON.parse(ev.data);
    if (m.id && waiting.has(m.id)) {
      waiting.get(m.id)(m);
      waiting.delete(m.id);
    } else if (m.method === "Runtime.exceptionThrown") {
      errors.push(m.params.exceptionDetails.exception?.description ?? m.params.exceptionDetails.text);
    } else if (m.method === "Runtime.consoleAPICalled" && m.params.type === "error") {
      errors.push("console.error: " + m.params.args.map((a) => a.value ?? a.description ?? a.type).join(" "));
    }
  };
  const send = (method, params = {}) =>
    new Promise((done, fail) => {
      const id = next++;
      const timer = setTimeout(() => {
        waiting.delete(id);
        fail(new Error(`${method} timed out`));
      }, 15000);
      waiting.set(id, (m) => {
        clearTimeout(timer);
        m.error ? fail(new Error(m.error.message)) : done(m.result);
      });
      ws.send(JSON.stringify({ id, method, params }));
    });
  await send("Runtime.enable");
  /**
   * Runs an expression in the page and returns its value. A promise is
   * awaited: write `(async () => { ... })()` where `await` is needed.
   * (Not `replMode`: with it a promise that is returned is not awaited.)
   */
  const run = async (expression) => {
    const r = await send("Runtime.evaluate", { expression, awaitPromise: true, returnByValue: true });
    if (r.exceptionDetails) {
      throw new Error(r.exceptionDetails.exception?.description ?? r.exceptionDetails.text);
    }
    return r.result.value;
  };
  const settle = async (condition = ready) => {
    const until = Date.now() + seconds * 1000;
    while (!(await run(`Boolean(${condition})`).catch(() => false))) {
      if (Date.now() > until) throw new Error("the page did not finish loading");
      await sleep(100);
    }
  };
  // A window that was just started may still be loading its page.
  await settle();
  return {
    run,
    send,
    errors,
    url: page.url,
    /**
     * Goes to another address and waits until the page can be used (the
     * `ready` given when connecting, or `condition`). The errors collected
     * so far are forgotten.
     */
    async open(url, condition) {
      errors.length = 0;
      await send("Page.enable");
      const loaded = new Promise((done) => {
        const seen = (ev) => {
          if (JSON.parse(ev.data).method === "Page.loadEventFired") {
            ws.removeEventListener("message", seen);
            done();
          }
        };
        ws.addEventListener("message", seen);
      });
      await send("Page.navigate", { url });
      await Promise.race([loaded, sleep(seconds * 1000)]);
      await settle(condition);
    },
    /** Sets the size of what the page is laid out in (CSS pixels). */
    size: (width, height) =>
      send("Emulation.setDeviceMetricsOverride", { width, height, deviceScaleFactor: 1, mobile: false }),
    /** Writes a PNG of the page. False where the page is not drawn (a minimized window). */
    async shot(file) {
      try {
        const r = await send("Page.captureScreenshot", { format: "png" });
        writeFileSync(file, Buffer.from(r.data, "base64"));
        return true;
      } catch {
        return false;
      }
    },
    /** A PNG of the page, as base64. Null where the page is not drawn. */
    capture: () =>
      send("Page.captureScreenshot", { format: "png" }).then(
        (r) => r.data,
        () => null,
      ),
    close: () => ws.close(),
  };
}

const TYPES = {
  ".html": "text/html; charset=utf-8",
  ".js": "text/javascript; charset=utf-8",
  ".mjs": "text/javascript; charset=utf-8",
  ".css": "text/css; charset=utf-8",
  ".json": "application/json",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".jpg": "image/jpeg",
  ".webp": "image/webp",
  ".ico": "image/x-icon",
  ".woff2": "font/woff2",
  ".wav": "audio/wav",
};

/**
 * Serves a folder on 127.0.0.1 at a port that is free, never from a cache.
 * Gives `{ url, close }`; `url` ends with a slash.
 */
export async function serveFolder(dir) {
  const root = resolve(dir);
  const server = createServer((req, res) => {
    let path;
    try {
      path = decodeURIComponent(new URL(req.url, "http://x").pathname);
    } catch {
      path = "/";
    }
    const file = normalize(join(root, path.endsWith("/") ? path + "index.html" : path));
    // Nothing outside the folder.
    if (file !== root && !file.startsWith(root + sep)) {
      res.writeHead(403).end();
      return;
    }
    try {
      const body = readFileSync(file);
      res.writeHead(200, {
        "Content-Type": TYPES[extname(file).toLowerCase()] ?? "application/octet-stream",
        "Cache-Control": "no-store",
      });
      res.end(body);
    } catch {
      res.writeHead(404).end();
    }
  });
  await new Promise((done, fail) => {
    server.once("error", fail);
    server.listen(0, "127.0.0.1", done);
  });
  return {
    url: `http://127.0.0.1:${server.address().port}/`,
    close: () => new Promise((done) => server.close(done)),
  };
}

/** A Chromium browser on this computer: Edge (always there on Windows), then Chrome. */
export function findBrowser() {
  const roots = [process.env["ProgramFiles(x86)"], process.env.ProgramFiles, process.env.LOCALAPPDATA].filter(Boolean);
  const places = [
    ...roots.map((r) => join(r, "Microsoft", "Edge", "Application", "msedge.exe")),
    ...roots.map((r) => join(r, "Google", "Chrome", "Application", "chrome.exe")),
    "/Applications/Microsoft Edge.app/Contents/MacOS/Microsoft Edge",
    "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome",
    "/usr/bin/microsoft-edge",
    "/usr/bin/google-chrome",
    "/usr/bin/chromium",
  ];
  const found = (process.env.CHECK_BROWSER ? [process.env.CHECK_BROWSER] : places).find((p) => existsSync(p));
  if (!found) throw new Error("no Edge or Chrome was found (set CHECK_BROWSER to one)");
  return found;
}

/**
 * Starts a browser that has no window, with a profile of its own that is
 * removed afterwards, and connects to its page. Gives the page (see
 * `connectPage`) with `stop()` added.
 */
export async function startHeadless({ url = "about:blank", width = 960, height = 540, ready, seconds = 30 } = {}) {
  const profile = mkdtempSync(join(tmpdir(), "headless-"));
  const child = spawn(
    findBrowser(),
    [
      "--headless=new",
      "--remote-debugging-port=0",
      `--user-data-dir=${profile}`,
      `--window-size=${width},${height}`,
      "--no-first-run",
      "--no-default-browser-check",
      "--disable-extensions",
      "--mute-audio",
      "--hide-scrollbars",
      "about:blank",
    ],
    { stdio: "ignore", windowsHide: true },
  );
  const stop = async () => {
    child.kill();
    // The browser lets go of its files a moment after it ends.
    for (let k = 0; k < 20; k++) {
      try {
        rmSync(profile, { recursive: true, force: true });
        return;
      } catch {
        await sleep(200);
      }
    }
  };
  try {
    // The browser writes the port it chose into its profile.
    const note = join(profile, "DevToolsActivePort");
    let port = 0;
    for (const until = Date.now() + seconds * 1000; Date.now() < until && !port; ) {
      if (existsSync(note)) port = Number(readFileSync(note, "utf8").split("\n")[0]) || 0;
      if (!port) await sleep(100);
    }
    if (!port) throw new Error("the browser did not start");
    // The empty page the browser starts with is ready as it is.
    const page = await connectPage(port, { ready: "true", pick: (t) => t.type === "page", seconds });
    await page.size(width, height);
    const wanted = ready ?? "document.readyState === 'complete'";
    const open = (to, condition = wanted) => page.open(to, condition);
    if (url !== "about:blank") await open(url);
    return { ...page, open, stop: async () => (page.close(), stop()) };
  } catch (e) {
    await stop();
    throw e;
  }
}
