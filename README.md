# showmei 燒味

**AI 話搞掂？Show 未先？**

See every screen of your app on one board. showmei plays through the real app, photographs each state on the way, and hangs the pictures side by side like a siu mei shop window.

- Screens reached by clicks count as much as pages: a lesson step, a dialog, a wrong answer.
- Languages or roles sit next to each other.
- "By layout" puts every screen of one kind together, so odd ones stand out.
- Pictures are disposable. A capture replaces the last one.

It works with any web app that runs in a browser. It does not depend on a framework.

## Start

You need Rust, and Node 22 or later.

```sh
cargo install --path .
showmei setup            # the web worker, and Chromium if Playwright does not have it yet

cd your-app
showmei init             # adds .showmei/
showmei capture          # with your app running
showmei serve            # http://localhost:4888
```

`showmei capture --flow <id>` captures one flow and keeps the other pictures. The command fails if a state could not be reached, and says which step stopped it.

How to describe your screens: [docs/format.md](docs/format.md). A small example is in `examples/hello`.

**Only capture projects you trust.** Like a Makefile, a project can run commands: `session` runs in your shell.

## Where things are

| What | Where | Remove it |
|---|---|---|
| Your flows and settings | `.showmei/` in your app; keep it in git | by hand |
| Pictures | `~/.showmei/captures` | `showmei clean` |
| Web worker (Playwright, exact version) | `~/.showmei/worker` | `showmei clean --all` |
| Chromium | Playwright's shared folder; `showmei doctor` shows it | `npx playwright uninstall` |

Set `SHOWMEI_HOME` to use another folder than `~/.showmei`. `showmei doctor` lists everything with its size.

## Parts

| Part | Written in | Job |
|---|---|---|
| `src/` | Rust | Commands, projects, storage, the board's server |
| `worker/web.mjs` | JavaScript, Playwright | Plays flows in Chromium and takes the pictures |
| `board/index.html` | One page, no build step | The board |

The core only knows the worker's protocol, so another worker can photograph Mac apps later.

## Test

```sh
cargo test && cargo clippy --all-targets
```

## Not built yet

1. **Orders:** mark a screen, write what to change, and let an AI agent collect it over MCP and return it for approval.
2. Compare with the last approved pictures.
3. A Mac app worker.
