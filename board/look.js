// Colours of a frozen page: finds every one in its styles, sorts them into a few parts such as background, text and
// main colour, and moves each part together. No AI, and no need to know how the app names its colours.
const Look = (() => {
  // ---------- one colour. Inside, a colour is { L, C, h, a } in OKLCH: L and C from 0, h in degrees.
  const probe = document.createElement("i"), known = new Map();
  /** Reads any way CSS can write a colour. */
  function read(text) {
    if (!known.has(text)) {
      if (!probe.isConnected) { probe.hidden = true; document.body.append(probe); }
      probe.style.color = ""; probe.style.color = `oklch(from ${text} l c h / alpha)`;
      const m = probe.style.color && getComputedStyle(probe).color.match(/^oklch\(([^)]*)\)/);
      const [L, C, h, a] = m ? m[1].split(/[\s/]+/).map((n) => parseFloat(n) || 0) : [];
      known.set(text, m ? { L, C, h, a: m[1].includes("/") ? a : 1 } : null);
    }
    return known.get(text);
  }
  const ab = ({ C, h }) => [C * Math.cos((h * Math.PI) / 180), C * Math.sin((h * Math.PI) / 180)];
  const polar = (L, a, b, alpha = 1) => ({ L, C: Math.hypot(a, b), h: ((Math.atan2(b, a) * 180) / Math.PI + 360) % 360, a: alpha });
  const linear = ({ L, C, h }) => {
    const [a, b] = ab({ C, h }), l = (L + 0.3963377774 * a + 0.2158037573 * b) ** 3, m = (L - 0.1055613458 * a - 0.0638541728 * b) ** 3, s = (L - 0.0894841775 * a - 1.291485548 * b) ** 3;
    return [4.0767416621 * l - 3.3077115913 * m + 0.2309699292 * s, -1.2684380046 * l + 2.6097574011 * m - 0.3413193965 * s, -0.0041960863 * l - 0.7034186147 * m + 1.707614701 * s];
  };
  /** Red, green and blue from 0 to 1. A colour that screens cannot show loses strength, not its hue. */
  function rgb(c) {
    let now = c, v = linear(now);
    for (let i = 0; i < 40 && v.some((x) => x < -0.0005 || x > 1.0005); i++) { now = { ...now, C: now.C * 0.93 }; v = linear(now); }
    return v.map((x) => Math.min(1, Math.max(0, x))).map((x) => (x <= 0.0031308 ? 12.92 * x : 1.055 * x ** (1 / 2.4) - 0.055));
  }
  const hex = (c) => "#" + rgb(c).map((x) => Math.round(x * 255).toString(16).padStart(2, "0")).join("");
  const light = (c) => { const [r, g, b] = rgb(c).map((x) => (x <= 0.04045 ? x / 12.92 : ((x + 0.055) / 1.055) ** 2.4)); return 0.2126 * r + 0.7152 * g + 0.0722 * b; };
  /** The contrast that accessibility rules speak of, from 1 to 21. */
  const contrast = (a, b) => { const [x, y] = [light(read(a)), light(read(b))].sort((p, q) => q - p); return (x + 0.05) / (y + 0.05); };
  const triple = { rgb: (c) => rgb(c).map((x) => Math.round(x * 255)).join(" "), hsl: (c) => {
    const [r, g, b] = rgb(c), x = Math.max(r, g, b), n = Math.min(r, g, b), l = (x + n) / 2, d = x - n;
    const h = d ? (x === r ? ((g - b) / d + 6) % 6 : x === g ? (b - r) / d + 2 : (r - g) / d + 4) * 60 : 0;
    return `${h.toFixed(1)} ${(d ? (d / (1 - Math.abs(2 * l - 1))) * 100 : 0).toFixed(1)}% ${(l * 100).toFixed(1)}%`;
  } };

  // ---------- the colours in a style sheet
  const COLOUR = /#(?:[0-9a-f]{8}|[0-9a-f]{6}|[0-9a-f]{3,4})(?![\w-])|(?<![\w-])(?:rgba?|hsla?|hwb|oklch|oklab|lab|lch)\([^()]*\)|(?<![\w-])(?:white|black)(?![\w-])/gi;
  const BREAKS = /\/\*[\s\S]*?\*\/|"(?:\\[\s\S]|[^"\\])*"|'(?:\\[\s\S]|[^'\\])*'|url\([^)]*\)|[{};]/g;
  /**
   * Cuts CSS into text and colours: strings, and marks { text, name, c, way } between them. Selectors, strings and
   * addresses stay text: `#fade` may be an id. `channels` are variables that hold bare numbers, for rgb(var(--x)).
   */
  function cut(css, channels = new Map()) {
    const out = []; let start = 0, holes = [], m;
    const put = (x) => { if (typeof x === "string" && typeof out.at(-1) === "string") out[out.length - 1] += x; else out.push(x); };
    const flush = (end, declares) => {
      const raw = css.slice(start, end), head = declares && raw.match(/^(?:\s|\/\*[\s\S]*?\*\/)*([\w-]+)\s*:/);
      if (!head || /^(font|content|grid-|animation|transition)/.test(head[1])) put(raw);
      else {
        const name = head[1], way = channels.get(name); let at = head[0].length; put(raw.slice(0, at));
        const bare = way && raw.slice(at).match(/^(\s*)([\d.]+(?:deg)?[\s,]+[\d.]+%?[\s,]+[\d.]+%?)(?=\s*(?:!|$))/), c = bare && read(`${way}(${bare[2].replaceAll(",", " ")})`);
        if (c) { put(bare[1]); put({ text: `${way}(${bare[2]})`, name, c, way }); at += bare[0].length; }
        else for (const x of raw.matchAll(COLOUR)) {
          const spot = start + x.index, c = x.index >= at && !holes.some(([a, b]) => spot >= a && spot < b) && read(x[0]);
          if (!c || !c.a) continue;
          put(raw.slice(at, x.index)); put({ text: x[0], name, c }); at = x.index + x[0].length;
        }
        put(raw.slice(at));
      }
      start = end; holes = [];
    };
    BREAKS.lastIndex = 0;
    while ((m = BREAKS.exec(css))) {
      if (m[0].length > 1) { holes.push([m.index, m.index + m[0].length]); continue; }
      flush(m.index, m[0] !== "{"); put(m[0]); start = m.index + 1;
    }
    flush(css.length, true);
    return out;
  }
  /** Variables used as rgb(var(--x)) or hsl(var(--x)): their values are bare numbers. */
  const channels = (css) => new Map([...css.matchAll(/\b(rgb|hsl)a?\(\s*var\(\s*(--[\w-]+)/gi)].map((m) => [m[2], m[1].toLowerCase()]));

  // ---------- the parts of a look
  const apart = (a, b) => { const d = Math.abs(a - b) % 360; return Math.min(d, 360 - d); };
  /** Grey, or nearly: paper, ink, lines. */
  const plain = (c) => c.C < 0.03 || (c.L > 0.88 && c.C < 0.05) || (c.L < 0.37 && c.C < 0.065);

  /** The main colours of a page, from `uses`: { c, area, text, act }. ground is the background and ink the text; c1 is the colour of buttons and links, and c2 to c4 are the others. */
  function parts(uses) {
    const sum = new Map();
    // Seen often says more than seen large: the wood behind one photograph is not the colour of the app.
    for (const { c, area = 0, text = 0, act = false } of uses) { const k = hex(c), s = sum.get(k) ?? { c: { ...c, a: 1 }, area: 0, text: 0, often: 0 }; s.area += area * c.a; s.text += text * c.a; s.often += Math.sqrt((area + text) * c.a) * (act ? 4 : 1); sum.set(k, s); }
    const all = [...sum].map(([k, s]) => ({ k, ...s })), most = (list, by) => list.reduce((a, b) => (!a || by(b) > by(a) ? b : a), null);
    const ground = most(all.filter((x) => plain(x.c)), (x) => x.area)?.k ?? "#ffffff", dark = read(ground).L < 0.5;
    const ink = most(all.filter((x) => x.text && plain(x.c) && x.c.L < 0.6 !== dark), (x) => x.text)?.k ?? (dark ? "#f2f2f2" : "#1c1c1c");
    const groups = [];
    for (const x of all.filter((x) => x.c.C >= 0.06 && !plain(x.c)).sort((a, b) => b.often - a.often)) {
      const g = groups.find((g) => apart(g.h, x.c.h) < 26); if (g) g.sum += x.often; else groups.push({ k: x.k, h: x.c.h, sum: x.often });
    }
    const total = groups.reduce((n, g) => n + g.sum, 0);
    return { ground, ink, ...Object.fromEntries(groups.sort((a, b) => b.sum - a.sum).filter((g) => g.sum > total * 0.01).slice(0, 4).map((g, i) => [`c${i + 1}`, g.k])) };
  }

  /** The part a colour belongs to, or null when it is a colour of its own. */
  function partOf(c, first) {
    // When two are about as near, the main colour wins.
    const ground = read(first.ground), dark = ground.L < 0.5, near = Object.keys(first).filter((k) => k[0] === "c").map((k) => [k, apart(read(first[k]).h, c.h) * (k === "c1" ? 0.6 : 1)]).sort((a, b) => a[1] - b[1])[0];
    if (plain(c)) {
      const back = c.L > 0.6 !== dark;
      // A pale tint goes with the colour it is a tint of. The pale red behind an error belongs to neither, so it stays.
      if (back && !dark && c.C > 0.012 && (ground.C < 0.008 || apart(ground.h, c.h) > 40)) return near && near[1] < 30 ? near[0] : null;
      return back ? "ground" : "ink";
    }
    return near && near[1] < 30 ? near[0] : null;
  }

  const clamp = (n) => Math.min(1, Math.max(0, n));
  /** Moves a colour as its part moved, from `was` to `to`. */
  function move(c, part, was, to) {
    if (part[0] === "c") {
      // Lightness bends so that black stays black, white stays white, and the main shade lands exactly.
      const L = c.L <= was.L ? (c.L / Math.max(was.L, 0.01)) * to.L : 1 - ((1 - c.L) * (1 - to.L)) / Math.max(1 - was.L, 0.01);
      return { L: clamp(L), C: c.C * Math.min(4, to.C / Math.max(was.C, 0.02)), h: to.h + (((c.h - was.h + 540) % 360) - 180) * 0.4, a: c.a };
    }
    const d = c.L - was.L, turned = was.L < 0.5 !== to.L < 0.5;
    // From light to dark, what stood out by being darker stands out by being lighter, and the other way round.
    const L = to.L + (!turned ? d : part === "ink" ? -d : to.L < 0.5 ? Math.abs(d) : -Math.abs(d) * 0.5), [a, b] = ab(c), [wa, wb] = ab(was), [ta, tb] = ab(to);
    // Of the tint it had beside its part, a little stays. All of it would turn a bluish black purple on a neutral look.
    return polar(clamp(L), (a - wa) * 0.3 + ta, (b - wb) * 0.3 + tb, c.a);
  }

  /** What each mark becomes when the look goes from `first` to `now`: null means that it stays. */
  function change(mark, first, now) {
    const { c, name } = mark;
    // White words stand on a coloured button, not on the page.
    if (name === "color" && c.L > 0.93 && read(first.ground).L > 0.5) return null;
    // A shadow stays a shadow.
    if (c.a < 1 && c.C < 0.005 && c.L < 0.05) return null;
    const part = partOf(c, first), g = read(first.ground), to = read(now.ground);
    // On a page that turned dark a pale tint would glow, and the light words on it would be lost.
    if (part?.[0] === "c" && g.L > 0.5 && to.L < 0.5 && c.L > 0.85 && c.C < 0.06) return { L: to.L + 0.1, C: Math.min(0.04, c.C), h: read(now[part]).h, a: c.a };
    return !part || !now[part] || now[part] === first[part] ? null : move(c, part, read(first[part]), read(now[part]));
  }
  const write = (c, way) => (way ? triple[way](c) : c.a < 1 ? `${hex(c)}${Math.round(c.a * 255).toString(16).padStart(2, "0")}` : hex(c));

  // ---------- a frozen page
  const ATTRIBUTES = ["fill", "stroke", "stop-color", "flood-color", "color", "bgcolor"];
  /** Everything in a document that holds a colour. `wear` puts a look on it. */
  function dress(doc) {
    const styles = [...doc.querySelectorAll("style")], names = channels(styles.map((s) => s.textContent).join("\n")), places = [];
    // A drawing with many colours, such as a logo, is a picture and stays as it is.
    const drawn = new Set([...doc.querySelectorAll("svg")].filter((s) => {
      const all = [s, ...s.querySelectorAll("*")].flatMap((e) => ["fill", "stroke", "stop-color"].map((a) => e.getAttribute(a))).filter((v) => v && !/^(none|currentcolor|url|var)/i.test(v)).map(read).filter((c) => c?.a);
      const hues = []; for (const c of all) if (c.C > 0.05 && !hues.some((h) => apart(h, c.h) < 30)) hues.push(c.h);
      return hues.length > 2 || new Set(all.map(hex)).size > 4;
    }));
    const add = (css, put) => { const bits = cut(css, names); if (bits.some((b) => typeof b !== "string")) places.push({ bits, put, last: null }); };
    for (const s of styles) add(s.textContent, (v) => (s.textContent = v));
    for (const e of doc.querySelectorAll("[style]")) add(e.getAttribute("style"), (v) => e.setAttribute("style", v));
    for (const a of ATTRIBUTES) for (const e of doc.querySelectorAll(`[${a}]`)) if (!drawn.has(e.closest("svg"))) add(`${a}:${e.getAttribute(a)}`, (v) => e.setAttribute(a, v.slice(a.length + 1)));
    const marks = places.flatMap((p) => p.bits.filter((b) => typeof b !== "string"));
    const wear = (first, now) => {
      for (const p of places) {
        const next = p.bits.map((b) => { if (typeof b === "string") return b; const c = change(b, first, now); return c ? write(c, b.way) : b.way ? b.text.slice(b.way.length + 1, -1) : b.text; }).join("");
        if (next !== p.last) p.put((p.last = next));
      }
    };
    return { marks, wear, uses: () => uses(doc) };
  }

  /** What is seen, and how much of it. */
  function uses(doc) {
    const out = [], view = doc.defaultView, see = (text, more) => { const c = read(text); if (c?.a > 0.05) out.push({ c, ...more }); };
    for (const e of doc.body ? [doc.documentElement, doc.body, ...doc.body.querySelectorAll("*")] : []) {
      const r = e.getBoundingClientRect(), root = e === doc.body || e === doc.documentElement, w = Math.max(0, Math.min(r.right, view.innerWidth) - Math.max(r.left, 0)), h = Math.max(0, Math.min(r.bottom, view.innerHeight) - Math.max(r.top, 0)), area = root ? view.innerWidth * view.innerHeight : w * h;
      if (!area || (e.checkVisibility && !e.checkVisibility({ opacityProperty: true, visibilityProperty: true }))) continue;
      const s = view.getComputedStyle(e), act = !!e.closest("a,button,input,select,summary,[role=button],[role=link],[role=tab]"), words = [...e.childNodes].reduce((n, k) => n + (k.nodeType === 3 ? k.data.trim().length : 0), 0);
      // Behind a picture that fills it, a background is not seen.
      if (![...e.children].some((k) => k.matches("img,picture,video,canvas") && k.getBoundingClientRect().width * k.getBoundingClientRect().height > area * 0.8)) see(s.backgroundColor, { area, act });
      if (s.backgroundImage.includes("gradient")) for (const m of s.backgroundImage.replace(/url\([^)]*\)/g, "").matchAll(COLOUR)) see(m[0], { area: area / 4, act });
      // A letter covers about this many pixels.
      if (words) see(s.color, { text: words * parseFloat(s.fontSize) ** 2 * 0.15, act });
      if (parseFloat(s.borderTopWidth)) see(s.borderTopColor, { area: 2 * (w + h) * parseFloat(s.borderTopWidth), act });
      if (e.ownerSVGElement && s.fill !== "none") see(s.fill, { area: area / 3, act });
    }
    return out;
  }

  /** The colours that change, as a list for the AI: the most used first. */
  function swaps(marks, first, now) {
    const all = new Map();
    for (const m of marks) {
      const c = change(m, first, now), old = hex(m.c); if (!c || hex(c) === old) continue;
      const to = hex(c), key = `${old} ${to}`, s = all.get(key) ?? { from: old, to, names: new Set(), n: 0 };
      s.n++; // Tailwind's own inner names are of no use to find a colour by.
      if (m.name.startsWith("--") && !m.name.startsWith("--tw-")) s.names.add(m.name); all.set(key, s);
    }
    return [...all.values()].sort((a, b) => b.names.size - a.names.size || b.n - a.n).slice(0, 160).map(({ from, to, names }) => ({ from, to, names: [...names].slice(0, 8) }));
  }

  /** Looks to begin from. Background, text and main colour; the other parts stay. */
  const IDEAS = [["#f4f6f8", "#16202c", "#1f4b99"], ["#ffffff", "#1a1a1a", "#c2371b"], ["#f3f5ef", "#1f2a1c", "#3f6b2a"], ["#f7f2f5", "#2b1a26", "#9a2a5c"], ["#eef3f4", "#10272b", "#0b6b7a"], ["#f6f4ef", "#2a211c", "#a4552a"]].map(([ground, ink, c1]) => ({ ground, ink, c1 }));

  const order = (look) => ["ground", "ink", "c1", "c2", "c3", "c4"].filter((k) => look[k]);
  /** The look as a row of colours. */
  const row = (look) => order(look).map((k) => look[k]);
  const turnsDark = (first, now) => read(first.ground).L > 0.5 && read(now.ground).L < 0.5;

  return { order, row, turnsDark, read, hex, contrast, cut, channels, parts, partOf, move, change, write, dress, swaps, IDEAS };
})();
