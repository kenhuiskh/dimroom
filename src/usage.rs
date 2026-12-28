//! What an order cost, from the records Claude Code keeps on this computer. Their format is Claude Code's own and may change:
//! then there is simply no number. Only counts are read, never what was said.
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap};
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};

/// Tokens of one model.
#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
pub struct Tokens {
    pub model: String,
    /// Read for the first time.
    pub read: u64,
    /// Read again from the cache, which costs far less.
    pub again: u64,
    pub written: u64,
}

/// What a session and its helpers used from one second to another, by model.
pub fn between(session: &str, from: u64, to: u64) -> Vec<Tokens> {
    let home = std::env::var_os("CLAUDE_CONFIG_DIR").filter(|d| !d.is_empty()).map(PathBuf::from).or_else(|| Some(std::env::home_dir()?.join(".claude")));
    home.map(|h| read(&h.join("projects"), session, from, to)).unwrap_or_default()
}

fn read(projects: &Path, session: &str, from: u64, to: u64) -> Vec<Tokens> {
    if session.is_empty() || !session.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        return vec![];
    }
    let list = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten().map(|e| e.path()).collect::<Vec<_>>();
    let mut files = vec![];
    for project in list(projects) {
        files.push(project.join(format!("{session}.jsonl")));
        files.extend(list(&project.join(session).join("subagents")).into_iter().filter(|p| p.extension().is_some_and(|x| x == "jsonl")));
    }
    // One answer is written on several lines, each with the count so far: the last one stands.
    let mut answers: HashMap<String, Tokens> = HashMap::new();
    let (from, to) = (stamp(from), stamp(to));
    for file in files.iter().filter_map(|f| std::fs::File::open(f).ok()) {
        for line in BufReader::new(file).lines().map_while(Result::ok).filter(|l| l.contains("\"usage\"")) {
            let Ok(v) = serde_json::from_str::<Value>(&line) else { continue };
            let (m, u) = (&v["message"], &v["message"]["usage"]);
            let (Some(id), Some(at)) = (m["id"].as_str(), v["timestamp"].as_str().and_then(|t| t.get(..19))) else { continue };
            if !u.is_object() || at < from.as_str() || at > to.as_str() {
                continue;
            }
            let n = |name: &str| u[name].as_u64().unwrap_or(0);
            answers.insert(id.into(), Tokens { model: m["model"].as_str().unwrap_or_default().into(), read: n("input_tokens") + n("cache_creation_input_tokens"), again: n("cache_read_input_tokens"), written: n("output_tokens") });
        }
    }
    let mut sum = vec![];
    add(&mut sum, answers.into_values());
    sum
}

/// Adds up by model, the one that read most first.
pub fn add(sum: &mut Vec<Tokens>, more: impl IntoIterator<Item = Tokens>) {
    let mut by: BTreeMap<String, Tokens> = BTreeMap::new();
    for t in std::mem::take(sum).into_iter().chain(more).filter(|t| t.read + t.again + t.written > 0) {
        let s = by.entry(t.model.clone()).or_insert_with(|| Tokens { model: t.model.clone(), ..Tokens::default() });
        (s.read, s.again, s.written) = (s.read + t.read, s.again + t.again, s.written + t.written);
    }
    sum.extend(by.into_values());
    sum.sort_by_key(|t| std::cmp::Reverse(t.read));
}

/// Seconds since 1970 as the records write them, in UTC: `2026-12-27T18:52:54`. Such texts sort by time.
fn stamp(seconds: u64) -> String {
    let (days, s) = ((seconds / 86_400) as i64, seconds % 86_400);
    // Days to a date, counting years from March so that a leap day comes last.
    let z = days + 719_468;
    let (era, doe) = (z / 146_097, z % 146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, if mp < 10 { mp + 3 } else { mp - 9 });
    let y = yoe + era * 400 + i64::from(m <= 2);
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_time_as_the_records_do() {
        assert_eq!(stamp(0), "1970-01-01T00:00:00");
        assert_eq!(stamp(1_709_210_096), "2024-02-29T12:34:56");
        assert_eq!(stamp(1_798_415_574), "2026-12-27T23:52:54");
    }

    #[test]
    fn adds_up_a_session_and_its_helpers() {
        let dir = std::env::temp_dir().join(format!("showmei-usage-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("app/s-1/subagents")).unwrap();
        let line = |id: &str, model: &str, at: u64, out: u64| format!(r#"{{"timestamp":"{}.123Z","message":{{"id":"{id}","model":"{model}","usage":{{"input_tokens":1,"cache_creation_input_tokens":10,"cache_read_input_tokens":100,"output_tokens":{out}}}}}}}"#, stamp(at)) + "\n";
        std::fs::write(dir.join("app/s-1.jsonl"), line("early", "big", 50, 9) + &line("a", "big", 100, 1) + &line("a", "big", 101, 5) + "not json \"usage\"\n" + &line("late", "big", 300, 9)).unwrap();
        std::fs::write(dir.join("app/s-1/subagents/agent-x.jsonl"), line("b", "small", 150, 7) + &line("c", "small", 160, 7)).unwrap();
        let found = read(&dir, "s-1", 100, 200);
        std::fs::remove_dir_all(&dir).unwrap();
        assert_eq!(found, [Tokens { model: "small".into(), read: 22, again: 200, written: 14 }, Tokens { model: "big".into(), read: 11, again: 100, written: 5 }]);
        assert!(read(&dir, "../x", 0, 9).is_empty());
    }
}
