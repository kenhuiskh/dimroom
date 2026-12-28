// The web adapter. Reads one job as JSON on stdin and prints one JSON event per line on stdout.
// It plays each flow once and photographs every state on the way. The protocol is in docs/format.md.
import { existsSync, mkdirSync, writeFileSync } from "node:fs";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { chromium } from "playwright";

if (process.argv[2] === "--check") {
  // The headless shell is what a headless launch uses.
  // Up to the folder that holds chromium-<number>: how deep the program is differs on each system.
  let at = chromium.executablePath(), browsers = null;
  for (; dirname(at) !== at; at = dirname(at)) if (/[\\/]chromium-\d+$/.test(at)) { browsers = dirname(at); break; }
  let ok = false, version = null, error = null;
  try { const b = await chromium.launch(); version = b.version(); ok = true; await b.close(); } catch (e) { error = e.message.split("\n")[0]; }
  console.log(JSON.stringify({ ok, version, browsers, error }));
  process.exit(0);
}

const emit = (e) => process.stdout.write(JSON.stringify(e) + "\n");
const short = (e) => String(e?.message ?? e).replace(/\u001b\[[0-9;]*m/g, "").replace(/\s+/g, " ").slice(0, 300);

const exploring = process.argv[2] === "--explore";
let job;
if (!exploring) {
  let input = "";
  for await (const chunk of process.stdin) input += chunk;
  job = JSON.parse(input);
}

if (job) try { await fetch(job.baseUrl, { redirect: "manual", signal: AbortSignal.timeout(15_000) }); } catch (e) {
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

/** What can be used on the page, each with a selector for a flow. `sure` selectors are the only one of their kind and do not depend on the language. */
const controls = () => {
  const out = [], clean = (t) => (t ?? "").replace(/\s+/g, " ").trim().slice(0, 60), quote = (t) => t.replace(/["\\]/g, "\\$&");
  const named = (e) => e.dataset?.testid ? `[data-testid="${quote(e.dataset.testid)}"]` : /^[A-Za-z][A-Za-z_-]*\d{0,2}$/.test(e.id) ? `#${e.id}` : null;
  const path = (e) => {
    const parts = [];
    for (; e && e !== document.body; e = e.parentElement) {
      const own = named(e);
      if (own && document.querySelectorAll(own).length === 1) return [own, ...parts].join(" > ");
      parts.unshift(`${e.localName}:nth-of-type(${[...e.parentElement.children].filter((x) => x.localName === e.localName).indexOf(e) + 1})`);
    }
    return ["body", ...parts].join(" > ");
  };
  const use = "a[href],button,input,select,textarea,summary,[role=button],[role=link],[role=tab],[role=menuitem],[role=checkbox],[role=radio],[role=option],[role=switch],[onclick]";
  for (const e of document.querySelectorAll(use + ",[data-testid],h1,h2")) {
    if (out.length === 120) break;
    const r = e.getBoundingClientRect();
    if (r.width < 3 || r.height < 3 || !e.checkVisibility({ opacityProperty: true, visibilityProperty: true })) continue;
    const inside = r.bottom > 0 && r.top < innerHeight, top = inside && document.elementFromPoint(Math.min(innerWidth - 1, Math.max(0, r.left + r.width / 2)), Math.min(innerHeight - 1, Math.max(0, r.top + r.height / 2)));
    if (top && !e.contains(top) && !top.contains(e)) continue;
    const href = e.getAttribute("href");
    const good = [named(e), e.name && `${e.localName}[name="${quote(e.name)}"]`, href && href.length < 80 && `a[href="${quote(href)}"]`].filter(Boolean), one = good.find((s) => document.querySelectorAll(s).length === 1);
    const selector = one ?? (good[0] ? `${good[0]} >> nth=${[...document.querySelectorAll(good[0])].indexOf(e)}` : path(e));
    out.push({ selector, sure: !!one, use: e.matches(use), kind: e.getAttribute("role") ?? e.localName, text: clean(e.getAttribute("aria-label") || e.innerText || e.getAttribute("placeholder")), disabled: !!e.disabled || e.getAttribute("aria-disabled") === "true", below: r.top >= innerHeight });
  }
  return out;
};

/** A new, empty browser window, signed in as the variant, that hides and blocks what the project says. */
async function fresh(browser, job, variant, size) {
  const context = await browser.newContext({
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
  const page = await context.newPage();
  page.setDefaultTimeout(job.stepTimeoutMs);
  return { context, page };
}
async function visit(page, job, route, ready) {
  await page.goto(new URL(route, job.baseUrl).href, { waitUntil: "load", timeout: 60_000 });
  if (ready) await page.waitForSelector(ready, { timeout: 30_000 });
  else await page.waitForLoadState("networkidle", { timeout: 3000 }).catch(() => 0);
}
async function step(page, s) {
  if ("click" in s) await page.click(s.click);
  else if ("fill" in s) await page.fill(s.fill, s.value);
  else if ("press" in s) await page.keyboard.press(s.press);
  else await page.waitForSelector(s.waitFor);
}

/** Lets an AI find its way: one line in, one line out, with the same page kept open in between. */
async function explore() {
  const browser = await chromium.launch();
  let context, page;
  const look = async () => {
    // A click may still be opening another page, which ends whatever runs in the old one.
    for (let i = 0; ; i++) try {
      await page.waitForLoadState("load");
      await page.waitForLoadState("networkidle", { timeout: 1500 }).catch(() => 0);
      await page.evaluate(settled);
      return { url: page.url(), title: await page.title(), controls: await page.evaluate(controls), picture: (await page.screenshot({ type: "jpeg", quality: 70, scale: "css" })).toString("base64") };
    } catch (e) { if (i === 3) throw e; await page.waitForTimeout(400); }
  };
  for await (const line of createInterface({ input: process.stdin })) {
    const ask = JSON.parse(line), answer = { done: 0 };
    try {
      if (ask.open) {
        await context?.close(); context = page = null;
        ({ context, page } = await fresh(browser, ask.open, ask.open.variant, ask.open.size));
        await visit(page, ask.open, ask.open.route, ask.open.ready);
      }
      for (const s of ask.steps ?? []) { await step(page, s); answer.done++; }
    } catch (e) { answer.problem = short(e); }
    if (page) try { Object.assign(answer, await look()); } catch (e) { answer.problem ??= short(e); }
    emit(answer);
  }
  await browser.close();
}
if (exploring) { await explore(); process.exit(0); }

async function play(browser, { flow, variant, size }) {
  const at = { flow: flow.id, variant: variant.id, size: size.id };
  const states = new Map(flow.states.map((s) => [s.id, s]));
  const broken = new Map();
  // Every opening gets a new, empty browser window, so nothing is left over from an earlier try.
  let context, page, cdp, here = null, open = false;
  const start = async () => {
    await context?.close();
    ({ context, page } = await fresh(browser, job, variant, size));
    cdp = await context.newCDPSession(page);
  };

  // Waits that showmei added itself. One for something that only another size or language has is dropped, not a failure.
  const guess = (s) => "waitFor" in s && job.guessed?.includes(s.waitFor), gone = new Set();
  const run = async (steps, what) => {
    for (const [i, s] of (steps ?? []).entries()) try {
      if (guess(s)) {
        if (gone.has(s.waitFor)) continue;
        await page.waitForSelector(s.waitFor, { timeout: Math.min(3000, job.stepTimeoutMs) }).catch(() => { gone.add(s.waitFor); emit({ event: "drop", selector: s.waitFor }); });
      } else await step(page, s);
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
      await visit(page, job, flow.route, flow.ready);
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
