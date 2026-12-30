# Projects, flows and the worker

## `.dimroom/dimroom.json`

| Field | Meaning |
|---|---|
| `name` | Shown on the board |
| `baseUrl` | Where the app runs. `capture --url` replaces it for one run |
| `sizes` | `id`, `name`, `width`, `height`, and `scale` (pixel density, 2 when left out) |
| `variants` | The same screens seen another way, such as a language or role: `id`, `name`, and an optional `session` |
| `hide` | Selectors of things that are not part of the app, such as a development badge |
| `block` | Addresses the app must not reach during a capture, as Playwright patterns such as `**/api/save*`. Use it to keep a capture from saving anything |
| `stepTimeoutMs` | How long a step may wait. 10000 when left out |
| `walker` | The model of the subagent that walks through the app for a new map. Left out, the AI picks one cheaper than its own; `same` lets the session do it itself |

`session` is a shell command that signs in a **test** account. It runs in the app's folder with `DIMROOM_BASE_URL` set, once per capture, and prints one item per line: `name=value` for a cookie, or `localStorage:name=value`. dimroom never stores or prints the values.

## `.dimroom/flows/<id>.json`

```json
{
  "id": "shop",
  "name": "Order lunch",
  "route": "/",
  "ready": "#order",
  "states": [
    { "id": "home", "name": "Shop", "layout": "page" },
    { "id": "order", "name": "Order", "layout": "dialog", "from": "home",
      "steps": [{ "click": "#order" }, { "waitFor": "dialog[open]" }],
      "back": [{ "press": "Escape" }] },
    { "id": "step-2", "name": "Step 2", "layout": "page", "from": "home", "steps": [{ "click": "#next" }] }
  ]
}
```

A flow opens `route` once, waits for `ready`, and visits its states in order.

| State field | Meaning |
|---|---|
| `from` | The earlier state these steps start from. Give only the steps that are new |
| `steps` | `click`, `fill` with `value`, `press`, or `waitFor`. Selectors are Playwright's |
| `back` | Steps that return to `from`, such as closing a dialog. Without it, dimroom opens the route again and replays the way there |
| `fresh` | For a state without `from`: `false` means its steps work from any earlier state, so the page is not opened again |
| `whole` | `true` photographs the whole page, up to 12 windows high, in place of what the window shows. Use it for pages people read by scrolling, such as a home page or an article. Leave it out for app screens: a bar fixed to the window would cover the middle of the picture |
| `chapter` | The part of the journey a screen belongs to. Neighbours with the same words are shown together. Without any chapters, names such as "Part 2 · Question" are split at the dot |
| `layout` | The kind of screen in plain words, such as form or wrong answer. The board filters by it, so use few: about ten for the whole app |

A flow can also have `group` (the part of the app), `summary` (one sentence for the owner), `cover` (the id of the state whose picture stands for the flow), `whole` (for all its states), and `sizes` or `variants` (lists of ids) to use only some of them. Ids use lowercase letters, digits and hyphens.

When a state fails, the states that start from it are skipped and the rest go on.

Claude writes these files with the `explore` tool of `dimroom mcp`, which saves only steps that worked in a real browser. You can also write them by hand.

## Worker protocol

The core starts the worker, writes one JSON job to its standard input, and reads one JSON event per line from its output.

Job: `baseUrl`, `outDir`, `jobs` (flows at once), `stepTimeoutMs`, `hide`, `block`, `guessed`, and `plays`. Each play is one `flow`, `size` and `variant` (with its `cookies` and `localStorage`).

With `freeze`, a list of `flow/state`, the worker takes no normal pictures. For each of these states it writes `<flow>.<state>.<variant>.<size>.html`, the page as one file without scripts; `.webp`, a picture of the app; and `.frozen.webp`, a picture of that file. Its `shot` then has the HTML as `file`, and `lost`: what could not come along.

With `render`, a list of `html`, `size` and `file`, the worker only photographs these HTML files, without a network.

| Event | Fields |
|---|---|
| `shot` | `flow`, `state`, `variant`, `size`, `file` (WebP, relative to `outDir`), `height` (CSS pixels, only for a whole page longer than the window), `below` (`true` when the page goes on below the picture), `bytes`, `ms` |
| `failed` | `flow`, `state`, `variant`, `size`, `problem` |
| `drop` | `selector`: a wait from the job's `guessed` list that does not hold in this size or language |
| `fatal` | `problem`. Nothing is saved, and the last capture stays |
| `done` | none |

`web.mjs --explore` keeps one page open instead. Each line in has `open` (a page, as in a job) or `steps`, and each line out has `done` (steps that worked), `problem`, `url`, `title`, `controls` and `picture`.

Beside each picture the worker writes a `.json` file with the same name: a list of what can be seen there, each with `name` (how the page names the element), `text`, and `at` (x, y, width and height as parts of the picture). The board uses it to say what is inside a marked box.
