//! Orders: what the owner wants changed, and how far each one is. Unlike pictures, they cannot be made again,
//! so they live apart from captures. The board and every Claude session change them through one locked file.
use crate::project::Project;
use crate::store::{self, Manifest};
use crate::usage::{self, Tokens};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Written, not handed over.
    Draft,
    /// Waiting for a session to take it.
    Sent,
    Working,
    /// Finished by the session, waiting for the owner.
    Ready,
    Accepted,
    Undone,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Note {
    /// `you` or `ai`.
    pub who: String,
    pub text: String,
    pub at: u64,
}

/// A picture that looks different after an order. `area` is x, y, width, height as parts of the picture.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Change {
    pub key: String,
    pub area: [f64; 4],
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    /// Change what a screen shows.
    #[default]
    Screen,
    /// Bring the flows up to date with the app. It has no target.
    Map,
}

/// Screens that an order added to the map or took off it, as `flow/state`.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Moves {
    pub added: Vec<String>,
    pub removed: Vec<String>,
}

/// What the owner pointed at.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct Target {
    pub flow: String,
    pub state: String,
    pub variant: String,
    pub size: String,
    /// Parts of the picture, which is taller than the window when `height` is set.
    #[serde(default)]
    pub area: Option<[f64; 4]>,
    /// The height of a long page's picture, in CSS pixels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    /// The elements inside the area, as the page named them.
    #[serde(default)]
    pub things: Vec<String>,
}

impl Target {
    pub fn key(&self) -> String {
        format!("{}/{}/{}/{}", self.flow, self.state, self.variant, self.size)
    }
}

/// One colour of the app and what it becomes. `names` are the CSS variables that hold it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Swap {
    pub from: String,
    pub to: String,
    #[serde(default)]
    pub names: Vec<String>,
}

/// A look from the fitting room that the app must get.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Wear {
    pub fitting: u32,
    pub look: u32,
    /// The screens it was tried on, as `flow/state/variant/size`. Each has a picture of how it must look.
    pub screens: Vec<String>,
    pub swaps: Vec<Swap>,
    /// How much of each screen looks as chosen, from 0 to 1, after the last round.
    #[serde(default)]
    pub alike: std::collections::BTreeMap<String, f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Order {
    pub id: u32,
    #[serde(default)]
    pub kind: Kind,
    /// A map order that only gives the screens better names and chapters.
    #[serde(default)]
    pub tidy: bool,
    /// The board's language when a map order was sent: `en`, `zh` or `yue`. Names on the map are written in it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub language: Option<String>,
    pub target: Target,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wear: Option<Wear>,
    pub status: Status,
    /// The session that does it, or did it last. Its follow-ups go back to the same one.
    #[serde(default)]
    pub session: Option<String>,
    pub notes: Vec<Note>,
    #[serde(default)]
    pub undo: bool,
    #[serde(default)]
    pub commits: Vec<String>,
    /// `flow`, `all` or `none`: what was photographed again.
    #[serde(default)]
    pub checked: Option<String>,
    #[serde(default)]
    pub changes: Vec<Change>,
    /// Screens that could not be reached after the change.
    #[serde(default)]
    pub broken: Vec<String>,
    #[serde(default)]
    pub moves: Moves,
    /// When a session took this round.
    #[serde(default)]
    pub taken: u64,
    /// Seconds of work and tokens, over all rounds.
    #[serde(default)]
    pub took: u64,
    #[serde(default)]
    pub tokens: Vec<Tokens>,
}

/// What a second look at the screens found.
#[derive(Default)]
pub struct Check {
    pub what: String,
    pub moves: Moves,
    pub changes: Vec<Change>,
    pub broken: Vec<String>,
    pub alike: std::collections::BTreeMap<String, f64>,
}

impl Order {
    fn new(id: u32, target: Target, text: &str) -> Self {
        let notes = vec![Note { who: "you".into(), text: text.into(), at: now() }];
        Self { id, kind: Kind::Screen, tidy: false, language: None, target, wear: None, status: Status::Draft, session: None, notes, undo: false, commits: vec![], checked: None, changes: vec![], broken: vec![], moves: Moves::default(), taken: 0, took: 0, tokens: vec![] }
    }
}

#[derive(Default, Serialize, Deserialize)]
struct Book {
    last: u32,
    orders: Vec<Order>,
}

/// An AI session that has dimroom connected.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    /// The program it runs in, as the owner knows it.
    #[serde(default)]
    pub client: String,
    /// Whether `claude --resume` can open it again.
    pub resumable: bool,
    pub waiting: bool,
    pub seen: u64,
}

pub fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

#[derive(Clone)]
pub struct Desk {
    dir: PathBuf,
    captures: PathBuf,
    flows: PathBuf,
}

impl Desk {
    pub fn open(project: &Project) -> Result<Self> {
        let dir = crate::home::orders_dir()?.join(project.slug());
        for part in ["sessions", "before", "marked"] {
            std::fs::create_dir_all(dir.join(part))?;
        }
        Ok(Self { dir, captures: project.captures()?, flows: project.flows_dir() })
    }

    fn change<T>(&self, work: impl FnOnce(&mut Book) -> Result<T>) -> Result<T> {
        let lock = std::fs::File::create(self.dir.join("lock"))?;
        lock.lock()?;
        let mut book = self.read()?;
        let answer = work(&mut book)?;
        let temp = self.dir.join("orders.json.new");
        std::fs::write(&temp, serde_json::to_vec_pretty(&book)?)?;
        std::fs::rename(temp, self.dir.join("orders.json"))?;
        Ok(answer)
    }

    fn read(&self) -> Result<Book> {
        match std::fs::read(self.dir.join("orders.json")) {
            Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| format!("{} is not valid", self.dir.join("orders.json").display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Book::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn list(&self) -> Result<Vec<Order>> {
        Ok(self.read()?.orders)
    }

    fn on<T>(&self, id: u32, allowed: &[Status], work: impl FnOnce(&mut Order) -> Result<T>) -> Result<T> {
        self.change(|book| {
            let order = book.orders.iter_mut().find(|o| o.id == id).with_context(|| format!("there is no order {id}"))?;
            ensure!(allowed.contains(&order.status), "order {id} is {:?} now", order.status);
            work(order)
        })
    }

    pub fn marked(&self, id: u32) -> PathBuf {
        self.dir.join(format!("marked/{id}.jpg"))
    }

    pub fn before(&self, id: u32) -> PathBuf {
        self.dir.join(format!("before/{id}"))
    }

    // What the owner does.

    /// Asks for the map to be brought up to date. One at a time: a second would redo the first.
    pub fn map(&self, text: &str, session: Option<String>, tidy: bool, language: Option<String>) -> Result<u32> {
        self.change(|book| {
            ensure!(!book.orders.iter().any(|o| o.kind == Kind::Map && !matches!(o.status, Status::Accepted | Status::Undone)), "the last map order is not finished yet");
            book.last += 1;
            let text = if text.trim().is_empty() { "Bring the map up to date" } else { text.trim() };
            book.orders.push(Order { kind: Kind::Map, tidy, language, status: Status::Sent, session, ..Order::new(book.last, Target::default(), text) });
            Ok(book.last)
        })
    }

    pub fn add(&self, target: Target, text: &str, picture: Option<&[u8]>) -> Result<u32> {
        ensure!(!text.trim().is_empty(), "write what to change");
        self.change(|book| {
            book.last += 1;
            if let Some(bytes) = picture {
                std::fs::write(self.marked(book.last), bytes)?;
            }
            book.orders.push(Order::new(book.last, target, text.trim()));
            Ok(book.last)
        })
    }

    /// Asks for a look from the fitting room. `pictures` is a folder that shows it on each screen.
    pub fn wear(&self, wear: Wear, text: &str, pictures: &Path, session: Option<String>) -> Result<u32> {
        let key = wear.screens.first().context("a look needs a screen")?;
        let [flow, state, variant, size] = key.split('/').collect::<Vec<_>>()[..] else { anyhow::bail!("\"{key}\" is not a screen") };
        let target = Target { flow: flow.into(), state: state.into(), variant: variant.into(), size: size.into(), ..Target::default() };
        self.change(|book| {
            book.last += 1;
            std::fs::create_dir_all(self.dir.join("wanted"))?;
            std::fs::rename(pictures, self.wanted(book.last)).context("cannot keep the pictures of the look")?;
            book.orders.push(Order { wear: Some(wear), status: Status::Sent, session, ..Order::new(book.last, target, text) });
            Ok(book.last)
        })
    }

    pub fn wanted(&self, id: u32) -> PathBuf {
        self.dir.join(format!("wanted/{id}"))
    }

    pub fn edit(&self, id: u32, text: &str) -> Result<()> {
        ensure!(!text.trim().is_empty(), "write what to change");
        self.on(id, &[Status::Draft], |o| {
            o.notes[0].text = text.trim().into();
            Ok(())
        })
    }

    /// Hands an order over. Without a session, the first one that waits takes it. Also moves one away from a session that closed.
    pub fn send(&self, id: u32, session: Option<String>) -> Result<()> {
        self.on(id, &[Status::Draft, Status::Sent, Status::Working], |o| {
            (o.status, o.session) = (Status::Sent, session);
            Ok(())
        })
    }

    pub fn redo(&self, id: u32, text: &str) -> Result<()> {
        ensure!(!text.trim().is_empty(), "write what is still wrong");
        self.on(id, &[Status::Ready], |o| {
            o.notes.push(Note { who: "you".into(), text: text.trim().into(), at: now() });
            // Whatever came of taking it back, the owner's new words are the order now.
            (o.status, o.undo) = (Status::Sent, false);
            Ok(())
        })
    }

    pub fn accept(&self, id: u32) -> Result<()> {
        self.on(id, &[Status::Ready], |o| {
            o.status = if o.undo { Status::Undone } else { Status::Accepted };
            Ok(())
        })?;
        self.tidy(id);
        Ok(())
    }

    /// Asks the session to take its commits back. Without any, there is nothing to take back.
    pub fn undo(&self, id: u32, text: Option<&str>) -> Result<()> {
        let done = self.on(id, &[Status::Ready], |o| {
            if o.kind == Kind::Map {
                // The flows are dimroom's own files, so it puts them back itself.
                self.old_map(id)?;
                o.status = Status::Undone;
                return Ok(true);
            }
            o.undo = !o.commits.is_empty();
            // Part of the story, for the board and for a later round.
            o.notes.push(Note { who: "you".into(), text: text.unwrap_or("Take this change back").into(), at: now() });
            o.status = if o.undo { Status::Sent } else { Status::Undone };
            Ok(!o.undo)
        })?;
        if done {
            self.tidy(id);
        }
        Ok(())
    }

    pub fn delete(&self, id: u32) -> Result<()> {
        self.on(id, &[Status::Draft, Status::Sent, Status::Accepted, Status::Undone], |o| {
            // An order with commits still has work in the app that must be judged first.
            ensure!(o.status != Status::Sent || o.commits.is_empty(), "order {id} already changed the app: accept it or take it back");
            Ok(())
        })?;
        self.change(|book| {
            book.orders.retain(|o| o.id != id);
            Ok(())
        })?;
        self.tidy(id);
        Ok(())
    }

    fn tidy(&self, id: u32) {
        let _ = std::fs::remove_dir_all(self.before(id));
        let _ = std::fs::remove_file(self.marked(id));
        let _ = std::fs::remove_dir_all(self.wanted(id));
    }

    // What a session does.

    /// The next order for this session: first one it has not finished, then its own, then one nobody has.
    pub fn take(&self, session: &str) -> Result<Option<Order>> {
        let mine = |o: &Order| o.session.as_deref() == Some(session);
        let pick = |orders: &[Order]| {
            orders.iter().position(|o| o.status == Status::Working && mine(o)).or_else(|| orders.iter().position(|o| o.status == Status::Sent && (mine(o) || o.session.is_none())))
        };
        // Looks without the lock first: this runs twice a second while a session waits.
        if pick(&self.read()?.orders).is_none() {
            return Ok(None);
        }
        self.change(|book| {
            let Some(at) = pick(&book.orders) else { return Ok(None) };
            let order = &mut book.orders[at];
            if order.status == Status::Sent {
                order.taken = now();
            }
            (order.status, order.session) = (Status::Working, Some(session.into()));
            if order.kind == Kind::Map {
                self.keep_map(order.id)?;
            }
            self.keep_before(order.id)?;
            Ok(Some(order.clone()))
        })
    }

    fn keep_map(&self, id: u32) -> Result<()> {
        let dir = self.before(id).join("flows");
        if !dir.is_dir() {
            // Copied under another name first, so that half a copy is never taken for the old map.
            let half = self.before(id).join("flows.half");
            let _ = std::fs::remove_dir_all(&half);
            std::fs::create_dir_all(&half)?;
            for file in flow_files(&self.flows) {
                std::fs::copy(&file, half.join(file.file_name().context("no file name")?))?;
            }
            std::fs::rename(half, dir)?;
        }
        Ok(())
    }

    /// Puts the flows back as they were before a map order, with the pictures of screens that had left the board.
    fn old_map(&self, id: u32) -> Result<()> {
        let old = self.before(id).join("flows");
        ensure!(old.is_dir(), "the old map of order {id} is gone");
        for file in flow_files(&old) {
            std::fs::copy(&file, self.flows.join(file.file_name().context("no file name")?))?;
        }
        for file in flow_files(&self.flows) {
            if !old.join(file.file_name().context("no file name")?).is_file() {
                std::fs::remove_file(file)?;
            }
        }
        let _still = store::hold(&self.captures)?;
        if let (Some(before), Some(mut m)) = (self.before_manifest(id), store::load(&self.captures)) {
            for (key, shot) in before.shots {
                if m.shots.contains_key(&key) {
                    continue;
                }
                if let Some(file) = &shot.file {
                    store::carry(self.before(id).join(file), self.captures.join(&m.run).join(file))?;
                }
                m.shots.insert(key, shot);
            }
            store::save(&self.captures, &m)?;
        }
        Ok(())
    }

    /// Keeps the pictures from before the order, without storing them twice. A second round still compares with the first ones.
    fn keep_before(&self, id: u32) -> Result<()> {
        let dir = self.before(id);
        if dir.join("current.json").is_file() {
            return Ok(());
        }
        let _still = store::hold(&self.captures)?;
        let Some(m) = store::load(&self.captures) else { return Ok(()) };
        for file in m.shots.values().filter_map(|s| s.file.as_ref()) {
            store::carry(self.captures.join(&m.run).join(file), dir.join(file)).with_context(|| format!("cannot keep {file}"))?;
        }
        std::fs::write(dir.join("current.json"), serde_json::to_vec(&m)?)?;
        Ok(())
    }

    pub fn before_manifest(&self, id: u32) -> Option<Manifest> {
        store::load(&self.before(id))
    }

    pub fn working(&self, id: u32, session: &str) -> Result<Order> {
        self.on(id, &[Status::Working], |o| {
            ensure!(o.session.as_deref() == Some(session), "order {id} belongs to another session");
            Ok(o.clone())
        })
    }

    pub fn finish(&self, id: u32, session: &str, note: &str, commits: Vec<String>, check: Check) -> Result<()> {
        // Before the lock: a long session has a long record.
        let taken = self.list()?.iter().find(|o| o.id == id).map_or(0, |o| o.taken);
        let tokens = if taken > 0 { usage::between(session, taken, now()) } else { vec![] };
        self.on(id, &[Status::Working], |o| {
            ensure!(o.session.as_deref() == Some(session), "order {id} belongs to another session");
            o.notes.push(Note { who: "ai".into(), text: note.trim().into(), at: now() });
            if o.taken > 0 {
                o.took += now().saturating_sub(o.taken);
                usage::add(&mut o.tokens, tokens);
            }
            let had = o.commits.len();
            for c in commits {
                if !o.commits.contains(&c) {
                    o.commits.push(c);
                }
            }
            if let Some(w) = &mut o.wear {
                w.alike = check.alike;
            }
            // Without a revert commit the change is still in the app, so it must not count as taken back.
            o.undo &= o.commits.len() > had;
            (o.status, o.checked, o.changes, o.broken, o.moves) = (Status::Ready, Some(check.what), check.changes, check.broken, check.moves);
            Ok(())
        })
    }

    // Sessions say every few seconds that they are still open.

    fn session_file(&self, id: &str) -> PathBuf {
        let plain: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' }).collect();
        self.dir.join(format!("sessions/{plain}.json"))
    }

    pub fn here(&self, session: &Session) -> Result<()> {
        let file = self.session_file(&session.id);
        let temp = file.with_extension("new");
        std::fs::write(&temp, serde_json::to_vec(session)?)?;
        Ok(std::fs::rename(temp, file)?)
    }

    pub fn gone(&self, id: &str) {
        let _ = std::fs::remove_file(self.session_file(id));
    }

    pub fn sessions(&self) -> Vec<Session> {
        let Ok(entries) = std::fs::read_dir(self.dir.join("sessions")) else { return vec![] };
        let mut all: Vec<Session> = entries.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "json")).filter_map(|e| serde_json::from_slice(&std::fs::read(e.path()).ok()?).ok()).collect();
        all.retain(|s| now().saturating_sub(s.seen) < 12);
        all.sort_by(|a, b| a.id.cmp(&b.id));
        all
    }
}

fn flow_files(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect()
}

/// Every picture in both captures that looks different. Tiny differences in smoothing do not count.
pub fn compare(before: (&Path, &Manifest), after: (&Path, &Manifest), keys: Vec<String>) -> Vec<Change> {
    let next = std::sync::atomic::AtomicUsize::new(0);
    let found = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()) {
            s.spawn(|| {
                while let Some(key) = keys.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
                    let file = |(dir, m): (&Path, &Manifest)| std::fs::read(dir.join(m.shots.get(key)?.file.as_ref()?)).ok();
                    if let (Some(a), Some(b)) = (file(before), file(after)) && a != b && let Some(area) = difference(&a, &b) {
                        found.lock().unwrap().push(Change { key: key.clone(), area });
                    }
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap();
    found.sort_by_key(|c| keys.iter().position(|k| *k == c.key));
    found
}

/// The picture of a screen in a flat folder.
pub fn flat(key: &str) -> String {
    format!("{}.webp", key.replace('/', "."))
}

/// How much of two pictures is the same, from 0 to 1. None when they cannot be laid on each other.
pub fn alike(a: &[u8], b: &[u8]) -> Option<f64> {
    let ((w, h, step, a), (w2, h2, step2, b)) = (pixels(a)?, pixels(b)?);
    if (w, h) != (w2, h2) {
        return None;
    }
    let other = a.chunks_exact(step).zip(b.chunks_exact(step2)).filter(|(p, q)| p.iter().zip(*q).take(3).any(|(x, y)| x.abs_diff(*y) > 24)).count();
    Some(1.0 - other as f64 / (w * h) as f64)
}

fn difference(a: &[u8], b: &[u8]) -> Option<[f64; 4]> {
    let whole = Some([0.0, 0.0, 1.0, 1.0]);
    let (Some((w, h, step, a)), Some((w2, h2, step2, b))) = (pixels(a), pixels(b)) else { return whole };
    if (w, step) != (w2, step2) {
        return whole;
    }
    let (mut count, mut left, mut top, mut right, mut bottom) = (0, w, h, 0, 0);
    for (i, (p, q)) in a.chunks_exact(step).zip(b.chunks_exact(step)).enumerate() {
        if p.iter().zip(q).any(|(x, y)| x.abs_diff(*y) > 24) {
            let (x, y) = (i % w, i / w);
            count += 1;
            (left, top, right, bottom) = (left.min(x), top.min(y), right.max(x + 1), bottom.max(y + 1));
        }
    }
    // A long page that grew or shrank differs from there to its end.
    if h != h2 {
        (left, right, bottom, count) = (0, w, h2, usize::MAX);
        top = top.min(h).min(h2 - h2 / 100 - 1);
    }
    let part = |n: usize, of: usize| n as f64 / of as f64;
    (count > 12).then(|| [part(left, w), part(top, h2), part(right - left, w), part(bottom - top, h2)])
}

/// Width, height, bytes per pixel, and the pixels.
fn pixels(webp: &[u8]) -> Option<(usize, usize, usize, Vec<u8>)> {
    let mut d = image_webp::WebPDecoder::new(std::io::Cursor::new(webp)).ok()?;
    let (w, h) = d.dimensions();
    let mut out = vec![0; d.output_buffer_size()?];
    d.read_image(&mut out).ok()?;
    Some((w as usize, h as usize, if d.has_alpha() { 4 } else { 3 }, out))
}
