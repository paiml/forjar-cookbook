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
