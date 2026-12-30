// Spike: can a screen be frozen into one HTML file that looks like the live app and can be recoloured?
// node freeze.mjs <app folder> <out folder> <variant id> [only this state] [wait before freezing, ms]
import { execSync } from "node:child_process";
import { mkdirSync, readFileSync, writeFileSync, existsSync } from "node:fs";
import { createRequire } from "node:module";
import { homedir } from "node:os";
import { join } from "node:path";
const { chromium } = createRequire(join(homedir(), ".dimroom/worker/package.json"))("playwright");

const [app, out, variantId = "zh", only = "", waitMs = "0"] = process.argv.slice(2);
const dir = [".dimroom", ".showmei"].map((d) => join(app, d)).find(existsSync);
const config = JSON.parse(readFileSync(join(dir, dir.endsWith("showmei") ? "showmei.json" : "dimroom.json")));
const SCREENS = [["page-home", "page"], ["page-cases", "page"], ["page-statistics", "page"], ["case-01", "02-task"], ["case-01", "02-clue-1"]].filter((s) => !only || s[1] === only);
const PALETTE = { "--color-paper": "#f3eef7", "--color-paper-deep": "#ded3e8", "--color-card": "#ffffff", "--color-ink": "#2b1836", "--color-ink-soft": "#65506f", "--color-harbour": "#a3265c", "--color-harbour-deep": "#741740", "--color-brass": "#8a5a00", "--color-lamp": "#ffb000", "--paper": "#f3eef7", "--card": "#ffffff", "--ink": "#2b1836", "--ink-soft": "#65506f", "--harbour": "#a3265c", "--harbour-deep": "#741740", "--mint": "#f3d5e2" };
// On every element, because a component may set the same name again for itself.
const recolour = `*,*::before,*::after,::backdrop{${Object.entries(PALETTE).map(([k, v]) => `${k}:${v}!important`).join(";")}}`;

const settled = async () => {
  const cap = (p, ms) => Promise.race([p, new Promise((d) => setTimeout(d, ms))]);
  await cap(document.fonts.ready, 3000);
  await cap(Promise.all([...document.images].map((i) => i.decode().catch(() => 0))), 3000);
  const all = document.getAnimations(), endless = (a) => a.effect?.getComputedTiming().iterations === Infinity;
  await cap(Promise.all(all.filter((a) => !endless(a)).map((a) => a.finished.catch(() => 0))), 1500);
  for (const a of all.filter(endless)) { a.pause(); a.currentTime = 0; }
  await new Promise((d) => requestAnimationFrame(() => requestAnimationFrame(d)));
};

/** Runs in the page. Returns one HTML document without scripts, and what could not be carried over. */
const freeze = async () => {
  const lost = [], cache = new Map();
  const data = (address) => {
    if (!cache.has(address)) cache.set(address, (async () => {
      try {
        const r = await fetch(address); if (!r.ok) throw new Error(r.status);
        const blob = await r.blob();
        return await new Promise((d) => { const f = new FileReader(); f.onload = () => d(f.result); f.readAsDataURL(blob); });
      } catch (e) { lost.push(`${address.slice(0, 120)}: ${e.message}`); return "data:,"; }
    })());
    return cache.get(address);
  };
  const inline = async (css, base) => {
    const found = [...css.matchAll(/url\(\s*(["']?)(?!data:|#)([^"')]+)\1\s*\)/g)];
    const got = await Promise.all(found.map((m) => data(new URL(m[2], base).href)));
    let i = 0;
    return css.replace(/url\(\s*(["']?)(?!data:|#)([^"')]+)\1\s*\)/g, () => `url("${got[i++]}")`);
  };
  const live = [document.documentElement, ...document.documentElement.querySelectorAll("*")];
  const root = document.documentElement.cloneNode(true), copy = [root, ...root.querySelectorAll("*")];
  const sheets = new Map([...document.styleSheets].map((s) => [s.ownerNode, s]));
  await Promise.all(live.map(async (e, i) => {
    const c = copy[i];
    for (const a of [...c.attributes]) if (/^on/i.test(a.name)) c.removeAttribute(a.name);
    if (e.shadowRoot) lost.push(`shadow root in ${e.localName}`);
    if (e.scrollTop || e.scrollLeft) c.setAttribute("data-scroll", `${e.scrollLeft},${e.scrollTop}`);
    if (sheets.has(e)) {
      const s = sheets.get(e), style = document.createElement("style");
      // The source text, not cssRules: Chromium loses shorthands that hold var() when it writes rules out.
      const text = e.localName === "link" ? await (await fetch(e.href)).text() : e.textContent.trim() ? e.textContent : [...s.cssRules].map((r) => r.cssText).join("\n");
      style.textContent = (await inline(text, s.href ?? document.baseURI)).replace(/<\/style/gi, "<\\/style");
      if (e.media) style.media = e.media;
      c.replaceWith(style);
    } else if (e.matches("script,link,noscript,base,nextjs-portal,meta[http-equiv]")) c.remove();
    else if (e.localName === "img") {
      if (e.currentSrc) c.src = await data(e.currentSrc);
      for (const a of ["srcset", "sizes", "loading"]) c.removeAttribute(a);
    } else if (e.localName === "source") c.remove();
    else if (e.localName === "canvas") {
      const img = document.createElement("img");
      for (const a of c.attributes) img.setAttribute(a.name, a.value);
      try { img.src = e.toDataURL(); } catch { lost.push("canvas cannot be read"); }
      lost.push("canvas became a picture: its colours cannot change");
      c.replaceWith(img);
    } else if (e.localName === "iframe" || e.localName === "video") { lost.push(e.localName); c.removeAttribute("src"); }
    else if (e.localName === "input") { c.setAttribute("value", e.value); c.toggleAttribute("checked", e.checked); }
    else if (e.localName === "textarea") c.textContent = e.value;
    else if (e.localName === "option") c.toggleAttribute("selected", e.selected);
    if (e.localName === "use" || e.localName === "image") for (const a of ["href", "xlink:href"]) { const h = e.getAttribute(a); if (h && !/^(#|data:)/.test(h)) c.setAttribute(a, await data(new URL(h, document.baseURI).href)); }
    if (c.style?.cssText.includes("url(")) c.setAttribute("style", await inline(c.getAttribute("style"), document.baseURI));
    if (e.localName === "dialog" && e.matches(":modal")) c.setAttribute("data-modal", "");
  }));
  return { html: "<!doctype html>\n" + root.outerHTML, lost: [...new Set(lost)], modal: !!root.querySelector("[data-modal]") };
};
// What a page without scripts cannot do for itself. The board can do the same from outside the frame.
const wake = () => {
  for (const d of document.querySelectorAll("dialog[data-modal]")) { d.removeAttribute("open"); d.showModal(); }
  for (const e of document.querySelectorAll("[data-scroll]")) { const [left, top] = e.dataset.scroll.split(",").map(Number); e.scrollTo({ left, top, behavior: "instant" }); }
};
/** How many visible elements have a colour of their own that the palette reached. */
const colours = () => [...document.body.querySelectorAll("*")].filter((e) => e.checkVisibility()).map((e) => { const s = getComputedStyle(e); return [s.color, s.backgroundColor, s.backgroundImage.replace(/url\([^)]*\)/g, ""), s.borderTopWidth === "0px" ? "" : s.borderTopColor, s.fill].join("|"); });

const variant = config.variants.find((v) => v.id === variantId);
const cookies = execSync(variant.session, { cwd: app, encoding: "utf8", stdio: ["ignore", "pipe", "inherit"] }).trim().split("\n").map((l) => ({ name: l.slice(0, l.indexOf("=")), value: l.slice(l.indexOf("=") + 1), domain: new URL(config.baseUrl).hostname, path: "/" }));
mkdirSync(out, { recursive: true });
const jobs = config.sizes.flatMap((size) => SCREENS.map(([flow, state]) => ({ size, flow, state }))), results = [];
const browser = await chromium.launch();
async function one({ size, flow: flowId, state: stateId }) {
  const flow = JSON.parse(readFileSync(join(dir, "flows", `${flowId}.json`))), name = `${flowId}.${stateId}.${size.id}`, r = { name };
  const options = { viewport: { width: size.width, height: size.height }, deviceScaleFactor: 1, reducedMotion: "reduce", bypassCSP: true };
  const live = await browser.newContext(options), cold = await browser.newContext({ ...options, offline: true });
  const shot = (page, what) => page.screenshot({ path: join(out, `${name}.${what}.png`) });
  try {
    await live.addCookies(cookies);
    for (const p of config.block ?? []) await live.route(p, (x) => x.abort());
    const page = await live.newPage();
    page.setDefaultTimeout(20000);
    await page.goto(config.baseUrl + flow.route, { waitUntil: "load", timeout: 90000 });
    if (flow.ready) await page.waitForSelector(flow.ready); else await page.waitForLoadState("networkidle", { timeout: 5000 }).catch(() => 0);
    await page.addStyleTag({ content: "*{caret-color:transparent!important} nextjs-portal{display:none!important}" });
    const chain = [];
    for (let s = flow.states.find((x) => x.id === stateId); s; s = flow.states.find((x) => x.id === s.from)) chain.unshift(s);
    for (const s of chain) for (const step of s.steps ?? []) {
      if ("click" in step) await page.click(step.click); else if ("fill" in step) await page.fill(step.fill, step.value); else if ("press" in step) await page.keyboard.press(step.press); else await page.waitForSelector(step.waitFor);
    }
    await page.waitForTimeout(Number(waitMs));
    await page.evaluate(settled); await shot(page, "live");
    const t = performance.now(), frozen = await page.evaluate(freeze);
    r.freezeMs = Math.round(performance.now() - t); r.kb = Math.round(frozen.html.length / 1024); r.lost = frozen.lost; r.modal = frozen.modal;
    writeFileSync(join(out, `${name}.html`), frozen.html);
    await page.evaluate(settled); await shot(page, "again");
    await page.addStyleTag({ content: recolour }); await page.waitForTimeout(600); await page.evaluate(settled); await shot(page, "live-new");

    const still = await cold.newPage(), asked = [];
    still.on("request", (q) => { if (!/^(data|about|file):/.test(q.url())) asked.push(q.url().slice(0, 120)); });
    await still.goto("file://" + join(out, `${name}.html`));
    await still.evaluate(wake); await still.evaluate(settled); await shot(still, "frozen");
    const before = await still.evaluate(colours);
    const c = performance.now(); await still.addStyleTag({ content: recolour }); r.recolourMs = Math.round(performance.now() - c);
    await still.waitForTimeout(600); await still.evaluate(settled); await shot(still, "frozen-new");
    const after = await still.evaluate(colours);
    r.reached = `${after.filter((x, i) => x !== before[i]).length}/${after.length}`; r.network = asked;
  } catch (e) { r.error = String(e.message).slice(0, 400); }
  await live.close(); await cold.close(); results.push(r); console.log(JSON.stringify(r));
}
await Promise.all(Array.from({ length: 3 }, async () => { for (let j; (j = jobs.shift()); ) await one(j); }));
await browser.close();
writeFileSync(join(out, "results.json"), JSON.stringify(results, null, 1));
