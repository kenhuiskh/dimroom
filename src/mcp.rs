//! The side Claude Code (or another MCP client) talks to: JSON-RPC, one message per line, on standard input and output.
//! The session asks for its next order and the call stays open until the owner sends one, so nobody has to switch windows.
use crate::explore::{self, Explorer};
use crate::orders::{self, Check, Desk, Kind, Moves, Order, Session};
use crate::project::{self, Project, Step};
use crate::{capture, serve, store};
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, AtomicU16, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::sync::mpsc::{UnboundedSender, unbounded_channel};
use tokio::task::AbortHandle;

const INSTRUCTIONS: &str = "showmei is a board with a picture of every screen of this app. Its owner marks screens there and sends you orders. \
When the owner says 開工, 做單, \"start work\" or similar, call next_order. It stays open, for hours if need be, until an order arrives: that is normal, so do not poll it or call it twice. \
In a new app it waits too: the board asks the owner first. \
If it moves to the background, end your turn; the order wakes you. Do the order, call finish_order, then call next_order again, until the owner tells you to stop. \
The owner is looking at the board, not at this chat: put anything they must know in finish_order's note, in the language they wrote in.";

struct Server {
    project: Project,
    desk: Desk,
    session: String,
    resumable: bool,
    waiting: AtomicBool,
    /// Only the newest next_order call may take an order.
    newest: AtomicU64,
    /// Where this app's board is.
    port: AtomicU16,
    out: UnboundedSender<Value>,
    /// The browser window Claude finds its way in, while it does.
    explorer: tokio::sync::Mutex<Option<Explorer>>,
}

/// Lowers the waiting flag when a call ends or is cancelled.
struct Waiting<'a>(&'a Server, u64);
impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        if self.0.newest.load(Ordering::SeqCst) == self.1 {
            self.0.waiting.store(false, Ordering::SeqCst);
        }
    }
}

pub async fn run(project: Project, port: u16) -> Result<()> {
    let desk = Desk::open(&project)?;
    let known = std::env::var("CLAUDE_CODE_SESSION_ID").ok().filter(|s| !s.is_empty());
    let (out, mut lines) = unbounded_channel::<Value>();
    let at = serve::find(&project.root, port).await.map_or(port, |(p, _)| p);
    let server = Arc::new(Server {
        port: AtomicU16::new(at),
        explorer: tokio::sync::Mutex::new(None),
        resumable: known.is_some(),
        session: known.unwrap_or_else(|| format!("no-id-{}", std::process::id())),
        project, desk, out,
        waiting: AtomicBool::new(false),
        newest: AtomicU64::new(0),
    });
    let writer = tokio::spawn(async move {
        let mut stdout = tokio::io::stdout();
        while let Some(message) = lines.recv().await {
            if stdout.write_all(format!("{message}\n").as_bytes()).await.is_err() || stdout.flush().await.is_err() {
                break;
            }
        }
    });
    let s = server.clone();
    let alive = tokio::spawn(async move {
        loop {
            let _ = s.desk.here(&Session { id: s.session.clone(), resumable: s.resumable, waiting: s.waiting.load(Ordering::SeqCst), seen: orders::now() });
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    });
    // The board comes with the session. When another session of this app already shows it, this waits to take over.
    let (root, s) = (server.project.root.clone(), server.clone());
    let board = tokio::spawn(async move {
        loop {
            if let Some((at, shown)) = serve::find(&root, port).await {
                s.port.store(at, Ordering::SeqCst);
                if !shown && let Ok(listener) = tokio::net::TcpListener::bind(("127.0.0.1", at)).await {
                    let _ = serve::on(listener, root.clone()).await;
                }
            }
            tokio::time::sleep(Duration::from_secs(3)).await;
        }
    });

    let calls: Arc<Mutex<HashMap<String, AbortHandle>>> = Arc::default();
    let mut input = BufReader::new(tokio::io::stdin()).lines();
    while let Some(line) = input.next_line().await? {
        let Ok(message) = serde_json::from_str::<Value>(&line) else { continue };
        let method = message["method"].as_str().unwrap_or_default().to_string();
        let Some(id) = message.get("id").cloned() else {
            if method == "notifications/cancelled" && let Some(call) = calls.lock().unwrap().remove(&message["params"]["requestId"].to_string()) {
                call.abort();
            }
            continue;
        };
        let (s, all, key) = (server.clone(), calls.clone(), id.to_string());
        let params = message["params"].clone();
        let mut held = calls.lock().unwrap();
        let task = tokio::spawn(async move {
            let answer = s.answer(&method, &params).await;
            all.lock().unwrap().remove(&id.to_string());
            let _ = s.out.send(match answer {
                Some(result) => json!({ "jsonrpc": "2.0", "id": id, "result": result }),
                None => json!({ "jsonrpc": "2.0", "id": id, "error": { "code": -32601, "message": format!("showmei does not have {method}") } }),
            });
        });
        held.insert(key, task.abort_handle());
    }
    // Standard input closed: the session ended.
    alive.abort();
    board.abort();
    writer.abort();
    server.desk.gone(&server.session);
    Ok(())
}

impl Server {
    fn board(&self) -> String {
        format!("http://localhost:{}", self.port.load(Ordering::SeqCst))
    }

    async fn answer(&self, method: &str, params: &Value) -> Option<Value> {
        Some(match method {
            "initialize" => {
                let asked = params["protocolVersion"].as_str().unwrap_or_default();
                let version = if ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"].contains(&asked) { asked } else { "2025-11-25" };
                json!({ "protocolVersion": version, "capabilities": { "tools": {} }, "instructions": format!("{INSTRUCTIONS} The board is at {}.", self.board()),
                    "serverInfo": { "name": "showmei", "version": env!("CARGO_PKG_VERSION") } })
            }
            "ping" => json!({}),
            "tools/list" => tools(),
            "tools/call" => {
                let args = &params["arguments"];
                let result = match params["name"].as_str().unwrap_or_default() {
                    "next_order" => self.next(&params["_meta"]["progressToken"]).await,
                    "explore" => explore::answer(&mut *self.explorer.lock().await, &self.project.root, args).await,
                    "finish_order" => self.finish(args).await,
                    other => Err(anyhow::anyhow!("showmei has no tool \"{other}\"")),
                };
                match result {
                    Ok(content) => json!({ "content": content }),
                    Err(e) => json!({ "content": [{ "type": "text", "text": format!("{e:#}") }], "isError": true }),
                }
            }
            _ => return None,
        })
    }

    async fn next(&self, progress: &Value) -> Result<Vec<Value>> {
        let call = self.newest.fetch_add(1, Ordering::SeqCst) + 1;
        self.waiting.store(true, Ordering::SeqCst);
        let _waiting = Waiting(self, call);
        for tick in 1_u64.. {
            if self.newest.load(Ordering::SeqCst) != call {
                bail!("a newer next_order call is waiting in place of this one. Nothing to do here.");
            }
            if let Some(order) = self.desk.take(&self.session)? {
                return Ok(self.describe(&order));
            }
            // Says "still here", so the client does not give up on a quiet call.
            if tick % 120 == 0 && !progress.is_null() {
                let _ = self.out.send(json!({ "jsonrpc": "2.0", "method": "notifications/progress", "params": { "progressToken": progress, "progress": tick / 2, "message": "waiting for an order" } }));
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        unreachable!()
    }

    fn describe(&self, order: &Order) -> Vec<Value> {
        use base64::Engine;
        // The address and flows may have changed since this session started.
        let text = match Project::open(&self.project.root) {
            Ok(now) => brief(&now, order, &self.desk),
            Err(_) => brief(&self.project, order, &self.desk),
        };
        let mut content = vec![json!({ "type": "text", "text": text })];
        if let Ok(bytes) = std::fs::read(self.desk.marked(order.id)) {
            content.push(json!({ "type": "image", "mimeType": "image/jpeg", "data": base64::engine::general_purpose::STANDARD.encode(bytes) }));
        }
        content
    }

    async fn finish(&self, args: &Value) -> Result<Vec<Value>> {
        let id = args["id"].as_u64().context("id is missing")? as u32;
        let note = args["note"].as_str().filter(|n| !n.trim().is_empty()).context("note is missing")?;
        let check = args["check"].as_str().unwrap_or("flow");
        let commits: Vec<String> = args["commits"].as_array().into_iter().flatten().filter_map(|c| c.as_str().map(Into::into)).collect();
        let order = self.desk.working(id, &self.session)?;
        *self.explorer.lock().await = None;
        // Flows may have been repaired during the order, so read them again.
        let project = Project::open(&self.project.root)?;
        if order.kind == Kind::Map {
            return self.finish_map(&order, &project, note).await;
        }
        let flows = match check {
            "none" => {
                self.desk.finish(id, &self.session, note, commits, Check { what: check.into(), ..Check::default() })?;
                return Ok(said("The owner has your note. Now call next_order again."));
            }
            "all" => vec![],
            "flow" => vec![order.target.flow.clone()],
            other => bail!("check must be flow, all or none, not \"{other}\""),
        };
        let report = capture::run(&project, capture::Options { flows: flows.clone(), jobs: capture::jobs(), ..Default::default() }).await.context("the order is not finished yet, because the screens could not be photographed")?;
        let captures = project.captures()?;
        let desk = self.desk.clone();
        let changes = tokio::task::spawn_blocking(move || {
            let Ok(_still) = store::hold(&captures) else { return vec![] };
            let (Some(before), Some(after)) = (desk.before_manifest(id), store::load(&captures)) else { return vec![] };
            let keys = after.shots.keys().filter(|k| flows.is_empty() || flows.iter().any(|f| k.split('/').next() == Some(f))).cloned().collect();
            orders::compare((&desk.before(id), &before), (&captures.join(&after.run), &after), keys)
        }).await?;
        let same = !changes.iter().any(|c| c.key == order.target.key());
        let broken: Vec<_> = report.failed.iter().map(|(k, p)| format!("{k}: {p}")).collect();
        let mut text = format!("Photographed {} screens. {} look different from before the order.\n", report.taken, changes.len());
        for c in changes.iter().take(30) {
            text += &format!("  {}\n", c.key);
        }
        if same && !order.undo {
            text += "The marked screen itself looks the same as before. If that is not what the owner wants, you can tell them in the next round.\n";
        }
        for b in broken.iter().take(10) {
            text += &format!("Not reached: {b}\n");
        }
        self.desk.finish(id, &self.session, note, commits, Check { what: check.into(), changes, broken, ..Check::default() })?;
        text += "The owner now sees the old and new pictures. Call next_order again.";
        Ok(said(&text))
    }

    /// Photographs what the new map has and the board does not, and works out what came and went.
    async fn finish_map(&self, order: &Order, project: &Project, note: &str) -> Result<Vec<Value>> {
        let captures = project.captures()?;
        let shots = || store::load(&captures).map(|m| m.shots).unwrap_or_default();
        let have = shots();
        let screens = |p: &Project| p.flows.iter().flat_map(|f| f.states.iter().map(|s| format!("{}/{}", f.id, s.id))).collect::<BTreeSet<_>>();
        let new: Vec<String> = project.flows.iter().filter(|f| f.states.iter().any(|s| !project.sizes_of(f).all(|z| project.variants_of(f).all(|v| have.contains_key(&format!("{}/{}/{}/{}", f.id, s.id, v.id, z.id)))))).map(|f| f.id.clone()).collect();
        if !new.is_empty() {
            capture::run(project, capture::Options { flows: new, jobs: capture::jobs(), ..Default::default() }).await.context("the order is not finished yet, because the screens could not be photographed")?;
        }
        let now = screens(project);
        let old = screens(&Project { root: project.root.clone(), config: project.config.clone(), flows: project::flows(&self.desk.before(order.id).join("flows"))? });
        let moves = Moves { added: now.difference(&old).cloned().collect(), removed: old.difference(&now).cloned().collect() };
        let broken: Vec<String> = shots().iter().filter(|(k, _)| k.rsplitn(3, '/').last().is_some_and(|s| now.contains(s))).filter_map(|(k, s)| Some(format!("{k}: {}", s.problem.as_ref()?))).collect();
        let mut text = format!("The map has {} new screens, and {} left it.\n", moves.added.len(), moves.removed.len());
        for b in broken.iter().take(10) {
            text += &format!("Not reached: {b}\n");
        }
        self.desk.finish(order.id, &self.session, note, vec![], Check { what: "map".into(), moves, broken, ..Check::default() })?;
        text += "The owner sees the new map now. Call next_order again.";
        Ok(said(&text))
    }
}

fn said(text: &str) -> Vec<Value> {
    vec![json!({ "type": "text", "text": text })]
}

/// Walking is long and simple work, so a cheaper model does it, away from this session's own memory.
fn walker(project: &Project) -> String {
    let model = match project.config.walker.as_deref() {
        Some("same") => return String::new(),
        Some(model) => format!("the model \"{model}\""),
        // Not a name: each AI tool has its own models, and they change.
        None => "a cheaper model than your own: of those your tool offers for subagents, the next smaller one that can use tools and see pictures. If you cannot tell, take the tool's own choice for simple work".into(),
    };
    format!("  The owner asks you to give the walking to subagents, to save tokens. You plan, they walk. Use {model}.\n\
  Start one subagent for each long journey, and one for all the short pages together. Run them one after another, never at the same time: there is one browser window.\n\
  Tell each one the route, what to reach, the flow id, name and group, and the explore rules below. Ask for a report of a few lines: what it saved, and what it could not reach. Do not repeat its walk.\n\
  If you cannot start subagents, do the walking yourself.\n")
}

const FIND_THE_WAY: &str = "  Use the explore tool for every flow you add or repair: its first call is explore with do \"open\". It opens the app, shows what each step leads to, and saves only steps that worked. Never write steps from the code alone.\n\
  A flow is one journey, in the order a user meets its screens. Keep every screen that looks different: each step, dialog, wrong answer, empty and finished state.\n\
  The same flow plays in every size and language, so choose selectors that do not contain words.\n\
  Avoid steps that pay, send messages or delete things. Use \"block\" in showmei.json for addresses a capture must not reach.\n\
  The owner looks at the board, and may not read code. Write every name in the owner's language, as a person would say it: never an id, a file name or a component name.\n\
  group: the part of the app a flow belongs to. The board shows one section for each.\n\
  layout: the kind of screen, such as form, list, question or wrong answer. The owner filters by it, so use few kinds, about ten for the whole app, and use the ones below again. It does not say which part or component the screen belongs to.\n";

fn map_brief(project: &Project, order: &Order) -> String {
    let mut s = format!("ORDER {}: BRING THE MAP UP TO DATE\nThe map is .showmei/flows: the journeys the board shows.\n", order.id);
    for n in &order.notes {
        s += &format!("  {}: {}\n", if n.who == "you" { "owner" } else { "you" }, n.text);
    }
    let shots = project.captures().ok().and_then(|c| store::load(&c)).map(|m| m.shots).unwrap_or_default();
    if project.flows.is_empty() {
        s += &format!("\nTHIS IS THE FIRST MAP\n\
  Find out how this app is started and at which address. Start it if it is not running, and set baseUrl in {0}/.showmei/showmei.json. Keep \"name\" as it is.\n\
  If screens need a sign-in, set \"session\" with a test account the project already has. Never use a real account, and never write a password into .showmei. If there is no test account, map what can be seen without one, and ask in your note.\n\
  Unless the owner asks for more, begin with the three to five most important journeys and the main pages.\n\
  The fields of showmei.json are explained below, under HOW IT IS WRITTEN.\n", project.root.display());
    }
    s += "\nON THE MAP NOW\n";
    for f in &project.flows {
        let bad = shots.iter().filter(|(k, x)| x.problem.is_some() && k.split('/').next() == Some(&f.id)).count();
        s += &format!("  {} \"{}\", group {}, {}, {} screens{}\n", f.id, f.name, f.group.as_deref().unwrap_or("none"), f.route, f.states.len(), if bad > 0 { format!(", {bad} pictures NOT REACHED") } else { String::new() });
    }
    if project.flows.is_empty() {
        s += "  nothing yet\n";
    } else {
        let kinds = project.kinds();
        s += &format!("  Kinds of screen (layout): {}\n", kinds.join(", "));
        if kinds.len() > project::MANY_KINDS {
            s += "  That is too many to choose from. Merge them in the flow files, and give them plain names.\n";
        }
    }
    s += &format!("\nWHAT TO DO\n\
  1. Find out what the app has now: its pages, and its journeys. Read the routes and the data they show.\n\
  2. Compare that with the map. Add what is missing, repair what is not reached, and delete the file of a flow whose page is gone.\n\
  3. If the app has many items of one kind, such as lessons or products, and the owner did not ask for all of them, add only the ones that look or work differently. Say in your note which you left out.\n\nWHO WALKS\n{}\nRULES\n{FIND_THE_WAY}  \
  Change only files in {}/.showmei. Do not change the app, and do not commit.\n  The app must be running at {}; start it if it is not.\n  \
  Then call finish_order with a short note: what you added, repaired and took off. If you need a decision first, call it with your question.", walker(project), project.root.display(), project.config.base_url);
    if project.flows.is_empty() {
        s += &format!("\n\nHOW IT IS WRITTEN\n\n{}", include_str!("../docs/format.md").split("## Worker protocol").next().unwrap_or_default());
    }
    s
}

fn brief(project: &Project, order: &Order, desk: &Desk) -> String {
    if order.kind == Kind::Map {
        return map_brief(project, order);
    }
    let t = &order.target;
    let mut s = format!("ORDER {}\n", order.id);
    if order.undo {
        s += &format!("The owner does not want this change. Take back these commits with git revert, newest first: {}\nGive the revert commits to finish_order. Without them the board says the change is still there.\n", order.commits.join(", "));
    } else if order.commits.is_empty() && order.notes.len() == 1 {
        s += &format!("The owner asks: {}\n", order.notes[0].text);
    } else {
        s += "Another round. So far:\n";
        for n in &order.notes {
            s += &format!("  {}: {}\n", if n.who == "you" { "owner" } else { "you" }, n.text);
        }
        s += "Do the owner's last message.\n";
        if !order.commits.is_empty() {
            s += &format!("Your commits for it: {}\n", order.commits.join(", "));
        }
    }
    let flow = project.flows.iter().find(|f| f.id == t.flow);
    let state = flow.and_then(|f| f.states.iter().find(|x| x.id == t.state));
    let size = project.config.sizes.iter().find(|x| x.id == t.size);
    s += "\nSCREEN\n";
    if let (Some(f), Some(st), Some(z)) = (flow, state, size) {
        s += &format!("  {} / {}, {}, {} {}x{}\n", f.name, st.name, t.variant, z.name, z.width, z.height);
        s += &format!("  Address: {}{}\n", project.config.base_url, f.route);
        if let Some(a) = t.area {
            let px = |v: f64, of: u32| (v * f64::from(of)).round();
            let height = t.height.unwrap_or(z.height);
            s += &format!("  Marked with a red box: x {}, y {}, {} wide, {} high (CSS pixels)\n", px(a[0], z.width), px(a[1], height), px(a[2], z.width), px(a[3], height));
            if t.height.is_some() {
                s += &format!("  The page is longer than the window: {height} pixels, and y counts from its top. The picture shows the part around the box.\n");
            }
        } else {
            s += "  Nothing is marked: the order is about the whole screen.\n";
        }
        let steps: Vec<String> = st.steps.iter().map(|x: &Step| serde_json::to_string(x).unwrap_or_default()).collect();
        s += &format!("  Reached by .showmei/flows/{}.json, state \"{}\"{}{}\n", f.id, st.id, st.from.as_ref().map_or(String::new(), |x| format!(", after \"{x}\"")), if steps.is_empty() { String::new() } else { format!(", with {}", steps.join(", ")) });
    }
    if !t.things.is_empty() {
        s += "\nINSIDE THE BOX\n";
        for x in &t.things {
            s += &format!("  {x}\n");
        }
    }
    let picture = desk.marked(order.id);
    if picture.is_file() {
        s += &format!("\nThe picture is below, and at {}\n", picture.display());
    }
    s += &format!("\nRULES\n  Work only in {}. Follow this project's own instructions.\n  Change only what the order asks. Think of the other sizes and languages of this screen.\n  If the change breaks a step in .showmei/flows, repair that flow.\n  Commit this order's work on the current branch as its own commit. Do not push, merge or deploy.\n  The app must be running at {} when you call finish_order; start it if it is not.\n  If you cannot do the order or need a decision, change nothing and call finish_order with check \"none\" and your question.\n  Then call finish_order. Use check \"all\" if you changed something other flows share.", project.root.display(), project.config.base_url);
    s
}

fn tools() -> Value {
    json!({ "tools": [
        { "name": "next_order", "description": "Wait for the owner's next order from the showmei board and take it. Stays open until one arrives, which can take hours. Call it once.",
          "inputSchema": { "type": "object", "properties": {} } },
        { "name": "explore", "description": "Find your way through the app in a real browser, and save the way as a flow for the board. One window stays open between calls. Each answer has a picture and the controls on the page, with selectors.\n\
open: open a route, or an existing flow to extend or repair.\n\
step: do steps on the page. Only steps that worked are remembered. With id and name it also keeps the page they lead to, which saves a call.\n\
keep: the page now is a screen for the board. Give it an id and a name. showmei adds a wait for something new on the page if your steps do not end with one.\n\
goto: return to a kept screen, to go another way from there.\n\
save: write the flow and photograph it in every size and language. Give id, name and group for a new flow.",
          "inputSchema": { "type": "object", "required": ["do"], "properties": {
              "do": { "type": "string", "enum": ["open", "step", "keep", "goto", "save"] },
              "route": { "type": "string", "description": "open: a path such as /cart" },
              "ready": { "type": "string", "description": "open: a selector that shows the page is ready to use" },
              "flow": { "type": "string", "description": "open: the id of an existing flow, in place of route" },
              "size": { "type": "string", "description": "open: a size id. The first one when left out" },
              "variant": { "type": "string", "description": "open: a variant id. The first one when left out" },
              "steps": { "type": "array", "description": "step: each is one of {\"click\": selector}, {\"fill\": selector, \"value\": text}, {\"press\": key}, {\"waitFor\": selector}", "items": { "type": "object" } },
              "id": { "type": "string", "description": "keep, step, goto: the screen. save: the flow. Lowercase letters, digits and hyphens" },
              "name": { "type": "string", "description": "keep, step, save: the name the owner sees" },
              "layout": { "type": "string", "description": "keep, step: the kind of screen in plain words, such as form or wrong answer. Use few kinds, and the same word each time" },
              "whole": { "type": "boolean", "description": "keep, step: photograph the whole page, for pages people read by scrolling" },
              "group": { "type": "string", "description": "save: the part of the app this flow belongs to" } } } },
        { "name": "finish_order", "description": "Hand an order back to the owner. showmei photographs the screens again and shows old and new side by side.",
          "inputSchema": { "type": "object", "required": ["id", "note"], "properties": {
              "id": { "type": "integer", "description": "The order's number" },
              "note": { "type": "string", "description": "One to three short sentences for the owner, in their language: what is different, or your question" },
              "commits": { "type": "array", "items": { "type": "string" }, "description": "Hashes of the commits you made for this round" },
              "check": { "type": "string", "enum": ["flow", "all", "none"], "description": "Which screens to photograph again: this flow (default), all flows, or none when nothing changed" } } } }
    ] })
}
