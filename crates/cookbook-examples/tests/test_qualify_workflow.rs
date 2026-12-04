//! The Qualify on Runner workflow holds a clean-room runner for one run only.
//!
//! Without `timeout-minutes` a hung recipe holds the runner for GitHub's
//! default of 360 minutes. Without a concurrency group every push to master
//! starts another full run beside the older ones, which can no longer report
//! anything new. Completed runs took 5 to 25 minutes, measured over 15 runs
//! on 2026-12-04.

use std::fs;
use std::path::Path;

use serde_yaml_ng::Value;

fn workflow() -> Result<Value, String> {
    let p =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.github/workflows/qualify-runner.yml");
    let text = fs::read_to_string(&p).map_err(|e| format!("{}: {e}", p.display()))?;
    serde_yaml_ng::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))
}

/// Problems with the workflow's run limits; empty when it has none.
fn run_limit_problems(wf: &Value) -> Vec<String> {
    let mut bad = Vec::new();
    match wf
        .get("jobs")
        .and_then(|j| j.get("qualify"))
        .and_then(|q| q.get("timeout-minutes"))
        .and_then(Value::as_u64)
    {
        Some(t) if (30..=60).contains(&t) => {}
        Some(t) => bad.push(format!("jobs.qualify.timeout-minutes is {t}, want 30..=60")),
        None => bad.push("jobs.qualify.timeout-minutes is missing".into()),
    }
    let c = wf.get("concurrency");
    let group = c
        .and_then(|c| c.get("group"))
        .and_then(Value::as_str)
        .unwrap_or("");
    if !group.contains("github.ref") {
        bad.push(format!(
            "concurrency.group {group:?} does not key on github.ref"
        ));
    }
    if c.and_then(|c| c.get("cancel-in-progress"))
        .and_then(Value::as_bool)
        != Some(true)
    {
        bad.push("concurrency.cancel-in-progress is not true".into());
    }
    bad
}

#[test]
fn qualify_workflow_bounds_each_run() -> Result<(), String> {
    let bad = run_limit_problems(&workflow()?);
    bad.is_empty().then_some(()).ok_or_else(|| bad.join("\n"))
}

#[test]
fn run_limit_check_flags_each_missing_limit() -> Result<(), String> {
    let parse = |s: &str| serde_yaml_ng::from_str::<Value>(s).map_err(|e| e.to_string());
    assert_eq!(
        run_limit_problems(&parse("jobs:\n  qualify: {}\n")?).len(),
        3
    );
    assert_eq!(
        run_limit_problems(&parse(
            "concurrency:\n  group: q-${{ github.ref }}\n  cancel-in-progress: true\njobs:\n  qualify:\n    timeout-minutes: 360\n"
        )?),
        vec!["jobs.qualify.timeout-minutes is 360, want 30..=60".to_string()]
    );
    assert_eq!(
        run_limit_problems(&parse(
            "concurrency:\n  group: q-${{ github.ref }}\n  cancel-in-progress: true\njobs:\n  qualify:\n    timeout-minutes: 45\n"
        )?),
        Vec::<String>::new()
    );
    Ok(())
}
