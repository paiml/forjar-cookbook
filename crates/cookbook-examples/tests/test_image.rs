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
        if let Some(head) = line.strip_suffix('\\') {
            cur.push_str(head.trim_end());
            cur.push(' ');
        } else {
            cur.push_str(line);
            out.push(std::mem::take(&mut cur));
        }
    }
    out
}

const PINS: [(&str, &str); 2] = [
    ("FORJAR_VERSION", "FORJAR_SHA256"),
    ("B3SUM_VERSION", "B3SUM_SHA256"),
];

#[test]
fn dockerfile_runs_the_install_script_with_pins() {
    let ins = instructions(&read(&root().join("docker/Dockerfile.test-target")));
    let at = |want: &str| ins.iter().position(|l| l == want);
    let copy = at("COPY install-tools.sh /tmp/install-tools.sh").expect("COPY of the script");
    let run = at("RUN sh /tmp/install-tools.sh && rm /tmp/install-tools.sh").expect("RUN of it");
    let from = at("FROM ubuntu:22.04").expect("FROM");
    assert!(from < copy && copy < run, "FROM, COPY, RUN out of order");
    for (version, sha) in PINS {
        // Exactly one definition each, between FROM and the RUN (in scope),
        // and no ENV that could shadow it.
        let defs = |name: &str| -> Vec<(usize, &str)> {
            ins.iter()
                .enumerate()
                .filter(|(_, l)| {
                    l.starts_with(&format!("ARG {name}"))
                        || (l.starts_with("ENV ") && l.contains(name))
                })
                .map(|(i, l)| (i, l.as_str()))
                .collect()
        };
        for (name, ok) in [
            (
                version,
                &(|v: &str| v.starts_with(|c: char| c.is_ascii_digit())) as &dyn Fn(&str) -> bool,
            ),
            (sha, &|v: &str| {
                v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())
            }),
        ] {
            let d = defs(name);
            let prefix = format!("ARG {name}=");
            let good = matches!(d.as_slice(), [(i, l)] if from < *i && *i < run
                && l.strip_prefix(prefix.as_str()).is_some_and(ok));
            assert!(
                good,
                "{name}: want one pinned ARG between FROM and RUN, got {d:?}"
            );
        }
    }
}

/// Scratch dir for one install-script case, with a fake `curl` on PATH that
/// serves `assets/<basename of url>`.
fn scratch(case: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cookbook-install-{}-{case}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for sub in ["fakebin", "assets", "prefix", "stage"] {
        std::fs::create_dir_all(dir.join(sub)).expect("scratch dir");
    }
    let curl = "#!/bin/sh\nwhile [ $# -gt 1 ]; do [ \"$1\" = -o ] && out=$2; shift; done\n\
                cp \"$(dirname \"$0\")/../assets/$(basename \"$1\")\" \"$out\"\n";
    write_exec(&dir.join("fakebin/curl"), curl);
    for bin in ["forjar", "b3sum"] {
        write_exec(
            &dir.join(format!("stage/{bin}")),
            &format!("#!/bin/sh\necho {bin} fake\n"),
        );
    }
    std::fs::copy(
        dir.join("stage/b3sum"),
        dir.join("assets/b3sum_linux_x64_bin"),
    )
    .expect("asset");
    let tar = Command::new("tar")
        .args([
            "-czf",
            "../assets/forjar-1.0.0-x86_64-unknown-linux-musl.tar.gz",
            "forjar",
        ])
        .current_dir(dir.join("stage"))
        .status()
        .expect("tar runs");
    assert!(tar.success(), "fixture tarball");
    dir
}

fn write_exec(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    std::fs::write(path, body).expect("write");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
}

fn sha256(path: &Path) -> String {
    let out = Command::new("sha256sum")
        .arg(path)
        .output()
        .expect("sha256sum runs");
    String::from_utf8_lossy(&out.stdout)
        .split_whitespace()
        .next()
        .unwrap_or_default()
        .to_string()
}

/// Run docker/install-tools.sh in `dir` with `env`; (success, installed bins).
fn install(dir: &Path, env: &[(&str, String)]) -> (bool, Vec<bool>) {
    let path = format!(
        "{}:{}",
        dir.join("fakebin").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = Command::new("sh")
        .arg(root().join("docker/install-tools.sh"))
        .env_clear()
        .env("PATH", path)
        .env("PREFIX", dir.join("prefix"))
        .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
        .output()
        .expect("sh runs");
    let have = ["forjar", "b3sum"]
        .map(|b| dir.join("prefix").join(b).exists())
        .to_vec();
    (out.status.success(), have)
}

#[test]
fn install_script_refuses_any_unverified_download() {
    let dir = scratch("verify");
    let good = [
        ("FORJAR_VERSION", "1.0.0".to_string()),
        (
            "FORJAR_SHA256",
            sha256(&dir.join("assets/forjar-1.0.0-x86_64-unknown-linux-musl.tar.gz")),
        ),
        ("B3SUM_VERSION", "1.0.0".to_string()),
        (
            "B3SUM_SHA256",
            sha256(&dir.join("assets/b3sum_linux_x64_bin")),
        ),
    ];
    let wrong = "0".repeat(64);
    for (i, case) in ["bad forjar sha", "bad b3sum sha", "missing pin"]
        .iter()
        .enumerate()
    {
        let mut env = good.to_vec();
        match i {
            0 => env[1].1.clone_from(&wrong),
            1 => env[3].1.clone_from(&wrong),
            _ => {
                env.remove(2);
            }
        }
        let _ = std::fs::remove_dir_all(dir.join("prefix"));
        std::fs::create_dir_all(dir.join("prefix")).expect("prefix");
        assert_eq!(
            install(&dir, &env),
            (false, vec![false, false]),
            "{case}: must fail, install nothing"
        );
    }
    assert_eq!(
        install(&dir, &good),
        (true, vec![true, true]),
        "verified pins install both"
    );
    let _ = std::fs::remove_dir_all(&dir);
}
