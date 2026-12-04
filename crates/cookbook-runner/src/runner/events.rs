//! Failure reasons forjar records but does not print.
//!
//! forjar prints a failed resource's `JIDOKA:` reason only under
//! `failure: stop_on_first`. Under any other policy the reason goes only into
//! `<state-dir>/<machine>/events.jsonl` as a `resource_failed` event (Qualify
//! at 77dfa3b: 22 of 33 failed recipes showed no reason). These helpers read
//! the events one apply added and render them as `JIDOKA:` lines.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// Each machine's `events.jsonl` under `state_dir`, with its line count now.
pub(super) fn mark(state_dir: &Path) -> Vec<(PathBuf, usize)> {
    let Ok(dirs) = std::fs::read_dir(state_dir) else {
        return Vec::new();
    };
    let mut logs: Vec<(PathBuf, usize)> = dirs
        .filter_map(Result::ok)
        .map(|d| d.path().join("events.jsonl"))
        .filter(|p| p.is_file())
        .map(|p| {
            let n = read(&p).lines().count();
            (p, n)
        })
        .collect();
    logs.sort();
    logs
}

/// `JIDOKA:` lines for the failures recorded since `before` that `printed`
/// does not already name.
pub(super) fn unprinted_failures(
    state_dir: &Path,
    before: &[(PathBuf, usize)],
    printed: &str,
) -> String {
    let mut out = String::new();
    for (path, _) in mark(state_dir) {
        let seen = before.iter().find(|(p, _)| *p == path).map_or(0, |e| e.1);
        for line in read(&path).lines().skip(seen) {
            out.push_str(&failure_reason(line, printed).unwrap_or_default());
        }
    }
    out
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap_or_default()
}

/// One `resource_failed` event as a `JIDOKA:` line and `!` detail lines, the
/// shape the report keeps; `None` for other events and printed reasons.
fn failure_reason(line: &str, printed: &str) -> Option<String> {
    let event: serde_json::Value = serde_json::from_str(line).ok()?;
    if event.get("event")?.as_str()? != "resource_failed" {
        return None;
    }
    let field = |k: &str| event.get(k).and_then(serde_json::Value::as_str);
    let who = format!("{}/{}", field("machine")?, field("resource")?);
    if printed.contains(&format!("JIDOKA: {who} failed")) {
        return None;
    }
    let mut detail = field("error")?.lines().filter(|l| !l.trim().is_empty());
    let first = detail.next().unwrap_or_default();
    let mut text = format!("JIDOKA: {who} failed (recorded in events.jsonl): {first}\n");
    for l in detail {
        let _ = writeln!(text, "  ! {l}");
    }
    Some(text)
}
