# showmei 燒味

**AI 話搞掂？Show 未先？**

See every screen of your app on one board. showmei plays through the real app, photographs each state on the way, and hangs the pictures side by side like a siu mei shop window.

- Screens reached by clicks count as much as pages: a lesson step, a dialog, a wrong answer.
- Languages or roles sit next to each other.
- "By layout" puts every screen of one kind together, so odd ones stand out.
- Pictures are disposable. A capture replaces the last one.

It works with any web app that runs in a browser. It does not depend on a framework.

## How it goes

```
 you, on the board                        Claude, in one terminal
 ─────────────────                        ───────────────────────
                                          claude "開工"  → waits for an order
 drag a box, write what to change
 即刻交畀 Claude          ── order ──▶     changes the code, commits
 old and new, side by side ◀─ pictures ─  showmei photographs the screens again
 收貨 / 再改 / 還原        ── answer ─▶     waits for the next one
```

Set up the first two parts once. After that, only part 3.

## 1. Install showmei (once per computer)

You need Rust, Node 22 or later, and Claude Code.

```sh
cd showmei               # this repo
cargo install --path .   # puts `showmei` in ~/.cargo/bin; run it again after an update
showmei setup            # the web worker, and Chromium if Playwright does not have it yet
showmei doctor           # what is installed, and where
```

## 2. Set up an app (once per app)

**a. Add showmei.** In the app's folder:

```sh
showmei init             # adds .showmei/, with a first flow for the home page
```

Set `baseUrl` in `.showmei/showmei.json` to where your app runs, such as `http://localhost:3000`. If the app needs a sign-in, set `session` too, with a **test** account: see [docs/format.md](docs/format.md).

**b. Take the first pictures.** Start your app, then:

```sh
showmei capture
showmei serve            # look at http://localhost:4888, then Ctrl+C
```

**c. Connect Claude Code.** Put this in `.mcp.json` in the app's folder. If the file is already there, add only the `showmei` entry:

```json
{
  "mcpServers": {
    "showmei": { "command": "showmei", "args": ["mcp"], "timeout": 100000000 }
  }
}
```

The long `timeout` lets Claude wait for your next order for hours.

**d. Add the other screens.** A flow lists the steps to each screen. Claude can write them. In the app's folder, run `claude` and say, with the real path to this repo:

> Read /path/to/showmei/docs/format.md. Write flows in .showmei/flows for the main journeys of this app, on every step a user can reach. Run `showmei capture` and repair the flows until nothing fails.

Keep `.showmei/` in git. The pictures are kept elsewhere and can be made again.

## 3. Every day

1. Start your app. It must be running whenever Claude finishes an order.
2. Go to the branch or worktree you want changed. Claude commits there, and is told not to push.
3. In the app's folder:

   ```sh
   claude "開工"
   ```

   The first time, Claude Code asks whether you trust the folder, whether to use the `showmei` server, and whether to allow its tools. Allow `next_order` and `finish_order` for good, so you are not asked again.
4. Open http://localhost:4888. It comes with the session, so `showmei serve` is not needed. The session box shows a green dot, the session's id and 等緊單.
5. Open a screen, drag a box, write what to change, and press 即刻交畀 Claude. Or press 加入清單 to collect several first.
6. When the order says 等你批, compare old and new, and look at every other screen that changed. Then press:
   - **收貨** to accept it
   - **再改**, with a message, for another round
   - **還原** to have Claude revert its commits

You can stay on the board from here. Go back to the terminal only when Claude Code asks for a permission.

## When something does not work

| You see | Do this |
|---|---|
| 未有 Claude 連住 | Run `claude "開工"` in the app's folder. The board shows the exact command. A Claude opened in another folder cannot take the order |
| Claude is open, but not connected | Type `/mcp` there. `showmei` should say connected. If not, check that `showmei doctor` works in a new terminal, then restart Claude |
| 連住，但未等單 | Say 開工 to that Claude |
| 做緊 for a long time | Look at the terminal: Claude may be waiting for a permission |
| "does not answer. Start the app first" | Start the app, or correct `baseUrl` |
| A capture says a state could not be reached | It names the step. Repair that flow, then `showmei capture --flow <id>` |
| No board at port 4888 | Something else uses the port. Use `"args": ["mcp", "--port", "4999"]` |

## Good to know

**Sessions.** An order stays with the session that took it, so another round goes to the Claude that remembers the first. The board shows each session's id. If that session is closed, the board gives the `claude --resume` command, or lets another session take over. After `/clear`, showmei still knows the id from when the session started.

Another MCP client can work too, but showmei then has no session id to resume.

**Captures.** `showmei capture --flow <id>` captures one flow and keeps the other pictures. How to describe your screens: [docs/format.md](docs/format.md). A small example is in `examples/hello`.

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
