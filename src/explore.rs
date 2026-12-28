//! Lets Claude find its way through the app and saves the way as a flow. The AI looks for the path once;
//! captures replay it, so they stay fast, free and the same every time.
use crate::capture::{self, sign_in};
use crate::project::{Flow, MANY_KINDS, Project, State, Step};
use anyhow::{Context, Result, bail, ensure};
use serde::Deserialize;
use serde_json::{Value, json};
use std::path::Path;
use std::process::Stdio;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{Child, ChildStdin, ChildStdout};

pub struct Explorer {
    _browser: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
    /// What the worker needs to open a page, signed in.
    page: Value,
    flow: Flow,
    /// Opened from a file, so saving may replace it.
    known: bool,
    /// The last kept screen on the way here, and the steps since.
    at: Option<String>,
    steps: Vec<Step>,
    seen: Vec<String>,
    /// Something that the last steps brought onto the page.
    new: Option<String>,
    /// Waits added since the last save. Another size or language may not have them.
    guessed: Vec<String>,
    /// A question was cut off before its answer, so the next line would be the wrong one.
    cut: bool,
}

#[derive(Deserialize)]
struct Control {
    selector: String,
    sure: bool,
    #[serde(rename = "use")]
    usable: bool,
    kind: String,
    text: String,
    disabled: bool,
    below: bool,
}

#[derive(Deserialize)]
struct View {
    done: usize,
    problem: Option<String>,
    #[serde(default)]
    url: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    controls: Vec<Control>,
    picture: Option<String>,
}

pub async fn answer(open: &mut Option<Explorer>, root: &Path, args: &Value) -> Result<Vec<Value>> {
    let text = |name: &str| args[name].as_str().filter(|t| !t.is_empty());
    let need = |name: &str| text(name).with_context(|| format!("{name} is missing"));
    let what = need("do")?;
    if what == "open" {
        // Read again, because the address or the flows may have changed.
        let project = Project::open(root)?;
        *open = None;
        let e = open.insert(Explorer::start(&project, text("flow"), text("route"), text("ready"), text("size"), text("variant")).await?);
        return e.go(None).await;
    }
    let e = open.as_mut().context("no page is open. Begin with open")?;
    match what {
        "step" => {
            let steps: Vec<Step> = serde_json::from_value(args["steps"].clone()).context("steps are not valid. Each is {\"click\": selector}, {\"fill\": selector, \"value\": text}, {\"press\": key} or {\"waitFor\": selector}")?;
            ensure!(!steps.is_empty(), "steps is empty");
            let view = e.ask(json!({ "steps": steps })).await?;
            e.steps.extend(steps.into_iter().take(view.done));
            let new = view.controls.iter().find(|c| c.sure && !e.seen.contains(&c.selector)).map(|c| c.selector.clone());
            // A step that failed or did nothing must not make the wait of the step before it disappear.
            if view.done > 0 {
                e.new = new;
            }
            // With an id, the step and the screen it leads to take one call.
            let kept = match text("id") {
                Some(id) if view.problem.is_none() => Some(e.keep(id, need("name")?, text("layout"), text("chapter"), args["whole"].as_bool())? + "\n"),
                Some(id) => Some(format!("\"{id}\" is not kept.\n")),
                None => None,
            };
            Ok(e.show(&view, kept))
        }
        "keep" => Ok(vec![json!({ "type": "text", "text": e.keep(need("id")?, need("name")?, text("layout"), text("chapter"), args["whole"].as_bool())? })]),
        "goto" => e.go(Some(need("id")?)).await,
        "save" => {
            for (name, field) in [("id", &mut e.flow.id), ("name", &mut e.flow.name)] {
                if let Some(t) = text(name) {
                    ensure!(name != "id" || !e.known || t == *field, "this flow is \"{field}\". Open its route to make another one");
                    *field = t.into();
                }
                ensure!(!field.is_empty(), "{name} is missing");
            }
            for (name, field) in [("group", &mut e.flow.group), ("summary", &mut e.flow.summary), ("cover", &mut e.flow.cover)] {
                if let Some(t) = text(name) {
                    *field = Some(t.into());
                }
            }
            ensure!(!e.flow.states.is_empty(), "no screen is kept yet");
            let project = Project::open(root)?;
            let id = e.flow.id.clone();
            ensure!(e.known || !project.flows.iter().any(|f| f.id == id), "there is already a flow \"{id}\". Choose another id, or open that flow");
            let file = project.flows_dir().join(format!("{id}.json"));
            let project = project.with(e.flow.clone())?;
            write(&file, &e.flow)?;
            e.known = true;
            let r = capture::run(&project, capture::Options { flows: vec![id.clone()], jobs: capture::jobs(), guessed: e.guessed.clone(), ..Default::default() }).await.context("saved, but not photographed")?;
            if !r.dropped.is_empty() {
                // The pictures are already right: the capture went on without these waits.
                for s in &mut e.flow.states {
                    s.steps.retain(|x| !matches!(x, Step::WaitFor { wait_for } if r.dropped.contains(wait_for)));
                }
                write(&file, &e.flow)?;
            }
            e.guessed.clear();
            let mut said = format!("Saved {}, and photographed {} of {} pictures in every size and language.\n", file.display(), r.taken, r.total);
            let kinds = project.kinds();
            if kinds.len() > MANY_KINDS {
                said += &format!("The board now has {} kinds of screen (layout), too many to choose from: {}. Keep screens again with fewer, plainer ones.\n", kinds.len(), kinds.join(", "));
            }
            for (key, problem) in r.failed.iter().take(10) {
                said += &format!("Not reached: {key}: {problem}\n");
            }
            if !r.failed.is_empty() {
                said += "Repair it: goto the screen before, do other steps, keep the screen again with the same id, and save.";
            }
            Ok(vec![json!({ "type": "text", "text": said })])
        }
        other => bail!("explore cannot \"{other}\""),
    }
}

fn write(file: &Path, flow: &Flow) -> Result<()> {
    let temp = file.with_extension("new");
    std::fs::write(&temp, serde_json::to_string_pretty(flow)? + "\n")?;
    Ok(std::fs::rename(temp, file)?)
}

impl Explorer {
    async fn start(project: &Project, flow: Option<&str>, route: Option<&str>, ready: Option<&str>, size: Option<&str>, variant: Option<&str>) -> Result<Self> {
        let known = flow.is_some();
        let flow = match (flow, route) {
            (Some(id), _) => project.flows.iter().find(|f| f.id == id).with_context(|| format!("there is no flow \"{id}\""))?.clone(),
            (None, Some(route)) => {
                ensure!(route.starts_with('/') && !route.starts_with("//"), "route must be a path in the app, such as /cart");
                Flow { id: String::new(), name: String::new(), group: None, summary: None, cover: None, route: route.into(), ready: ready.map(Into::into), sizes: None, variants: None, whole: None, states: vec![] }
            }
            _ => bail!("give a route or a flow"),
        };
        let size = project.sizes_of(&flow).find(|s| size.is_none_or(|id| s.id == id)).context("there is no such size")?;
        let v = project.variants_of(&flow).find(|v| variant.is_none_or(|id| v.id == id)).context("there is no such variant")?;
        let c = &project.config;
        let s = sign_in(project, v, &c.base_url).await?;
        let page = json!({ "baseUrl": c.base_url, "hide": c.hide, "block": c.block, "stepTimeoutMs": c.step_timeout_ms, "size": size, "variant": s, "route": flow.route, "ready": flow.ready });
        let worker = crate::worker::install().await?;
        let mut browser = crate::node::tool("node").args(["web.mjs", "--explore"]).current_dir(worker).stdin(Stdio::piped()).stdout(Stdio::piped()).kill_on_drop(true).spawn().context("node did not start")?;
        let input = browser.stdin.take().context("no worker input")?;
        let output = BufReader::new(browser.stdout.take().context("no worker output")?).lines();
        Ok(Self { _browser: browser, input, output, page, flow, known, at: None, steps: vec![], seen: vec![], new: None, guessed: vec![], cut: false })
    }

    async fn ask(&mut self, question: Value) -> Result<View> {
        ensure!(!self.cut, "the last call was cut off. Begin with open");
        self.cut = true;
        self.input.write_all(format!("{question}\n").as_bytes()).await.context("the browser closed. Begin with open")?;
        let line = self.output.next_line().await?.context("the browser closed. Begin with open")?;
        self.cut = false;
        serde_json::from_str(&line).context("the web worker said something unexpected")
    }

    /// Makes the page now a screen of the flow, after the last kept one.
    fn keep(&mut self, id: &str, name: &str, layout: Option<&str>, chapter: Option<&str>, whole: Option<bool>) -> Result<String> {
        ensure!(self.at.as_deref() != Some(id), "you are already at \"{id}\". Do a step first, or give this screen another id");
        let mut steps = std::mem::take(&mut self.steps);
        if !steps.is_empty() && !matches!(steps.last(), Some(Step::WaitFor { .. })) && let Some(wait_for) = self.new.take() {
            self.guessed.push(wait_for.clone());
            steps.push(Step::WaitFor { wait_for });
        }
        // A repaired screen stays in its chapter.
        let chapter = chapter.map(String::from).or_else(|| self.flow.states.iter().find(|s| s.id == id)?.chapter.clone());
        let state = State { id: id.into(), name: name.into(), layout: layout.map(Into::into), chapter, from: self.at.clone(), fresh: None, whole, steps, back: None };
        let said = format!("Kept \"{id}\"{}, with {}.", state.from.as_ref().map_or(String::new(), |f| format!(" after \"{f}\"")), serde_json::to_string(&state.steps)?);
        match self.flow.states.iter_mut().find(|s| s.id == id) {
            Some(old) => *old = state,
            None => self.flow.states.push(state),
        }
        self.at = Some(id.into());
        Ok(format!("{said} The flow has {} screens. Not saved yet.", self.flow.states.len()))
    }

    /// Opens the route again and replays the way to a kept screen.
    async fn go(&mut self, to: Option<&str>) -> Result<Vec<Value>> {
        let mut way = vec![];
        let mut next = to.map(String::from);
        while let Some(id) = next {
            let state = self.flow.states.iter().find(|s| s.id == id).with_context(|| format!("no screen \"{id}\" is kept"))?;
            ensure!(way.len() <= self.flow.states.len(), "\"{id}\" comes from itself");
            way.push(state);
            next = state.from.clone();
        }
        way.reverse();
        let steps: Vec<Step> = way.iter().flat_map(|s| s.steps.clone()).collect();
        let ends: Vec<(String, usize)> = way.iter().scan(0, |n, s| { *n += s.steps.len(); Some((s.id.clone(), *n)) }).collect();
        let view = self.ask(json!({ "open": self.page, "steps": steps })).await?;
        (self.at, self.steps, self.new) = (None, vec![], None);
        let arrived = view.done == steps.len() && view.problem.is_none();
        // Where the way broke is where the repair starts: after the last screen that was reached, plus the steps that still worked.
        let last = ends.into_iter().take_while(|(_, end)| *end <= view.done).last();
        self.steps = steps.into_iter().take(view.done).skip(last.as_ref().map_or(0, |(_, end)| *end)).collect();
        self.at = last.map(|(id, _)| id);
        let said = to.map(|id| if arrived { format!("You are at \"{id}\".\n") } else { format!("The way to \"{id}\" is broken. You are where it stopped{}.\n", self.at.as_ref().map_or(String::new(), |a| format!(", after \"{a}\""))) });
        Ok(self.show(&view, said))
    }

    fn show(&mut self, view: &View, said: Option<String>) -> Vec<Value> {
        let mut text = said.unwrap_or_default();
        if let Some(p) = &view.problem {
            text += &format!("PROBLEM after {} steps that worked: {p}\n", view.done);
        }
        text += &format!("Page: {}  {}\n", view.url, view.title);
        if !view.url.is_empty() && !view.url.starts_with(self.page["baseUrl"].as_str().unwrap_or_default().trim_end_matches('/')) {
            text += "This is outside the app. Use goto or open to return.\n";
        }
        for (usable, title) in [(true, "\nCONTROLS\n"), (false, "\nALSO ON THE PAGE\n")] {
            let some: Vec<_> = view.controls.iter().filter(|c| c.usable == usable).collect();
            if !some.is_empty() {
                text += title;
            }
            for c in some {
                text += &format!("  {}  {} \"{}\"{}{}{}\n", c.selector, c.kind, c.text, if c.disabled { ", disabled" } else { "" }, if c.below { ", below the window" } else { "" }, if self.seen.contains(&c.selector) || self.seen.is_empty() { "" } else { ", new" });
            }
        }
        self.seen = view.controls.iter().map(|c| c.selector.clone()).collect();
        let mut content = vec![json!({ "type": "text", "text": text })];
        if let Some(p) = &view.picture {
            content.push(json!({ "type": "image", "mimeType": "image/jpeg", "data": p }));
        }
        content
    }
}
