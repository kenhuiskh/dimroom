<h1><picture><source media="(prefers-color-scheme: dark)" srcset="assets/logo-dark.svg"><img alt="dimroom" src="assets/logo-light.svg" width="456"></picture></h1>

**There is Lightroom, there is the darkroom. This is the dimroom: AI says it is done, you look first.**

AI 話搞掂？睇過先。 掂未 (*dim mei*) is Cantonese for "is it done yet?", and 800 is the film for dim light.

See every screen of your app on one board. dimroom plays through the real app, photographs each state on the way, and lays the pictures out like a contact sheet in a darkroom.

- Screens reached by clicks count as much as pages: a lesson step, a dialog, a wrong answer.
- Languages or roles sit next to each other.
- A map on the left lists every flow, its chapters and its screens, in names the AI writes for people. ⌘K searches it.
- "By kind" puts every screen of one kind together, so odd ones stand out.
- The board speaks English, written Chinese (書面語) and Cantonese (廣東話). Choose at the bottom left.
- Pictures are disposable. A capture replaces the last one.

It works with any web app that runs in a browser. It does not depend on a framework.

## Start

```sh
curl -fsSL https://raw.githubusercontent.com/kenhuiskh/dimroom/main/install.sh | sh
cd your-app
dimroom
```

This puts one program in `~/.local/bin`, for macOS and Linux, on ARM or Intel. You can also take it from [Releases](https://github.com/kenhuiskh/dimroom/releases), keep it anywhere, and run it as `~/Downloads/dimroom .` in your app's folder.

If your browser downloaded it, macOS stops it the first time, because the program is not signed by Apple. Choose Open Anyway in System Settings, Privacy & Security, or run `xattr -d com.apple.quarantine ~/Downloads/dimroom`. The command above does not have this problem.

You need [Claude Code](https://claude.com/claude-code). dimroom checks for the rest each time it starts, and gets what this computer does not have:

| | Used when it is there | Otherwise |
|---|---|---|
| Node | Yours, from version 22 | Its own, from nodejs.org, in `~/.dimroom/node` |
| Playwright | | The exact version it needs, in `~/.dimroom/worker` |
| Chromium | The one in Playwright's folder | Downloaded there |

It changes nothing else on the computer.

It then opens Claude Code in the same terminal, already told to start work, and opens the board in your browser. The board says what to do next:

1. **Connect an AI**: done, once Claude Code has started.
2. **Make the map**: a new app has no map yet. Press Start exploring, and Claude finds how the app runs, walks through its main journeys and photographs every screen. It does not begin before you press, because this uses tokens.
3. **Mark a screen**: open a screen, mark it and say what to change.

The board is at http://localhost:4888. Each app has its own board: when two are open, the second is at 4889. `dimroom` prints the address.

Claude Code asks for its own permissions, as always. Allow dimroom's `next_order`, `finish_order` and `explore` for good, so you are not asked again.

Every other day it is the same command. Claude commits on the branch you are on and is told not to push, so choose the branch or worktree first.

## Change a screen

Stay on the board:

1. Open a screen, drag a box, write what to change, and press Send to Claude.
2. Claude changes the code and commits it. dimroom photographs the screens again.
3. Look at old and new, with every other screen that changed. Then Accept, Change again (another round) or Undo (revert its commits).

## Try new colours

The fitting room (試身室) is for an app that looks too much like every other AI-made app. Try colours on your own screens first, and change code only when you like what you see.

1. Open Fitting room beside the map and choose up to six screens. One of each common kind is chosen for you. Your app must be running.
2. dimroom freezes each screen as one file on this computer, and says so when a frozen screen does not look like the app.
3. Change the background, the text and the main colours, or begin from an idea. All screens change at once. This uses no AI and no tokens, and does not touch your app.
4. Keep the looks you like. The history only grows, and shows which look came from which.
5. Press "I take this one". Claude gets the list of old and new colours and a picture of each screen as it must be. When it is done, dimroom says how much of each screen looks as you chose.

It finds the colours in the styles themselves, whether they are in variables or written out in a rule. Photographs, drawings with many colours, and canvas or 3D scenes stay as they are. Layout does not change here: for that, mark a screen. A dark look made from a light app is only a start, because dark needs more than other colours.

## Keep the map up to date

The board shows the journeys in `.dimroom/flows`. When the app has new pages, press Update beside Map. Claude walks through the app in a real browser, adds what is new, repairs what is not reached, and takes off what is gone. You see what came and went, and Undo puts the old map back.

To make an existing map easier to read, choose "Only tidy the names". The AI writes clear names, chapters and one-line summaries in the board's language. It opens no browser, so it uses far fewer tokens, and dimroom refuses the result if anything but names is different.

Your Claude plans the work and gives the walking to a subagent with a cheaper model, which it picks itself. To choose the model, set `walker` in `.dimroom/dimroom.json`.

Claude finds each way once and dimroom replays it. So a capture is quick, uses no tokens, and takes the same way every time.

## When something does not work

| You see | Do this |
|---|---|
| No AI connected | Run `dimroom` in the app's folder. A Claude opened another way is not connected |
| Connected, not waiting | Say "start work" or 開工 to that session |
| In progress for a long time | Look at the terminal: Claude may be waiting for a permission |
| Claude says dimroom is missing | Type `/mcp` there to see why |
| "does not answer. Start the app first" | Start the app, or correct `baseUrl` in `.dimroom/dimroom.json` |
| Not reached, on a picture | Press Update beside Map |

**As an app.** In Chrome or Edge, choose Install in the address bar while the board is open. It gets a window and a Dock icon of its own. The board still needs `dimroom` to be running, and an installed board belongs to its address, so it shows the app that has that port.

**The mark** at the top left says how things stand: a red loop being drawn while the AI works, a dotted one while an order waits in line, a whole one when something is for you to check, and a tick for a moment when the last one is accepted. The browser tab shows the same.

## If you had showmei

dimroom was called showmei up to v0.0.3. The first run moves `.showmei` in your app and `~/.showmei` to the new name, with your map, orders and pictures. Then delete the old program: `rm ~/.local/bin/showmei`. Claude Code asks for its permissions again, because the tools have a new name.

## Good to know

**Sessions.** An order stays with the session that took it, so another round goes to the Claude that remembers the first. The board shows each session's id. If that session is closed, the board gives the command to open it again, or lets another session take over. After `/clear`, dimroom still knows the id from when the session started.

**Without the `dimroom` command.** To have dimroom in every Claude session of an app, put this in its `.mcp.json`, and say 開工 or "start work" when you want orders, or type `/mcp__dimroom__start`.

```json
{ "mcpServers": { "dimroom": { "command": "dimroom", "args": ["mcp"], "timeout": 100000000 } } }
```

**With another AI tool.** Any program that speaks MCP can take orders. It must run in the app's folder, and let a tool call stay open for hours. For Codex, put this in `~/.codex/config.toml`, start `codex` in the app's folder and say "start work":

```toml
[mcp_servers.dimroom]
command = "dimroom"
args = ["mcp"]
tool_timeout_sec = 86400
```

dimroom cannot open such a session again for you, and does not know its tokens.

**What an order costs.** Each finished order shows how long it took and how many tokens it used, subagents included. The numbers come from the records Claude Code keeps on this computer, and are only counts. They are not the share of your plan: for that, type `/usage` in Claude Code.

**Captures.** `dimroom capture` takes all pictures again, and `dimroom serve` shows the board without Claude. `dimroom capture --flow <id>` captures one flow and keeps the other pictures. How to describe your screens: [docs/format.md](docs/format.md). A small example is in `examples/hello`.

**Only capture projects you trust.** Like a Makefile, a project can run commands: `session` runs in your shell.

## Where things are

| What | Where | Remove it |
|---|---|---|
| Your flows and settings | `.dimroom/` in your app; keep it in git | by hand |
| Pictures | `~/.dimroom/captures` | `dimroom clean` |
| Orders, and the old pictures of open ones | `~/.dimroom/orders` | by hand; `clean` keeps them |
| Frozen screens and the looks tried on them. They hold what the screens showed | `~/.dimroom/fittings` | on the board; `clean` keeps them |
| Web worker (Playwright, exact version), and Node if dimroom brought it | `~/.dimroom/worker`, `~/.dimroom/node` | `dimroom clean --all` |
| Chromium | Playwright's own folder, `~/Library/Caches/ms-playwright` on a Mac, or `PLAYWRIGHT_BROWSERS_PATH` when you set it. `dimroom doctor` shows which | `npx playwright uninstall` |

Set `DIMROOM_HOME` to use another folder than `~/.dimroom`. `dimroom doctor` lists everything with its size.

## Parts

| Part | Written in | Job |
|---|---|---|
| `src/` | Rust | Commands, projects, storage, orders, finding the way through an app, the board's server, the MCP server |
| `worker/web.mjs` | JavaScript, Playwright | Plays flows in Chromium and takes the pictures |
| `board/index.html` | One page, no build step | The board |
| `board/look.js` | JavaScript | Finds the colours of a frozen screen and changes them |

The core only knows the worker's protocol, so another worker can photograph Mac apps later.

## Build it yourself

You need Rust.

```sh
cargo install --path .       # for this computer: puts dimroom in ~/.cargo/bin
scripts/release.sh           # for others: all four systems, in dist/
```

## Test

```sh
cargo test && cargo clippy --all-targets
```

## Not built yet

A Mac app worker. Trying other layouts in the fitting room.

## License

[MIT](LICENSE)
