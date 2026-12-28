//! A project: the `.dimroom/` folder beside an app. It says how to reach each screen; it never holds pictures.
use anyhow::{Context, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

fn retina() -> f64 {
    2.0
}

fn step_timeout() -> u32 {
    10_000
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Size {
    pub id: String,
    pub name: String,
    pub width: u32,
    pub height: u32,
    #[serde(default = "retina")]
    pub scale: f64,
}

/// The same screens seen another way, such as a language or a role.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Variant {
    pub id: String,
    pub name: String,
    /// A command that signs in and prints `name=value` cookies or `localStorage:name=value` items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub session: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Config {
    pub name: String,
    pub base_url: String,
    pub sizes: Vec<Size>,
    pub variants: Vec<Variant>,
    /// Selectors of things that are not part of the app, such as a development badge.
    #[serde(default)]
    pub hide: Vec<String>,
    /// Addresses the app must not reach while it is photographed, such as the one that saves progress.
    #[serde(default)]
    pub block: Vec<String>,
    /// How long a step may wait for its element.
    #[serde(default = "step_timeout")]
    pub step_timeout_ms: u32,
    /// The model of the helper that walks through the app for a new map. Left out, the AI picks a cheaper one than its own.
    /// `same` means no helper.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub walker: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Step {
    Click { click: String },
    Fill { fill: String, value: String },
    Press { press: String },
    WaitFor {
        #[serde(rename = "waitFor")]
        wait_for: String,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct State {
    pub id: String,
    pub name: String,
    /// What kind of screen this is. The board can show every screen with the same layout together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub layout: Option<String>,
    /// The part of the journey this screen belongs to. Neighbours with the same words are shown together.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub chapter: Option<String>,
    /// The state these steps start from. Without it, they start from the opened route.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<String>,
    /// `false`: the steps also work from any earlier state, so the page need not be opened again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fresh: Option<bool>,
    /// Photograph the whole page, not only what the window shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<bool>,
    #[serde(default)]
    pub steps: Vec<Step>,
    /// Steps that return to `from`, such as closing a dialog.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub back: Option<Vec<Step>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Flow {
    pub id: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    /// One sentence for the owner: what a user gets done here.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary: Option<String>,
    /// The state whose picture stands for the flow. The first one when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cover: Option<String>,
    pub route: String,
    /// A selector that appears when the opened route is ready to use.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ready: Option<String>,
    /// Ids of the sizes and variants to use; all of them when left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sizes: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub variants: Option<Vec<String>>,
    /// Photograph the whole page, not only what the window shows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub whole: Option<bool>,
    pub states: Vec<State>,
}

/// More kinds of screen than this are no help to choose from.
pub const MANY_KINDS: usize = 14;

pub struct Project {
    /// The app's folder, which holds `.dimroom/`. Session commands run here.
    pub root: PathBuf,
    pub config: Config,
    pub flows: Vec<Flow>,
}

/// Ids become file names and addresses, so they stay plain.
fn check_id(what: &str, id: &str) -> Result<()> {
    let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
    ensure!(!id.is_empty() && id.chars().all(plain), "{what} id \"{id}\": use lowercase letters, digits and hyphens");
    Ok(())
}

fn unique<'a>(what: &str, ids: impl Iterator<Item = &'a str>) -> Result<()> {
    let mut seen = HashSet::new();
    for id in ids {
        check_id(what, id)?;
        ensure!(seen.insert(id), "two {what}s have the id \"{id}\"");
    }
    Ok(())
}

impl Project {
    /// Opens the project in `start` or the nearest folder above it.
    pub fn find(start: &Path) -> Result<Self> {
        let start = std::path::absolute(start)?;
        for dir in start.ancestors() {
            from_old_name(dir)?;
        }
        match start.ancestors().find(|d| d.join(".dimroom/dimroom.json").is_file()) {
            Some(root) => Self::open(root),
            None => bail!("no .dimroom/dimroom.json in {} or above it. Run \"dimroom\" in your app's folder", start.display()),
        }
    }

    pub fn open(root: &Path) -> Result<Self> {
        let dir = root.join(".dimroom");
        let config: Config = read(&dir.join("dimroom.json"))?;
        let flows = flows(&dir.join("flows"))?;
        let project = Self { root: root.to_path_buf(), config, flows };
        project.check()?;
        Ok(project)
    }

    /// The project as it would be with this flow, new or changed. Fails when the flow is not valid.
    pub fn with(mut self, flow: Flow) -> Result<Self> {
        self.flows.retain(|f| f.id != flow.id);
        self.flows.push(flow);
        self.check()?;
        Ok(self)
    }

    /// The kinds of screen the flows name, each once.
    pub fn kinds(&self) -> Vec<&str> {
        self.flows.iter().flat_map(|f| f.states.iter().filter_map(|s| s.layout.as_deref())).collect::<std::collections::BTreeSet<_>>().into_iter().collect()
    }

    pub fn flows_dir(&self) -> PathBuf {
        self.root.join(".dimroom/flows")
    }

    fn check(&self) -> Result<()> {
        let c = &self.config;
        ensure!(c.base_url.starts_with("http://") || c.base_url.starts_with("https://"), "baseUrl must start with http:// or https://");
        ensure!(!c.sizes.is_empty() && !c.variants.is_empty(), "dimroom.json needs at least one size and one variant");
        unique("size", c.sizes.iter().map(|s| s.id.as_str()))?;
        unique("variant", c.variants.iter().map(|v| v.id.as_str()))?;
        unique("flow", self.flows.iter().map(|f| f.id.as_str()))?;
        for f in &self.flows {
            let known = |ids: &Option<Vec<String>>, all: Vec<&str>, what: &str| -> Result<()> {
                for id in ids.iter().flatten() {
                    ensure!(all.contains(&id.as_str()), "flow \"{}\" names the {what} \"{id}\", which dimroom.json does not have", f.id);
                }
                Ok(())
            };
            known(&f.sizes, c.sizes.iter().map(|s| s.id.as_str()).collect(), "size")?;
            known(&f.variants, c.variants.iter().map(|v| v.id.as_str()).collect(), "variant")?;
            ensure!(f.route.starts_with('/'), "flow \"{}\": route must start with /", f.id);
            unique("state", f.states.iter().map(|s| s.id.as_str())).with_context(|| format!("flow \"{}\"", f.id))?;
            if let Some(cover) = &f.cover {
                ensure!(f.states.iter().any(|s| s.id == *cover), "flow \"{}\": cover names \"{cover}\", which is not one of its states", f.id);
            }
            // `from` must name an earlier state, which also rules out circles.
            let mut earlier = HashSet::new();
            for s in &f.states {
                if let Some(from) = &s.from {
                    ensure!(earlier.contains(from.as_str()), "flow \"{}\", state \"{}\": from names \"{from}\", which is not an earlier state", f.id, s.id);
                }
                earlier.insert(s.id.as_str());
            }
        }
        Ok(())
    }

    pub fn sizes_of<'a>(&'a self, flow: &'a Flow) -> impl Iterator<Item = &'a Size> {
        self.config.sizes.iter().filter(|s| flow.sizes.as_ref().is_none_or(|ids| ids.contains(&s.id)))
    }

    pub fn variants_of<'a>(&'a self, flow: &'a Flow) -> impl Iterator<Item = &'a Variant> {
        self.config.variants.iter().filter(|v| flow.variants.as_ref().is_none_or(|ids| ids.contains(&v.id)))
    }

    /// Where this project's pictures go. The path is part of the name, so two copies of an app never mix.
    pub fn captures(&self) -> Result<PathBuf> {
        Ok(crate::home::captures_dir()?.join(self.slug()))
    }

    pub fn slug(&self) -> String {
        let slug: String = self.config.name.to_lowercase().chars().map(|c| if c.is_ascii_alphanumeric() { c } else { '-' }).collect();
        // FNV-1a: small, and the same on every run.
        let hash = self.root.to_string_lossy().bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3));
        format!("{slug}-{:08x}", hash as u32)
    }
}

/// Gives the folder of a project from before the new name its new names. The file goes first: without it the folder is not a project.
fn from_old_name(dir: &Path) -> Result<()> {
    let (old, new) = (dir.join(".showmei"), dir.join(".dimroom"));
    if new.exists() || !old.join("showmei.json").is_file() && !old.join("dimroom.json").is_file() {
        return Ok(());
    }
    if old.join("showmei.json").is_file() {
        std::fs::rename(old.join("showmei.json"), old.join("dimroom.json"))?;
    }
    crate::home::moved(&old, &new)
}

/// The flows in a folder, in the order of their file names.
pub fn flows(dir: &Path) -> Result<Vec<Flow>> {
    let mut files: Vec<_> = std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "json")).collect();
    files.sort();
    files.iter().map(|f| read(f)).collect()
}

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let text = std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()))?;
    serde_json::from_str(&text).with_context(|| format!("{} is not valid", path.display()))
}

pub fn init(root: &Path) -> Result<PathBuf> {
    let dir = std::path::absolute(root)?.join(".dimroom");
    ensure!(!dir.exists(), "{} already exists", dir.display());
    std::fs::create_dir_all(dir.join("flows"))?;
    let name = dir.parent().and_then(|p| p.file_name()).map_or("app".into(), |n| n.to_string_lossy().into_owned());
    let config = Config {
        name,
        base_url: "http://localhost:3000".into(),
        sizes: vec![
            Size { id: "phone".into(), name: "Phone".into(), width: 390, height: 844, scale: 2.0 },
            Size { id: "desktop".into(), name: "Desktop".into(), width: 1440, height: 900, scale: 1.0 },
        ],
        variants: vec![Variant { id: "default".into(), name: "Default".into(), session: None }],
        hide: vec![],
        block: vec![],
        step_timeout_ms: step_timeout(),
        walker: None,
    };
    std::fs::write(dir.join("dimroom.json"), serde_json::to_string_pretty(&config)? + "\n")?;
    Ok(dir)
}
