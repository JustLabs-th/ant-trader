//! Run history: agent journals in one folder, listed newest first.

use std::{
    fs,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use anyhow::{bail, Context, Result};
use serde::Serialize;
use serde_json::Value;

use crate::agent::AgentJournal;

#[derive(Debug, Serialize)]
pub struct RunEntry {
    /// The file name without `.json`.
    pub id: String,
    pub source: String,
    pub symbol: String,
    pub interval: String,
    pub decider: String,
    pub model: Option<String>,
    pub decisions: usize,
    pub starting_cash: f64,
    pub equity: f64,
    pub saved_ms: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// Save a finished run under a new id. Never overwrites.
pub fn save(dir: &Path, journal: &AgentJournal) -> Result<String> {
    let id = format!(
        "agent-{}-{}-{}",
        journal.snapshot.symbol,
        journal.snapshot.interval,
        now_ms()
    );
    journal.save(&path(dir, &id)?)?;
    Ok(id)
}

fn path(dir: &Path, id: &str) -> Result<PathBuf> {
    if id.is_empty()
        || id.len() > 120
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
    {
        bail!("invalid run id");
    }
    Ok(dir.join(format!("{id}.json")))
}

pub fn load(dir: &Path, id: &str) -> Result<Value> {
    let path = path(dir, id)?;
    let bytes = fs::read(&path).with_context(|| format!("could not read run {id}"))?;
    serde_json::from_slice(&bytes).with_context(|| format!("run {id} is not valid JSON"))
}

/// Agent journals in `dir`, newest first. Unreadable files are skipped.
pub fn list(dir: &Path) -> Result<Vec<RunEntry>> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e).with_context(|| format!("could not list {}", dir.display())),
    };
    let mut runs: Vec<RunEntry> = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let name = entry.file_name().into_string().ok()?;
            let id = name.strip_suffix(".json")?.to_owned();
            path(dir, &id).ok()?;
            let saved_ms = entry
                .metadata()
                .ok()?
                .modified()
                .ok()?
                .duration_since(UNIX_EPOCH)
                .ok()
                .and_then(|d| u64::try_from(d.as_millis()).ok())
                .unwrap_or(0);
            let journal: Value = serde_json::from_slice(&fs::read(entry.path()).ok()?).ok()?;
            if journal["kind"] != "agent" {
                return None;
            }
            let text = |p: &str| {
                journal
                    .pointer(p)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_owned()
            };
            let number = |p: &str| journal.pointer(p).and_then(Value::as_f64).unwrap_or(0.0);
            Some(RunEntry {
                id,
                source: text("/snapshot/source"),
                symbol: text("/snapshot/symbol"),
                interval: text("/snapshot/interval"),
                decider: text("/run/decider/kind"),
                model: journal
                    .pointer("/run/decider/model")
                    .and_then(Value::as_str)
                    .map(str::to_owned),
                decisions: journal
                    .pointer("/run/steps")
                    .and_then(Value::as_array)
                    .map_or(0, Vec::len),
                starting_cash: number("/run/config/starting_cash"),
                equity: number("/run/equity"),
                saved_ms,
            })
        })
        .collect();
    runs.sort_by(|a, b| b.saved_ms.cmp(&a.saved_ms).then_with(|| b.id.cmp(&a.id)));
    Ok(runs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_cannot_escape_the_folder() {
        let dir = Path::new("/tmp/runs");
        assert!(path(dir, "../secret").is_err());
        assert!(path(dir, "a/b").is_err());
        assert!(path(dir, "").is_err());
        assert_eq!(
            path(dir, "agent-BTCUSDT-15m-1").unwrap(),
            dir.join("agent-BTCUSDT-15m-1.json")
        );
    }

    #[test]
    fn listing_skips_other_files_and_a_missing_folder_is_empty() {
        let dir = tempfile::tempdir().unwrap();
        assert!(list(&dir.path().join("none")).unwrap().is_empty());
        fs::write(dir.path().join("replay-x.json"), r#"{"schema_version":1}"#).unwrap();
        fs::write(dir.path().join("broken.json"), "{").unwrap();
        fs::write(
            dir.path().join("agent-A-1m-1.json"),
            r#"{"kind":"agent","snapshot":{"symbol":"A","interval":"1m","source":"synthetic"},
               "run":{"decider":{"kind":"ema_baseline","model":null},"steps":[{}],
                      "config":{"starting_cash":100.0},"equity":101.0}}"#,
        )
        .unwrap();
        let runs = list(dir.path()).unwrap();
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].symbol, "A");
        assert_eq!(runs[0].decisions, 1);
        assert_eq!(load(dir.path(), "agent-A-1m-1").unwrap()["kind"], "agent");
    }
}
