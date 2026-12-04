//! Every `forjar ...` task command in a recipe must parse under the installed
//! forjar. clap rejects an unknown flag or subcommand even when `--help` is
//! appended, and `--help` stops before the command runs or checks required
//! flags, so `forjar <args> --help` exiting 0 means the arguments parse
//! (forjar-cookbook#41, cause 5, recipes 81-85). Only commands that are one
//! forjar call are checked: a shell chain (`||`, `|`, `;`, `&&`, newline) has
//! a fallback by design (recipe 98) and is out of scope here.

use std::fs;
use std::path::Path;
use std::process::Command;

use serde_yaml_ng::Value;

/// Replace every `{{params.NAME}}` in `cmd` with the recipe's own value.
fn substitute(cmd: &str, params: &Value) -> String {
    let mut out = cmd.to_string();
    if let Some(map) = params.as_mapping() {
        for (k, v) in map {
            let (Some(k), Some(v)) = (k.as_str(), yaml_scalar(v)) else {
                continue;
            };
            out = out.replace(&format!("{{{{params.{k}}}}}"), &v);
        }
    }
    out
}

fn yaml_scalar(v: &Value) -> Option<String> {
    match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// `(resource, argv after "forjar")` for each task whose command runs forjar.
fn forjar_tasks(doc: &Value) -> Vec<(String, Vec<String>)> {
    let Some(res) = doc.get("resources").and_then(Value::as_mapping) else {
        return Vec::new();
    };
    let params = doc.get("params").cloned().unwrap_or(Value::Null);
    res.iter()
        .filter(|(_, r)| r.get("type").and_then(Value::as_str) == Some("task"))
        .filter_map(|(k, r)| {
            let cmd = r.get("command").and_then(Value::as_str)?;
            let cmd = cmd.trim();
            if ["\n", "|", ";", "&&"].iter().any(|op| cmd.contains(op)) {
                return None;
            }
            let rest = cmd.strip_prefix("forjar ")?;
            let argv = substitute(rest, &params)
                .split_whitespace()
                .map(String::from)
                .collect();
            Some((k.as_str()?.to_string(), argv))
        })
        .collect()
}

#[test]
fn forjar_task_extraction_substitutes_params() -> Result<(), String> {
    let doc: Value = serde_yaml_ng::from_str(
        "params:\n  dir: /s\n  n: 5\nresources:\n  a:\n    type: task\n    command: \"forjar plan --state-dir {{params.dir}} --limit {{params.n}}\"\n  b:\n    type: task\n    command: \"echo forjar\"\n  c:\n    type: file\n    command: \"forjar x\"\n  d:\n    type: task\n    command: \"forjar recipe sign || true\"\n",
    )
    .map_err(|e| e.to_string())?;
    let got = forjar_tasks(&doc);
    let want = vec![(
        "a".to_string(),
        ["plan", "--state-dir", "/s", "--limit", "5"]
            .map(String::from)
            .to_vec(),
    )];
    if got == want {
        Ok(())
    } else {
        Err(format!("got {got:?}"))
    }
}

#[test]
#[ignore = "needs the forjar binary: run by the validate-recipes CI job"]
fn every_recipe_forjar_command_parses() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    let mut bad = Vec::new();
    let mut checked = 0;
    for e in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.extension().and_then(|x| x.to_str()) != Some("yaml") {
            continue;
        }
        let text = fs::read_to_string(&p).map_err(|e| e.to_string())?;
        let doc: Value =
            serde_yaml_ng::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        for (name, argv) in forjar_tasks(&doc) {
            checked += 1;
            let out = Command::new("forjar")
                .args(&argv)
                .arg("--help")
                .output()
                .map_err(|e| format!("forjar not runnable (CI installs it): {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                let first = err.lines().find(|l| l.contains("error")).unwrap_or("");
                bad.push(format!("{}: {name}: {first}", p.display()));
            }
        }
    }
    if checked < 30 {
        return Err(format!("checked only {checked} forjar task commands"));
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!("{} commands do not parse: {bad:#?}", bad.len()))
    }
}

/// `(resource, subcommand)` for every `forjar <sub>` call anywhere in a task
/// command, chains and fallbacks included. A fallback after `||` hides a
/// subcommand forjar does not have: the recipe still converges, but only on
/// the simulated branch (recipe 98: `forjar recipe sign`, `forjar registry
/// publish`).
fn forjar_subcommands(doc: &Value) -> Vec<(String, String)> {
    let Some(res) = doc.get("resources").and_then(Value::as_mapping) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (k, r) in res {
        if r.get("type").and_then(Value::as_str) != Some("task") {
            continue;
        }
        let (Some(name), Some(cmd)) = (k.as_str(), r.get("command").and_then(Value::as_str)) else {
            continue;
        };
        for seg in cmd.split(['\n', '|', ';', '&']) {
            let mut words = seg.split_whitespace();
            if words.next() == Some("forjar") {
                if let Some(sub) = words.next().filter(|w| !w.starts_with('-')) {
                    out.push((name.to_string(), sub.to_string()));
                }
            }
        }
    }
    out
}

#[test]
fn forjar_subcommand_extraction_sees_chains() -> Result<(), String> {
    let doc: Value = serde_yaml_ng::from_str(
        "resources:\n  a:\n    type: task\n    command: |\n      forjar recipe sign -f x 2>/dev/null || \\\n        b3sum x > y\n      echo forjar done && forjar digest --verify x\n  b:\n    type: file\n    command: \"forjar nope\"\n  c:\n    type: task\n    command: \"forjar --version\"\n",
    )
    .map_err(|e| e.to_string())?;
    let got = forjar_subcommands(&doc);
    let want: Vec<(String, String)> = [("a", "recipe"), ("a", "digest")]
        .map(|(a, b)| (a.to_string(), b.to_string()))
        .to_vec();
    if got == want {
        Ok(())
    } else {
        Err(format!("got {got:?}"))
    }
}

#[test]
#[ignore = "needs the forjar binary: run by the validate-recipes CI job"]
fn every_recipe_forjar_subcommand_exists() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    let mut bad = Vec::new();
    let mut checked = 0;
    for e in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.extension().and_then(|x| x.to_str()) != Some("yaml") {
            continue;
        }
        let text = fs::read_to_string(&p).map_err(|e| e.to_string())?;
        let doc: Value =
            serde_yaml_ng::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        for (name, sub) in forjar_subcommands(&doc) {
            checked += 1;
            let out = Command::new("forjar")
                .args([sub.as_str(), "--help"])
                .output()
                .map_err(|e| format!("forjar not runnable (CI installs it): {e}"))?;
            if !out.status.success() {
                bad.push(format!("{}: {name}: forjar {sub}", p.display()));
            }
        }
    }
    if checked < 30 {
        return Err(format!("checked only {checked} forjar subcommands"));
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "{} unknown forjar subcommands: {bad:#?}",
            bad.len()
        ))
    }
}
