// The web adapter. Reads one job as JSON on stdin and prints one JSON event per line on stdout.
// It plays each flow once and photographs every state on the way. The protocol is in docs/format.md.
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { chromium } from "playwright";

if (process.argv[2] === "--check") {
  // The headless shell is what a headless launch uses.
  const full = chromium.executablePath();
  let ok = false, version = null, error = null;
  try { const b = await chromium.launch(); version = b.version(); ok = true; await b.close(); } catch (e) { error = e.message.split("\n")[0]; }
  console.log(JSON.stringify({ ok, version, browsers: dirname(dirname(dirname(dirname(dirname(dirname(full)))))) , error }));
  process.exit(0);
}

let input = "";
for await (const chunk of process.stdin) input += chunk;
const job = JSON.parse(input);
const emit = (e) => process.stdout.write(JSON.stringify(e) + "\n");
const short = (e) => String(e?.message ?? e).replace(/\u001b\[[0-9;]*m/g, "").replace(/\s+/g, " ").slice(0, 300);

try { await fetch(job.baseUrl, { redirect: "manual", signal: AbortSignal.timeout(15_000) }); } catch (e) {
  emit({ event: "fatal", problem: `${job.baseUrl} does not answer. Start the app first. (${e.cause?.code ?? short(e)})` });
  process.exit(1);
}

/** Resolves when the page looks finished: fonts, visible pictures and short animations, then two drawn frames. */
const settled = () => {
  const cap = (p, ms) => Promise.race([p, new Promise((done) => setTimeout(done, ms))]);
  return (async () => {
    await cap(document.fonts.ready, 3000);
    const seen = [...document.images].filter((i) => { const r = i.getBoundingClientRect(); return r.width && r.bottom > 0 && r.top < innerHeight; });
    await cap(Promise.all(seen.map((i) => i.decode().catch(() => 0))), 3000);
    const all = document.getAnimations(), endless = (a) => a.effect?.getComputedTiming().iterations === Infinity;
    await cap(Promise.all(all.filter((a) => !endless(a)).map((a) => a.finished.catch(() => 0))), 1000);
    for (const a of all.filter(endless)) { a.pause(); a.currentTime = 0; }
    await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done)));
  })();
};

/** The height of the page when the page itself scrolls, otherwise of the window. WebP and good sense set a limit. */
const height = (scale) => {
  const root = document.scrollingElement ?? document.documentElement, fixed = [root, document.body].some((e) => /hidden|clip/.test(getComputedStyle(e).overflowY));
  return fixed || root.scrollHeight < innerHeight + 8 ? innerHeight : Math.floor(Math.min(root.scrollHeight, innerHeight * 12, 16000 / scale));
};
/** Goes down a long page once, so that what appears on the way is there, and stops at the top. Returns where the page was. */
const unroll = async (tall) => {
  const was = [scrollX, scrollY];
  for (let y = 0; y < tall; y += innerHeight) { scrollTo({ left: 0, top: y, behavior: "instant" }); await new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))); }
  scrollTo({ left: 0, top: 0, behavior: "instant" });
  return was;
};

/** What can be pointed at on the screen: each visible control, picture or text, with its place as parts of the picture. */
const things = (tall) => {
  const out = [], clean = (t) => (t ?? "").replace(/\s+/g, " ").trim().slice(0, 80);
  for (const e of document.body.querySelectorAll("*")) {
    if (out.length === 400) break;
    const own = [...e.childNodes].some((n) => n.nodeType === 3 && n.data.trim());
    if (!own && !e.matches("a,button,input,select,textarea,img,svg,video,canvas,[role],[data-testid]")) continue;
    if (e.parentElement?.closest("svg")) continue;
    const r = e.getBoundingClientRect();
    if (r.width < 3 || r.height < 3 || r.bottom <= 0 || r.right <= 0 || r.top >= tall || r.left >= innerWidth) continue;
    // Something else on top, such as a bottom bar, means it cannot be seen there.
    const x = Math.min(innerWidth - 1, Math.max(0, r.left + r.width / 2)), y = Math.min(tall - 1, Math.max(0, r.top + r.height / 2)), top = y < innerHeight && document.elementFromPoint(x, y);
    if (top && !e.contains(top) && !top.contains(e)) continue;
    if (!e.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    const name = e.tagName.toLowerCase() + (e.id ? `#${e.id}` : "") + (e.dataset.testid ? `[data-testid="${e.dataset.testid}"]` : "") + [...e.classList].slice(0, 4).map((c) => `.${c}`).join("");
    const text = clean(e.getAttribute("aria-label") || e.getAttribute("alt") || e.innerText || e.getAttribute("placeholder"));
    out.push({ name, text, at: [r.left / innerWidth, r.top / tall, r.width / innerWidth, r.height / tall].map((n) => Math.round(n * 1e4) / 1e4) });
  }
  return out;
};

async function play(browser, { flow, variant, size }) {
  const at = { flow: flow.id, variant: variant.id, size: size.id };
  const states = new Map(flow.states.map((s) => [s.id, s]));
  const broken = new Map();
  // Every opening gets a new, empty browser window, so nothing is left over from an earlier try.
  let context, page, cdp, here = null, open = false;
  const start = async () => {
    await context?.close();
    context = await browser.newContext({
      viewport: { width: size.width, height: size.height }, deviceScaleFactor: size.scale, reducedMotion: "reduce", bypassCSP: true,
      ...(variant.localStorage.length ? { storageState: { cookies: [], origins: [{ origin: new URL(job.baseUrl).origin, localStorage: variant.localStorage }] } } : {}),
    });
    const { hostname, protocol } = new URL(job.baseUrl);
    await context.addCookies(variant.cookies.map((c) => ({ ...c, domain: hostname, path: "/", secure: protocol === "https:" || /^__(Host|Secure)-/.test(c.name) })));
    const css = ["*{caret-color:transparent!important}", ...job.hide.map((s) => `${s}{display:none!important}`)].join("\n");
    await context.addInitScript((css) => {
      const add = () => { const s = document.createElement("style"); s.textContent = css; document.head.append(s); };
      if (document.head) add(); else addEventListener("DOMContentLoaded", add, { once: true });
    }, css);
    for (const pattern of job.block) await context.route(pattern, (r) => r.abort());
    page = await context.newPage();
    page.setDefaultTimeout(job.stepTimeoutMs);
    cdp = await context.newCDPSession(page);
  };

  const run = async (steps, what) => {
    for (const [i, s] of (steps ?? []).entries()) try {
      if ("click" in s) await page.click(s.click);
      else if ("fill" in s) await page.fill(s.fill, s.value);
      else if ("press" in s) await page.keyboard.press(s.press);
      else await page.waitForSelector(s.waitFor);
    } catch (e) { throw new Error(`${what} ${i + 1} of ${steps.length} ${JSON.stringify(s)}: ${short(e)}`); }
  };
  const reach = async (s) => {
    if (s.from) {
      const now = here && states.get(here);
      if (here !== s.from) {
        if (now?.back && now.from === s.from) await run(now.back, "back step");
        else await reach(states.get(s.from));
      }
    } else if (!open || s.fresh !== false) {
      await start();
      await page.goto(new URL(flow.route, job.baseUrl).href, { waitUntil: "load", timeout: 60_000 });
      if (flow.ready) await page.waitForSelector(flow.ready, { timeout: 30_000 });
      else await page.waitForLoadState("networkidle", { timeout: 3000 }).catch(() => 0);
      open = true;
    }
    await run(s.steps, "step");
    here = s.id;
  };

  for (const s of flow.states) {
    const t = performance.now();
    if (s.from && broken.has(s.from)) {
      broken.set(s.id, true);
      emit({ event: "failed", ...at, state: s.id, problem: `not reached, because "${s.from}" failed` });
      continue;
    }
    try {
      await reach(s);
      await page.evaluate(settled);
      let tall = await page.evaluate(height, size.scale), was = null;
      // Only when the flow asks: going down a page can disturb it, and a fixed bar would cover the middle of the picture.
      const whole = s.whole ?? flow.whole, below = !whole && tall > size.height;
      if (!whole) tall = size.height;
      else if (tall > size.height) {
        was = await page.evaluate(unroll, tall);
        await page.evaluate(settled);
        tall = await page.evaluate(height, size.scale);
      }
      const long = tall > size.height;
      const [x, y] = long ? [0, 0] : await page.evaluate(() => [scrollX, scrollY]);
      // The scale goes here: without a clip, Chromium returns one pixel for each CSS pixel whatever the density.
      const { data } = await cdp.send("Page.captureScreenshot", { format: "webp", quality: 82, captureBeyondViewport: long, clip: { x, y, width: size.width, height: tall, scale: size.scale } });
      const file = `${flow.id}/${s.id}.${variant.id}.${size.id}.webp`;
      mkdirSync(dirname(join(job.outDir, file)), { recursive: true });
      const bytes = Buffer.from(data, "base64");
      writeFileSync(join(job.outDir, file), bytes);
      writeFileSync(join(job.outDir, file.replace(/webp$/, "json")), JSON.stringify(await page.evaluate(things, tall)));
      if (was) await page.evaluate(([left, top]) => scrollTo({ left, top, behavior: "instant" }), was);
      emit({ event: "shot", ...at, state: s.id, file, ...(long && { height: tall }), ...(below && { below }), bytes: bytes.length, ms: Math.round(performance.now() - t) });
    } catch (e) {
      broken.set(s.id, true); here = null; open = false;
      emit({ event: "failed", ...at, state: s.id, problem: short(e) });
    }
  }
  await context?.close();
}

const plays = [...job.plays];
await Promise.all(Array.from({ length: Math.min(job.jobs, plays.length) }, async () => {
  // A browser each: one browser takes its pictures one after another, whatever else it does at once.
  const browser = await chromium.launch();
  for (let p; (p = plays.shift()); ) await play(browser, p).catch((e) => {
    for (const s of p.flow.states) emit({ event: "failed", flow: p.flow.id, variant: p.variant.id, size: p.size.id, state: s.id, problem: short(e) });
  });
  await browser.close();
}));
emit({ event: "done" });
