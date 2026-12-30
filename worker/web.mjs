// The web adapter. Reads one job as JSON on stdin and prints one JSON event per line on stdout.
// It plays each flow once and photographs every state on the way. The protocol is in docs/format.md.
import { existsSync, mkdirSync, readFileSync, writeFileSync } from "node:fs";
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

if (job && !job.render) try { await fetch(job.baseUrl, { redirect: "manual", signal: AbortSignal.timeout(15_000) }); } catch (e) {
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

/**
 * The whole page as one HTML document that needs nothing else: styles, pictures and fonts are inside, scripts are not.
 * It looks as the page looks now, and says what could not come along. `__dimroomGet` reads what the page itself may not.
 */
const freeze = async () => {
  const lost = new Set(), got = new Map();
  const data = (address) => {
    if (!got.has(address)) got.set(address, (async () => {
      try {
        const r = await fetch(address); if (!r.ok) throw new Error(r.status);
        const blob = await r.blob();
        return await new Promise((done) => { const f = new FileReader(); f.onload = () => done(f.result); f.readAsDataURL(blob); });
      } catch { const s = await globalThis.__dimroomGet(address); if (!s) lost.add(`file ${address.slice(0, 100)}`); return s ?? "data:,"; }
    })());
    return got.get(address);
  };
  const text = async (address) => { const [head, body] = (await data(address)).split(/,(.*)/s); return /;base64$/.test(head) ? new TextDecoder().decode(Uint8Array.from(atob(body), (c) => c.charCodeAt(0))) : decodeURIComponent(body ?? ""); };
  // What the browser was asked to prefer is settled now: the frozen page may be opened in another one, such as a dark one.
  const asked = (s) => s.replace(/\(\s*prefers-[a-z-]+\s*(:\s*[a-z-]+\s*)?\)/g, (m) => (matchMedia(m).matches ? "(min-width:0px)" : "(max-width:0px)"));
  const inline = async (css, base) => {
    const link = /url\(\s*(["']?)(?!data:|#)([^"')]+)\1\s*\)/g, found = await Promise.all([...css.matchAll(link)].map((m) => data(new URL(m[2], base).href)));
    let i = 0; return asked(css.replace(link, () => `url("${found[i++]}")`));
  };
  const all = [document.documentElement, ...document.documentElement.querySelectorAll("*")];
  const root = document.documentElement.cloneNode(true), copies = [root, ...root.querySelectorAll("*")];
  const sheets = new Map([...document.styleSheets].map((s) => [s.ownerNode, s])), rules = (s) => [...s.cssRules].map((r) => r.cssText).join("\n");
  const style = async (css, base, media) => { const n = document.createElement("style"); n.textContent = (await inline(css, base)).replace(/<\/style/gi, "<\\/style"); if (media) n.media = asked(media); return n; };
  await Promise.all(all.map(async (e, i) => {
    const c = copies[i], tag = e.localName;
    for (const a of [...c.attributes]) if (/^on/i.test(a.name) || /^\s*javascript:/i.test(a.value)) c.removeAttribute(a.name);
    if (e.shadowRoot && e.checkVisibility()) { const r = e.getBoundingClientRect(); if (r.width && r.height) lost.add(`shadow root in ${tag}`); }
    if (e.scrollTop || e.scrollLeft) c.setAttribute("data-dimroom-scroll", `${e.scrollLeft},${e.scrollTop}`);
    if (sheets.has(e)) {
      const s = sheets.get(e);
      // The text as it was written, not cssRules: Chromium loses shorthands that hold var() when it writes rules out.
      c.replaceWith(s.disabled ? "" : await style(tag === "link" ? await text(e.href) : e.textContent.trim() ? e.textContent : rules(s), s.href ?? document.baseURI, e.media));
    } else if (e.matches("script,link,noscript,base,template,style,object,embed,meta[http-equiv]")) c.remove();
    else if (tag === "img") { if (e.currentSrc) c.src = await data(e.currentSrc); for (const a of ["srcset", "sizes", "loading"]) c.removeAttribute(a); }
    else if (tag === "source") c.remove();
    else if (tag === "canvas") {
      const img = document.createElement("img"); for (const a of c.attributes) img.setAttribute(a.name, a.value);
      try { img.src = e.toDataURL(); } catch { /* It holds a picture from elsewhere. */ }
      lost.add("canvas"); c.replaceWith(img);
    } else if (tag === "iframe" || tag === "video" || tag === "audio") { if (e.checkVisibility()) lost.add(tag); for (const a of ["src", "srcdoc", "autoplay"]) c.removeAttribute(a); if (e.poster) c.poster = await data(e.poster); }
    else if (tag === "input") { c.setAttribute("value", e.type === "password" ? "" : e.value); c.toggleAttribute("checked", e.checked); }
    else if (tag === "textarea") c.textContent = e.value;
    else if (tag === "option") c.toggleAttribute("selected", e.selected);
    else if (tag === "use" || tag === "image") for (const a of ["href", "xlink:href"]) { const h = e.getAttribute(a); if (h && !/^(#|data:)/.test(h)) c.setAttribute(a, await data(new URL(h, document.baseURI).href)); }
    if (c.getAttribute("style")?.includes("url(")) c.setAttribute("style", await inline(c.getAttribute("style"), document.baseURI));
    if (tag === "dialog" && e.matches(":modal")) c.setAttribute("data-dimroom-modal", "");
  }));
  const head = root.querySelector("head");
  for (const s of document.adoptedStyleSheets) head.append(await style(rules(s), document.baseURI));
  // Nothing in it may run or reach the network, wherever it is opened.
  const safe = document.createElement("meta"); safe.httpEquiv = "Content-Security-Policy"; safe.content = "default-src 'none'; style-src 'unsafe-inline'; img-src data:; font-src data:";
  head.prepend(safe);
  return { html: "<!doctype html>\n" + root.outerHTML, lost: [...lost] };
};
/** What a page without scripts cannot do for itself. The board does the same to its frames. */
const wake = () => {
  for (const d of document.querySelectorAll("dialog[data-dimroom-modal]")) { d.removeAttribute("open"); d.showModal(); }
  for (const e of document.querySelectorAll("[data-dimroom-scroll]")) { const [left, top] = e.dataset.dimroomScroll.split(",").map(Number); e.scrollTo({ left, top, behavior: "instant" }); }
};
/** Photographs what the window shows. */
async function snap(page, size, file) {
  const cdp = await page.context().newCDPSession(page), [x, y] = await page.evaluate(() => [scrollX, scrollY]);
  const { data } = await cdp.send("Page.captureScreenshot", { format: "webp", quality: 90, clip: { x, y, width: size.width, height: size.height, scale: size.scale } });
  await cdp.detach(); mkdirSync(dirname(file), { recursive: true }); writeFileSync(file, Buffer.from(data, "base64"));
}
/** Photographs a frozen page, in a window without a network. */
async function still(browser, html, size, file) {
  const context = await browser.newContext({ viewport: { width: size.width, height: size.height }, deviceScaleFactor: size.scale, reducedMotion: "reduce", offline: true });
  try {
    const page = await context.newPage();
    await page.setContent(html, { waitUntil: "load" });
    await page.addStyleTag({ content: "*{caret-color:transparent!important}" });
    await page.evaluate(wake); await page.evaluate(settled); await snap(page, size, file);
  } finally { await context.close(); }
}
if (job?.render) {
  const browser = await chromium.launch(), left = [...job.render];
  await Promise.all(Array.from({ length: Math.min(4, left.length) }, async () => { for (let r; (r = left.shift()); ) await still(browser, readFileSync(r.html, "utf8"), r.size, r.file); }));
  await browser.close(); emit({ event: "done" }); process.exit(0);
}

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

  // Waits that dimroom added itself. One for something that only another size or language has is dropped, not a failure.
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
      if (job.freeze) {
        // Only the chosen screens. The others are on the way to them.
        if (!job.freeze.includes(`${flow.id}/${s.id}`)) continue;
        const name = join(job.outDir, `${flow.id}.${s.id}.${variant.id}.${size.id}`);
        await page.exposeFunction("__dimroomGet", async (address) => { try { const r = await context.request.get(address); return r.ok() ? `data:${r.headers()["content-type"] ?? ""};base64,${(await r.body()).toString("base64")}` : null; } catch { return null; } }).catch(() => 0);
        await snap(page, size, `${name}.webp`);
        const { html, lost } = await page.evaluate(freeze);
        writeFileSync(`${name}.html`, html);
        await still(browser, html, size, `${name}.frozen.webp`);
        emit({ event: "shot", ...at, state: s.id, file: `${flow.id}.${s.id}.${variant.id}.${size.id}.html`, lost, bytes: html.length, ms: Math.round(performance.now() - t) });
        continue;
      }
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
