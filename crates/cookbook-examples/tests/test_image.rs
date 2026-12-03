//! Every recipe that runs in the local `forjar-test-target` image must be
//! able to get it: the cookbook ships the Dockerfile, `make test-image`
//! builds it, the qualify targets reach that build, and the runner workflow
//! builds it before qualifying. (Runner run 47054938488 failed 93/98 recipes
//! with "pull access denied for forjar-test-target".)
//!
//! Checks behaviour, not text: `make -n` shows what make would run, and the
//! workflow is parsed as YAML, so comments and disabled steps do not count.

#![allow(clippy::expect_used)]

use std::path::{Path, PathBuf};
use std::process::Command;

const IMAGE_LINE: &str = "image: forjar-test-target";
const BUILD: &str = "docker build -q -t forjar-test-target -f docker/Dockerfile.test-target docker";

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).expect("readable file")
}

/// Lines `make -n <args>` would run, from the repo root.
fn make_dry_run(args: &[&str]) -> Vec<String> {
    let out = Command::new("make")
        .args(["-n", "--no-print-directory"])
        .env_remove("MAKEFLAGS")
        .env_remove("MFLAGS")
        .env_remove("MAKELEVEL")
        .args(args)
        .current_dir(root())
        .output()
        .expect("make runs");
    assert!(
        out.status.success(),
        "make -n {args:?} failed: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout)
        .lines()
        .map(|l| l.trim().to_string())
        .collect()
}

fn uncommented(text: &str) -> impl Iterator<Item = &str> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
}

#[test]
fn recipes_and_configs_name_the_image_exactly() {
    let root = root();
    let mut users = 0;
    for dir in ["recipes", "configs"] {
        for f in cookbook_examples::collect_yaml_files(&root.join(dir)).expect("yaml files") {
            let text = read(&f);
            for line in uncommented(&text).filter(|l| l.starts_with("image: forjar-test-target")) {
                assert_eq!(line, IMAGE_LINE, "{}: unbuilt image tag", f.display());
                users += 1;
            }
        }
    }
    assert!(
        users > 0,
        "nothing names {IMAGE_LINE}; drop this test and the image"
    );
}

#[test]
fn dockerfile_starts_with_from() {
    let text = read(&root().join("docker/Dockerfile.test-target"));
    let first = uncommented(&text).next().expect("an instruction");
    assert!(first.starts_with("FROM "), "first instruction is {first:?}");
}

#[test]
fn make_targets_run_the_image_build() {
    assert_eq!(make_dry_run(&["test-image"]), vec![BUILD.to_string()]);

    let all = make_dry_run(&["qualify-all"]);
    let build = all
        .iter()
        .position(|l| l == BUILD)
        .expect("qualify-all builds");
    let run = all
        .iter()
        .position(|l| l.ends_with("scripts/qualify-all.sh"))
        .expect("qualify-all runs the script");
    assert!(
        build < run,
        "image must be built before qualify-all.sh: {all:?}"
    );

    let one = make_dry_run(&["qualify-recipe", "RECIPE=01"]);
    let build = one
        .iter()
        .position(|l| l == BUILD)
        .expect("qualify-recipe builds");
    let run = one
        .iter()
        .position(|l| l.contains("cookbook-runner -- qualify"))
        .expect("qualify-recipe runs the runner");
    assert!(
        build < run,
        "image must be built before qualifying: {one:?}"
    );
}

#[test]
fn workflow_builds_image_before_qualifying() {
    let wf: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&read(&root().join(".github/workflows/qualify-runner.yml")))
            .expect("workflow yaml");
    let steps = wf["jobs"]["qualify"]["steps"]
        .as_sequence()
        .expect("qualify steps");
    let build = steps
        .iter()
        .position(|s| s["run"].as_str().map(str::trim) == Some("make test-image"))
        .expect("a step runs make test-image");
    let step = &steps[build];
    assert!(
        step.get("if").is_none(),
        "build step must not be conditional"
    );
    assert!(
        step.get("continue-on-error").is_none(),
        "build step must fail the job"
    );
    let qualify = steps
        .iter()
        .position(|s| s["name"].as_str() == Some("Qualify recipes"))
        .expect("qualify step");
    assert!(build < qualify, "image must be built before qualifying");
}

/// Dockerfile instructions with `\`-continuations joined, comments dropped.
fn instructions(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    for line in text.lines().map(str::trim) {
        if line.starts_with('#') || (cur.is_empty() && line.is_empty()) {
            continue;
        }
        match line.strip_suffix('\\') {
            Some(head) => {
                cur.push_str(head.trim_end());
                cur.push(' ');
            }
            None => {
                cur.push_str(line);
                out.push(std::mem::take(&mut cur));
            }
        }
    }
    out
}

/// Every `ARG <name>=` value (quotes stripped), in file order.
fn args<'a>(ins: &'a [String], name: &str) -> Vec<&'a str> {
    let prefix = format!("ARG {name}=");
    ins.iter()
        .filter_map(|l| l.strip_prefix(prefix.as_str()))
        .map(|v| v.trim().trim_matches('"'))
        .collect()
}

/// Whether `cmd` uses `$VAR` or `${VAR}`.
fn uses(cmd: &str, var: &str) -> bool {
    cmd.contains(&format!("${{{var}}}")) || cmd.contains(&format!("${var}"))
}

/// Ordered pin facts for one tool across the `&&`-chained RUN commands.
fn pin_problems(ins: &[String], tool: &str, bin: &str) -> Vec<String> {
    let mut bad = Vec::new();
    let version = args(ins, &format!("{tool}_VERSION"));
    let sha = args(ins, &format!("{tool}_SHA256"));
    if version.len() != 1 || !version[0].starts_with(|c: char| c.is_ascii_digit()) {
        bad.push(format!(
            "{tool}: want one numeric version ARG, got {version:?}"
        ));
    }
    if sha.len() != 1 || sha[0].len() != 64 || !sha[0].bytes().all(|b| b.is_ascii_hexdigit()) {
        bad.push(format!("{tool}: want one 64-hex sha256 ARG, got {sha:?}"));
    }
    let cmds: Vec<&str> = ins
        .iter()
        .filter_map(|l| l.strip_prefix("RUN "))
        .flat_map(|r| r.split("&&").map(str::trim))
        .collect();
    let at = |f: &dyn Fn(&str) -> bool| cmds.iter().position(|c| f(c));
    let fetch = at(&|c| c.starts_with("curl ") && uses(c, &format!("{tool}_VERSION")));
    let check = at(&|c| uses(c, &format!("{tool}_SHA256")) && c.contains("| sha256sum "));
    let install = at(&|c| {
        c.starts_with("install ")
            && (c.ends_with(&format!("/usr/local/bin/{bin}"))
                || (c.ends_with("/usr/local/bin/") && c.contains(bin)))
    });
    let smoke = at(&|c| c.starts_with(&format!("{bin} --version")));
    let order = matches!(
        (fetch, check, install, smoke),
        (Some(f), Some(c), Some(i), Some(s)) if f + 1 == c && c < i && i < s
    );
    if !order {
        bad.push(format!(
            "{tool}: want download, then its sha256 check, install, smoke test \
             (command indices {fetch:?} {check:?} {install:?} {smoke:?})"
        ));
    }
    if let Some(c) = check.map(|i| cmds[i]) {
        let strict = (c.ends_with("sha256sum -c -") || c.ends_with("sha256sum --check -"))
            && !c.contains(';');
        if !strict {
            bad.push(format!("{tool}: check can be bypassed: {c:?}"));
        }
    }
    bad
}

fn all_pin_problems(ins: &[String]) -> Vec<String> {
    [("FORJAR", "forjar"), ("B3SUM", "b3sum")]
        .iter()
        .flat_map(|(tool, bin)| pin_problems(ins, tool, bin))
        .collect()
}

#[test]
fn dockerfile_pins_in_target_tools() {
    // Recipes run `forjar` and `b3sum` inside the target (#49). Each is pinned
    // to one numeric version and one sha256, and its download is checked
    // straight away, before it is installed and smoke-tested.
    let ins = instructions(&read(&root().join("docker/Dockerfile.test-target")));
    let bad = all_pin_problems(&ins);
    assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn pin_check_rejects_weakened_dockerfiles() {
    let good = read(&root().join("docker/Dockerfile.test-target"));
    let weakened = [
        (
            "sha256sum -c - && \\\n    tar",
            "sha256sum -c - || true && \\\n    tar",
        ),
        (
            "b3sum\" | sha256sum -c -",
            "b3sum\" | sha256sum -c --ignore-missing -",
        ),
        ("ARG FORJAR_VERSION=1.34.2", "ARG FORJAR_VERSION=latest"),
        ("RUN set -eu", "ARG B3SUM_SHA256=\nRUN set -eu"),
        ("&& b3sum --version", "; true"),
    ];
    for (from, to) in weakened {
        assert!(good.contains(from), "fixture anchor {from:?} moved");
        let ins = instructions(&good.replacen(from, to, 1));
        let bad = all_pin_problems(&ins);
        assert!(!bad.is_empty(), "missed: {from:?} -> {to:?}");
    }
    let valid = [
        (
            "sha256sum -c - && \\\n    install",
            "sha256sum --check - && install",
        ),
        ("ARG FORJAR_SHA256=acb", "ARG FORJAR_SHA256=\"acb"),
        ("98a2c\n", "98a2c\"\n"),
        ("-o forjar.tgz \"", "-o forjar.tgz \\\n        \""),
    ];
    let mut text = good;
    for (from, to) in valid {
        assert!(text.contains(from), "fixture anchor {from:?} moved");
        text = text.replacen(from, to, 1);
    }
    let ins = instructions(&text);
    let bad = all_pin_problems(&ins);
    assert!(bad.is_empty(), "valid edits rejected: {bad:#?}");
}
