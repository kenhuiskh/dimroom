# showmei 燒味

**AI 話搞掂？Show 未先？**

See every screen of your app on one board. showmei plays through the real app, photographs each state on the way, and hangs the pictures side by side like a siu mei shop window.

- Screens reached by clicks count as much as pages: a lesson step, a dialog, a wrong answer.
- Languages or roles sit next to each other.
- "By layout" puts every screen of one kind together, so odd ones stand out.
- Pictures are disposable. A capture replaces the last one.

It works with any web app that runs in a browser. It does not depend on a framework.

## Start

```sh
curl -fsSL https://raw.githubusercontent.com/kenhuiskh/showmei/main/install.sh | sh
cd your-app
showmei
```

This puts one program in `~/.local/bin`, for macOS and Linux, on ARM or Intel. You can also take it from [Releases](https://github.com/kenhuiskh/showmei/releases), keep it anywhere, and run it as `~/Downloads/showmei .` in your app's folder.

If your browser downloaded it, macOS stops it the first time, because the program is not signed by Apple. Choose Open Anyway in System Settings, Privacy & Security, or run `xattr -d com.apple.quarantine ~/Downloads/showmei`. The command above does not have this problem.

You need [Claude Code](https://claude.com/claude-code). showmei checks for the rest each time it starts, and gets what this computer does not have:

| | Used when it is there | Otherwise |
|---|---|---|
| Node | Yours, from version 22 | Its own, from nodejs.org, in `~/.showmei/node` |
| Playwright | | The exact version it needs, in `~/.showmei/worker` |
| Chromium | The one in Playwright's folder | Downloaded there |

It changes nothing else on the computer.

It then opens Claude Code in the same terminal, already told to start work, and opens the board in your browser. The board says what to do next:

1. **連 Claude**: done, once Claude Code has started.
2. **畫地圖**: a new app has no map yet. Press 開始探索, and Claude finds how the app runs, walks through its main journeys and photographs every screen. It does not begin before you press, because this uses tokens.
3. **圈位落單**: open a screen, mark it and say what to change.

The board is at http://localhost:4888. Each app has its own board: when two are open, the second is at 4889. `showmei` prints the address.

Claude Code asks for its own permissions, as always. Allow showmei's `next_order`, `finish_order` and `explore` for good, so you are not asked again.

Every other day it is the same command. Claude commits on the branch you are on and is told not to push, so choose the branch or worktree first.

## Change a screen

Stay on the board:

1. Open a screen, drag a box, write what to change, and press 即刻交畀 Claude.
2. Claude changes the code and commits it. showmei photographs the screens again.
3. Look at old and new, with every other screen that changed. Then 收貨 (accept), 再改 (another round) or 還原 (revert its commits).

## Keep the map up to date

The board shows the journeys in `.showmei/flows`. When the app has new pages, press 更新地圖. Claude walks through the app in a real browser, adds what is new, repairs what is not reached, and takes off what is gone. You see what came and went, and 還原 puts the old map back.

Your Claude plans the work and gives the walking to a subagent with a cheaper model, which it picks itself. To choose the model, set `walker` in `.showmei/showmei.json`.

Claude finds each way once and showmei replays it. So a capture is quick, uses no tokens, and takes the same way every time.

## When something does not work

| You see | Do this |
|---|---|
| 未有 Claude 連住 | Run `showmei` in the app's folder. A Claude opened another way is not connected |
| 連住，但未等單 | Say 開工 to that Claude |
| 做緊 for a long time | Look at the terminal: Claude may be waiting for a permission |
| Claude says showmei is missing | Type `/mcp` there to see why |
| "does not answer. Start the app first" | Start the app, or correct `baseUrl` in `.showmei/showmei.json` |
| 去唔到 on a picture | Press 更新地圖 |

## Good to know

**Sessions.** An order stays with the session that took it, so another round goes to the Claude that remembers the first. The board shows each session's id. If that session is closed, the board gives the command to open it again, or lets another session take over. After `/clear`, showmei still knows the id from when the session started.

**Without the `showmei` command.** To have showmei in every Claude session of an app, put this in its `.mcp.json`, and say 開工 when you want orders. Another MCP client can work too, but showmei then has no session id to resume.

```json
{ "mcpServers": { "showmei": { "command": "showmei", "args": ["mcp"], "timeout": 100000000 } } }
```

**What an order costs.** Each finished order shows how long it took and how many tokens it used, subagents included. The numbers come from the records Claude Code keeps on this computer, and are only counts. They are not the share of your plan: for that, type `/usage` in Claude Code.

**Captures.** `showmei capture` takes all pictures again, and `showmei serve` shows the board without Claude. `showmei capture --flow <id>` captures one flow and keeps the other pictures. How to describe your screens: [docs/format.md](docs/format.md). A small example is in `examples/hello`.

**Only capture projects you trust.** Like a Makefile, a project can run commands: `session` runs in your shell.

## Where things are

| What | Where | Remove it |
|---|---|---|
| Your flows and settings | `.showmei/` in your app; keep it in git | by hand |
| Pictures | `~/.showmei/captures` | `showmei clean` |
| Orders, and the old pictures of open ones | `~/.showmei/orders` | by hand; `clean` keeps them |
| Web worker (Playwright, exact version), and Node if showmei brought it | `~/.showmei/worker`, `~/.showmei/node` | `showmei clean --all` |
| Chromium | Playwright's own folder, `~/Library/Caches/ms-playwright` on a Mac, or `PLAYWRIGHT_BROWSERS_PATH` when you set it. `showmei doctor` shows which | `npx playwright uninstall` |

Set `SHOWMEI_HOME` to use another folder than `~/.showmei`. `showmei doctor` lists everything with its size.

## Parts

| Part | Written in | Job |
|---|---|---|
| `src/` | Rust | Commands, projects, storage, orders, finding the way through an app, the board's server, the MCP server |
| `worker/web.mjs` | JavaScript, Playwright | Plays flows in Chromium and takes the pictures |
| `board/index.html` | One page, no build step | The board |

The core only knows the worker's protocol, so another worker can photograph Mac apps later.

## Build it yourself

You need Rust.

```sh
cargo install --path .       # for this computer: puts showmei in ~/.cargo/bin
scripts/release.sh           # for others: all four systems, in dist/
```

## Test

```sh
cargo test && cargo clippy --all-targets
```

## Not built yet

A Mac app worker.

## License

[MIT](LICENSE)
