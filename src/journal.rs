//! One reproducible historical replay per JSON file.

use std::{fs, io::Write, path::Path};

use anyhow::{Context, Result};
use serde::Serialize;

use crate::{market::MarketSnapshot, replay, Replay, Strategy};

#[derive(Debug, Serialize)]
pub struct ReplayJournal {
    pub schema_version: u32,
    pub starting_cash: f64,
    pub snapshot: MarketSnapshot,
    pub replay: Replay,
}

impl ReplayJournal {
    pub fn new(snapshot: MarketSnapshot, strategy: Strategy, starting_cash: f64) -> Result<Self> {
        let replay = replay(&snapshot.replay_candles(), strategy, starting_cash)?;
        Ok(Self {
            schema_version: 1,
            starting_cash,
            snapshot,
            replay,
        })
    }

    /// Publish a complete file without overwriting an existing journal.
    pub fn save(&self, path: &Path) -> Result<()> {
        save_json(self, path)
    }
}

/// Write `value` as pretty JSON to a new file, publishing it only once complete.
/// Existing files are never overwritten.
pub fn save_json<T: Serialize>(value: &T, path: &Path) -> Result<()> {
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    fs::create_dir_all(parent).with_context(|| format!("could not create {}", parent.display()))?;
    let bytes = serde_json::to_vec_pretty(value).context("could not serialize journal")?;
    let mut file =
        tempfile::NamedTempFile::new_in(parent).context("could not create temporary journal")?;
    file.write_all(&bytes)?;
    file.write_all(b"\n")?;
    file.as_file().sync_all()?;
    file.persist_noclobber(path).with_context(|| {
        format!(
            "could not save journal to {} (existing files are never overwritten)",
            path.display()
        )
    })?;
    Ok(())
}
