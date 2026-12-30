//! The fitting room: a few screens, frozen as they were, and the looks the owner tried on them.
//! The board does the colouring. Here the frozen pages and the history are kept, and a chosen look becomes an order.
use crate::orders::{self, Desk, Swap, Wear, now};
use crate::project::{Flow, Project};
use crate::{capture, worker};
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

/// More than this do not fit beside each other, and make each change of colour slow.
const MOST: usize = 6;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Screen {
    /// `flow/state/variant/size`
    pub key: String,
    /// How much of the frozen page looks like the app did, from 0 to 1.
    pub alike: f64,
    /// What could not come along, such as a canvas.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lost: Vec<String>,
}

/// One version. The first of a fitting is the app's own colours. Nothing changes a look later: another one comes after it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Look {
    pub id: u32,
    /// The look it was made from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub parent: Option<u32>,
    pub at: u64,
    /// By part of the look, such as `ground`, `ink` or `c1`: a colour as `#rrggbb`.
    pub colours: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Fitting {
    pub id: u32,
    pub at: u64,
    /// The app's commit when the screens were frozen.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    pub screens: Vec<Screen>,
    #[serde(default)]
    pub looks: Vec<Look>,
}

#[derive(Default, Serialize, Deserialize)]
struct Book {
    last: u32,
    fittings: Vec<Fitting>,
}

pub struct Room {
    dir: PathBuf,
}

/// A folder that goes away unless it was moved to its place.
struct Half(PathBuf);
impl Drop for Half {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn is_colour(s: &str) -> bool {
    s.len() == 7 && s.starts_with('#') && s[1..].chars().all(|c| c.is_ascii_hexdigit())
}

/// The flow with only the wanted states and those on the way to them.
fn towards(flow: &Flow, wanted: &BTreeSet<&str>) -> Flow {
    let mut need = BTreeSet::new();
    for id in wanted {
        let mut at = Some(*id);
        while let Some(id) = at.filter(|id| need.insert(*id)) {
            at = flow.states.iter().find(|s| s.id == id).and_then(|s| s.from.as_deref());
        }
    }
    Flow { states: flow.states.iter().filter(|s| need.contains(s.id.as_str())).cloned().collect(), ..flow.clone() }
}

impl Room {
    pub fn open(project: &Project) -> Result<Self> {
        Ok(Self { dir: crate::home::fittings_dir()?.join(project.slug()) })
    }

    pub fn folder(&self, id: u32) -> PathBuf {
        self.dir.join(id.to_string())
    }

    fn read(&self) -> Result<Book> {
        let file = self.dir.join("fittings.json");
        match std::fs::read(&file) {
            Ok(bytes) => serde_json::from_slice(&bytes).with_context(|| format!("{} is not valid", file.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Book::default()),
            Err(e) => Err(e.into()),
        }
    }

    fn change<T>(&self, work: impl FnOnce(&mut Book) -> Result<T>) -> Result<T> {
        std::fs::create_dir_all(&self.dir)?;
        let lock = std::fs::File::create(self.dir.join("lock"))?;
        lock.lock()?;
        let mut book = self.read()?;
        let answer = work(&mut book)?;
        let temp = self.dir.join("fittings.json.new");
        std::fs::write(&temp, serde_json::to_vec_pretty(&book)?)?;
        std::fs::rename(temp, self.dir.join("fittings.json"))?;
        Ok(answer)
    }

    pub fn list(&self) -> Result<Vec<Fitting>> {
        Ok(self.read()?.fittings)
    }

    /// A folder for work that is not done yet.
    fn half(&self) -> Result<Half> {
        static NEXT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let dir = self.dir.join(format!("half-{}-{}", std::process::id(), NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)));
        std::fs::create_dir_all(&dir)?;
        Ok(Half(dir))
    }

    /// Plays the way to each screen and freezes it there. The app must be running.
    pub async fn make(&self, project: &Project, screens: Vec<String>) -> Result<u32> {
        ensure!((1..=MOST).contains(&screens.len()), "choose 1 to {MOST} screens");
        let mut plays: BTreeMap<(&str, &str, &str), BTreeSet<&str>> = BTreeMap::new();
        for key in &screens {
            let [flow, state, variant, size] = key.split('/').collect::<Vec<_>>()[..] else { anyhow::bail!("\"{key}\" is not a screen") };
            plays.entry((flow, variant, size)).or_default().insert(state);
        }
        let worker = worker::install().await?;
        let url = &project.config.base_url;
        let (mut sessions, mut jobs, mut freeze) = (BTreeMap::new(), vec![], BTreeSet::new());
        for ((flow, variant, size), states) in &plays {
            let f = project.flows.iter().find(|f| f.id == *flow).with_context(|| format!("there is no flow \"{flow}\""))?;
            let v = project.variants_of(f).find(|v| v.id == *variant).with_context(|| format!("{flow} has no variant \"{variant}\""))?;
            let z = project.sizes_of(f).find(|z| z.id == *size).with_context(|| format!("{flow} has no size \"{size}\""))?;
            for s in states {
                ensure!(f.states.iter().any(|x| x.id == *s), "{flow} has no screen \"{s}\"");
                freeze.insert(format!("{flow}/{s}"));
            }
            if !sessions.contains_key(variant) {
                sessions.insert(*variant, capture::sign_in(project, v, url).await?);
            }
            let s = &sessions[variant];
            jobs.push(serde_json::json!({ "flow": towards(f, states), "size": z, "variant": { "id": v.id, "cookies": s.cookies, "localStorage": s.local_storage } }));
        }
        let half = self.half()?;
        let job = serde_json::json!({ "baseUrl": url, "outDir": half.0, "jobs": capture::jobs().min(4), "stepTimeoutMs": project.config.step_timeout_ms, "hide": project.config.hide, "block": project.config.block, "freeze": freeze, "plays": jobs });
        let commit = capture::commit(project).await;
        let done = capture::drive(&worker, &job, 0, now(), None).await?;
        let mut kept = vec![];
        for key in screens {
            // A failed state on the way says more than its follower.
            let why = || done.shots.values().filter_map(|s| s.problem.clone()).find(|p| !p.starts_with("not reached, because")).unwrap_or_else(|| "it was not reached".into());
            done.shots.get(&key).and_then(|s| s.file.as_ref()).with_context(|| format!("cannot freeze {key}: {}", why()))?;
            let (live, still) = (half.0.join(orders::flat(&key)), half.0.join(format!("{}.frozen.webp", key.replace('/', "."))));
            let alike = orders::alike(&std::fs::read(live)?, &std::fs::read(&still)?).unwrap_or_default();
            std::fs::remove_file(still)?;
            kept.push(Screen { lost: done.lost.get(&key).cloned().unwrap_or_default(), key, alike });
        }
        self.change(|book| {
            book.last += 1;
            std::fs::rename(&half.0, self.folder(book.last))?;
            book.fittings.push(Fitting { id: book.last, at: now(), commit, screens: kept, looks: vec![] });
            Ok(book.last)
        })
    }

    /// Adds a look to the history. The same colours twice in a row are one look.
    pub fn keep(&self, id: u32, parent: Option<u32>, colours: BTreeMap<String, String>) -> Result<u32> {
        ensure!(!colours.is_empty() && colours.len() <= 12 && colours.values().all(|c| is_colour(c)), "a look needs colours such as #1f4b99");
        self.change(|book| {
            let f = book.fittings.iter_mut().find(|f| f.id == id).with_context(|| format!("there is no fitting {id}"))?;
            if let Some(same) = f.looks.iter().find(|l| l.colours == colours) {
                return Ok(same.id);
            }
            let next = f.looks.last().map_or(1, |l| l.id + 1);
            f.looks.push(Look { id: next, parent: parent.filter(|p| f.looks.iter().any(|l| l.id == *p)), at: now(), colours });
            Ok(next)
        })
    }

    pub fn delete(&self, id: u32) -> Result<()> {
        self.change(|book| {
            book.fittings.retain(|f| f.id != id);
            Ok(())
        })?;
        let _ = std::fs::remove_dir_all(self.folder(id));
        Ok(())
    }

    /// Photographs the chosen look and sends it as an order.
    #[allow(clippy::too_many_arguments)]
    pub async fn wear(&self, project: &Project, id: u32, look: u32, text: &str, session: Option<String>, swaps: Vec<Swap>, pages: BTreeMap<String, String>) -> Result<u32> {
        ensure!(!text.trim().is_empty() && !swaps.is_empty(), "this look changes nothing");
        ensure!(swaps.iter().all(|s| is_colour(&s.to)), "a look needs colours such as #1f4b99");
        let f = self.list()?.into_iter().find(|f| f.id == id).with_context(|| format!("there is no fitting {id}"))?;
        ensure!(f.looks.iter().any(|l| l.id == look), "fitting {id} has no look {look}");
        let (work, out) = (self.half()?, self.half()?);
        let mut render = vec![];
        for s in &f.screens {
            let html = pages.get(&s.key).with_context(|| format!("{} is missing", s.key))?;
            let size = s.key.rsplit('/').next().unwrap_or_default();
            let size = project.config.sizes.iter().find(|z| z.id == size).with_context(|| format!("there is no size \"{size}\" any more"))?;
            let page = work.0.join(orders::flat(&s.key)).with_extension("html");
            std::fs::write(&page, html)?;
            render.push(serde_json::json!({ "html": page, "size": size, "file": out.0.join(orders::flat(&s.key)) }));
        }
        capture::drive(&worker::install().await?, &serde_json::json!({ "render": render }), 0, now(), None).await?;
        let wear = Wear { fitting: id, look, screens: f.screens.into_iter().map(|s| s.key).collect(), swaps, alike: BTreeMap::new() };
        Desk::open(project)?.wear(wear, text.trim(), &out.0, session)
    }
}
