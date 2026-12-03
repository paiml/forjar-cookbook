//! `scripts/ci-gate.sh` emits the required `gate` status context. These tests
//! run the real script against the real `ci.yml` and against small fixtures,
//! and pin the exact messages the Python step it replaced printed (#32).

#![allow(clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

const JOBS: [&str; 6] = [
    "check",
    "test",
    "coverage",
    "validate-recipes",
    "score",
    "docs",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn needs(results: &[(&str, &str)]) -> String {
    let body: Vec<String> = results
        .iter()
        .map(|(job, result)| format!("\"{job}\":{{\"result\":\"{result}\"}}"))
        .collect();
    format!("{{{}}}", body.join(","))
}

fn all(result: &str) -> Vec<(&'static str, &str)> {
    JOBS.iter().map(|job| (*job, result)).collect()
}

/// Run the gate; returns (exit ok, stdout lines, stderr).
fn gate(needs_json: &str, workflow: Option<&Path>) -> (bool, Vec<String>, String) {
    let mut cmd = Command::new("bash");
    cmd.arg("scripts/ci-gate.sh")
        .current_dir(root())
        .env("NEEDS_JSON", needs_json);
    if let Some(wf) = workflow {
        cmd.arg(wf);
    }
    let out = cmd.output().expect("run scripts/ci-gate.sh");
    let stdout = String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(str::to_owned)
        .collect();
    (
        out.status.success(),
        stdout,
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn fixture(name: &str, text: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("ci-gate-{}-{name}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("fixture dir");
    let path = dir.join("ci.yml");
    std::fs::write(&path, text).expect("write fixture");
    path
}

#[test]
fn workflow_runs_the_script_and_no_python() {
    let text = std::fs::read_to_string(root().join(".github/workflows/ci.yml")).expect("ci.yml");
    assert!(
        !text.contains("python"),
        "ci.yml must not call python (#32)"
    );
    assert!(
        text.contains("run: ./scripts/ci-gate.sh"),
        "gate job must run the script"
    );
    assert!(
        text.contains("NEEDS_JSON: ${{ toJSON(needs) }}"),
        "gate must pass needs"
    );
}

#[test]
fn passes_only_when_every_job_succeeded() {
    let (ok, out, err) = gate(&needs(&all("success")), None);
    assert!(ok, "all-green must pass: {err}");
    assert_eq!(
        out.first().map(String::as_str),
        Some("ci.yml declares 6 job(s) besides gate; gate aggregates 6.")
    );
    assert_eq!(
        out.last().map(String::as_str),
        Some("OK: 6 of 6 CI job(s) succeeded.")
    );
    assert!(out.contains(&"  validate-recipes: success".to_owned()));

    for result in ["failure", "cancelled", "skipped"] {
        let mut jobs = all("success");
        jobs[1].1 = result;
        jobs[5].1 = result;
        let (ok, _, err) = gate(&needs(&jobs), None);
        assert!(!ok, "{result} must fail the gate");
        assert_eq!(
            err.trim(),
            "FAIL: 2 of 6 CI job(s) did not succeed: docs, test"
        );
    }

    // A JSON null result (or no result key at all) is not "success" either.
    let nulls = needs(&all("success"))
        .replace(
            "\"check\":{\"result\":\"success\"}",
            "\"check\":{\"result\":null}",
        )
        .replace("\"score\":{\"result\":\"success\"}", "\"score\":{}");
    let (ok, _, err) = gate(&nulls, None);
    assert!(!ok, "null and missing results must fail the gate");
    assert_eq!(
        err.trim(),
        "FAIL: 2 of 6 CI job(s) did not succeed: check, score"
    );
}

#[test]
fn fails_when_needs_and_jobs_disagree() {
    let missing: Vec<_> = all("success")
        .into_iter()
        .filter(|(j, _)| *j != "score" && *j != "docs")
        .collect();
    let (ok, _, err) = gate(&needs(&missing), None);
    assert!(!ok);
    assert_eq!(
        err.trim(),
        "FAIL: gate does not depend on 2 CI job(s): docs, score"
    );

    let mut extra = all("success");
    extra.push(("extra", "success"));
    let (ok, _, err) = gate(&needs(&extra), None);
    assert!(!ok);
    assert_eq!(
        err.trim(),
        "FAIL: gate depends on 1 job(s) not in ci.yml: extra"
    );

    let (ok, out, err) = gate("{}", None);
    assert!(!ok, "an empty needs must not pass");
    assert_eq!(
        out.first().map(String::as_str),
        Some("ci.yml declares 6 job(s) besides gate; gate aggregates 0.")
    );
    assert!(err.starts_with("FAIL: gate does not depend on 6 CI job(s): check, coverage, docs,"));
}

#[test]
fn fails_on_a_workflow_it_cannot_parse() {
    let none = fixture("nojobs", "name: x\njobs:\n  gate:\n    runs-on: x\n");
    let (ok, _, err) = gate(&needs(&all("success")), Some(&none));
    assert!(!ok);
    assert_eq!(
        err.trim(),
        format!("FAIL: parsed 0 jobs from {}", none.display())
    );

    let noblock = fixture("noblock", "name: x\n");
    let (ok, _, err) = gate(&needs(&all("success")), Some(&noblock));
    assert!(!ok);
    assert_eq!(
        err.trim(),
        format!(
            "FAIL: could not locate the jobs: block in {}",
            noblock.display()
        )
    );

    let (ok, _, err) = gate("", None);
    assert!(
        !ok && err.contains("NEEDS_JSON is required"),
        "unset needs must fail: {err}"
    );
}
