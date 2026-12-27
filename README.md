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

## Change a screen

Connect Claude Code once, with a `.mcp.json` in your app:

```json
{ "mcpServers": { "showmei": { "command": "showmei", "args": ["mcp"], "timeout": 100000000 } } }
```

Then, in your app's folder, run `claude "開工"`. The board comes with it at http://localhost:4888, and you can stay there:

1. Open a screen, drag a box, write what to change, and press 即刻交畀 Claude.
2. Claude takes the order, changes the code and commits it. showmei photographs the screens again.
3. Look at old and new, with every other screen that changed. Then 收貨 (accept), 再改 (another round) or 還原 (revert its commits).

Claude's `next_order` call stays open until you send something, so you say 開工 once. Waiting costs nothing.

**Sessions.** An order stays with the session that took it, so another round goes to the Claude that remembers the first. The board shows each session's id. If that session is closed, the board gives the `claude --resume` command, or lets another session take over. After `/clear`, showmei still knows the id from when the session started.

Your app must be running when an order is finished. Another MCP client can work too, but showmei then has no session id to resume.

How to describe your screens: [docs/format.md](docs/format.md). A small example is in `examples/hello`.

**Only capture projects you trust.** Like a Makefile, a project can run commands: `session` runs in your shell.

## Where things are

| What | Where | Remove it |
|---|---|---|
| Your flows and settings | `.showmei/` in your app; keep it in git | by hand |
| Pictures | `~/.showmei/captures` | `showmei clean` |
| Orders, and the old pictures of open ones | `~/.showmei/orders` | by hand; `clean` keeps them |
| Web worker (Playwright, exact version) | `~/.showmei/worker` | `showmei clean --all` |
| Chromium | Playwright's shared folder; `showmei doctor` shows it | `npx playwright uninstall` |

Set `SHOWMEI_HOME` to use another folder than `~/.showmei`. `showmei doctor` lists everything with its size.

## Parts

| Part | Written in | Job |
|---|---|---|
| `src/` | Rust | Commands, projects, storage, orders, the board's server, the MCP server |
| `worker/web.mjs` | JavaScript, Playwright | Plays flows in Chromium and takes the pictures |
| `board/index.html` | One page, no build step | The board |

The core only knows the worker's protocol, so another worker can photograph Mac apps later.

## Test

```sh
cargo test && cargo clippy --all-targets
```

## Not built yet

1. An AI session that explores an app and writes its flows.
2. A Mac app worker.
