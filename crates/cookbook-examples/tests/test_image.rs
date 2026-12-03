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

#[test]
fn dockerfile_pins_in_target_tools() {
    // Recipes run `forjar` and `b3sum` inside the target (#49). Each must be
    // pinned by version and sha256 and checked before it is installed.
    let text = read(&root().join("docker/Dockerfile.test-target"));
    let lines: Vec<&str> = uncommented(&text).collect();
    for tool in ["FORJAR", "B3SUM"] {
        let sha = lines
            .iter()
            .find_map(|l| l.strip_prefix(&format!("ARG {tool}_SHA256=")))
            .expect("sha256 ARG");
        assert_eq!(sha.len(), 64, "{tool} sha256 length");
        assert!(
            sha.bytes().all(|b| b.is_ascii_hexdigit()),
            "{tool} sha256 hex"
        );
        assert!(
            lines
                .iter()
                .any(|l| l.starts_with(&format!("ARG {tool}_VERSION="))),
            "{tool} version ARG"
        );
    }
    let run = lines.join("\n");
    assert_eq!(
        run.matches("| sha256sum -c -").count(),
        2,
        "both downloads verified"
    );
    for bin in ["/usr/local/bin/forjar", "/usr/local/bin/b3sum"] {
        assert!(run.contains(bin), "installs {bin}");
    }
    assert!(
        run.contains("forjar --version && b3sum --version"),
        "build smoke-tests both"
    );
}
