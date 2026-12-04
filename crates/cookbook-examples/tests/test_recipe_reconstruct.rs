//! `forjar state-reconstruct -m M --state-dir D` replays `D/M/events.jsonl`.
//!
//! Qualify at b8d720b failed recipe 85 at `reconstruct` with `no event log for
//! machine 'target' at /var/lib/forjar/state/target/events.jsonl`: the
//! recipe's own apply records its events in the runner's state directory, not
//! in `D`, and nothing in the recipe ran `forjar apply --state-dir D`
//! (forjar-cookbook#41). A reconstruct task must depend, directly or
//! transitively, on a task that applies into the same state directory.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_yaml_ng::{Mapping, Value};

/// The value after `flag` in a whitespace-split command.
fn flag_value<'a>(cmd: &'a str, flag: &str) -> Option<&'a str> {
    let mut it = cmd.split_whitespace();
    it.by_ref().find(|w| *w == flag)?;
    it.next()
}

fn command(r: &Value) -> &str {
    r.get("command").and_then(Value::as_str).unwrap_or("")
}

/// Every resource `id` depends on, transitively.
fn ancestors<'a>(resources: &'a Mapping, id: &'a str) -> BTreeSet<&'a str> {
    let mut seen = BTreeSet::new();
    let mut todo = vec![id];
    while let Some(cur) = todo.pop() {
        let deps = resources
            .get(cur)
            .and_then(|r| r.get("depends_on"))
            .and_then(Value::as_sequence);
        for d in deps.into_iter().flatten().filter_map(Value::as_str) {
            if seen.insert(d) {
                todo.push(d);
            }
        }
    }
    seen
}

/// Reconstruct tasks with no earlier `forjar apply` into their state dir.
fn reconstruct_without_events(doc: &Value) -> Vec<String> {
    let Some(resources) = doc.get("resources").and_then(Value::as_mapping) else {
        return Vec::new();
    };
    let mut bad = Vec::new();
    for (id, r) in resources {
        let (Some(id), cmd) = (id.as_str(), command(r)) else {
            continue;
        };
        if !cmd.contains("forjar state-reconstruct") {
            continue;
        }
        let dir = flag_value(cmd, "--state-dir");
        let recorded = ancestors(resources, id).into_iter().any(|a| {
            let c = resources.get(a).map_or("", command);
            c.contains("forjar apply") && dir.is_some() && flag_value(c, "--state-dir") == dir
        });
        if !recorded {
            bad.push(format!("{id}: nothing applies into {}", dir.unwrap_or("?")));
        }
    }
    bad
}

#[test]
fn reconstruct_check_needs_an_apply_into_the_same_state_dir() -> Result<(), String> {
    let doc = |res: &str| -> Result<Value, String> {
        serde_yaml_ng::from_str(&format!("resources:\n{res}")).map_err(|e| e.to_string())
    };
    let rc = "  rc:\n    command: \"forjar state-reconstruct -m t --state-dir /s\"\n";
    let lone = doc(rc)?;
    assert_eq!(
        reconstruct_without_events(&lone),
        vec!["rc: nothing applies into /s".to_string()]
    );
    let other_dir = doc(&format!(
        "  ap:\n    command: \"forjar apply -f x --state-dir /other --yes\"\n{rc}    depends_on: [ap]\n"
    ))?;
    assert_eq!(reconstruct_without_events(&other_dir).len(), 1);
    let chained = doc(&format!(
        "  ap:\n    command: \"forjar apply -f x --state-dir /s --yes\"\n  mid:\n    depends_on: [ap]\n{rc}    depends_on: [mid]\n"
    ))?;
    assert_eq!(reconstruct_without_events(&chained), Vec::<String>::new());
    Ok(())
}

#[test]
fn every_reconstruct_task_replays_events_the_recipe_recorded() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    let mut bad = Vec::new();
    let mut reconstructs = 0;
    for e in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.extension().and_then(|x| x.to_str()) != Some("yaml") {
            continue;
        }
        let text = fs::read_to_string(&p).map_err(|e| e.to_string())?;
        if !text.contains("forjar state-reconstruct") {
            continue;
        }
        let doc: Value =
            serde_yaml_ng::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        reconstructs += 1;
        let file = p.file_name().unwrap_or_default().to_string_lossy();
        bad.extend(
            reconstruct_without_events(&doc)
                .into_iter()
                .map(|e| format!("{file}: {e}")),
        );
    }
    if reconstructs == 0 {
        return Err("no recipe runs forjar state-reconstruct; the check is vacuous".into());
    }
    bad.is_empty()
        .then_some(())
        .ok_or_else(|| format!("reconstruct with no recorded events:\n{}", bad.join("\n")))
}
