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
const BUILD: &str = "docker build -t forjar-test-target -f docker/Dockerfile.test-target docker";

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

const PINS: [(&str, &str); 3] = [
    ("FORJAR_VERSION", "FORJAR_SHA256"),
    ("B3SUM_VERSION", "B3SUM_SHA256"),
    ("APR_VERSION", "APR_SHA256"),
];

#[test]
fn dockerfile_runs_the_install_script_with_pins() {
    let ins = instructions(&read(&root().join("docker/Dockerfile.test-target")));
    let at = |want: &str| ins.iter().position(|l| l == want);
    let copy = at("COPY install-tools.sh /tmp/install-tools.sh").expect("COPY of the script");
    let run = at("RUN sh /tmp/install-tools.sh && rm /tmp/install-tools.sh").expect("RUN of it");
    let from = at("FROM ubuntu:22.04").expect("FROM");
    assert!(
        from < copy && copy + 1 == run,
        "want FROM, then COPY directly followed by RUN"
    );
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

/// Scratch dir for one install-script case. A fake `curl` on PATH appends
/// its arguments to `curl.log` and serves `assets/<basename of the URL>`;
/// the fake binaries print `<bin> <version>`.
fn scratch(case: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("cookbook-install-{}-{case}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for sub in ["fakebin", "assets", "prefix", "stage", "tmp"] {
        std::fs::create_dir_all(dir.join(sub)).expect("scratch dir");
    }
    let curl = "#!/bin/sh\nd=$(dirname \"$0\")/..\necho \"$*\" >> \"$d/curl.log\"\nout=; url=\n\
                while [ $# -gt 0 ]; do case $1 in -o) out=$2; shift ;; http*) url=$1 ;; esac; shift; done\n\
                cp \"$d/assets/${url##*/}\" \"$out\"\n";
    write_exec(&dir.join("fakebin/curl"), curl);
    for bin in ["forjar", "b3sum", "apr"] {
        write_exec(
            &dir.join(format!("stage/{bin}")),
            &format!("#!/bin/sh\necho {bin} 1.0.0\n"),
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
    // The apr release tarball holds `apr-v<V>-<target>/apr`.
    let apr_dir = dir.join("stage/apr-v1.0.0-x86_64-unknown-linux-gnu-cpu");
    std::fs::create_dir_all(&apr_dir).expect("apr stage");
    std::fs::copy(dir.join("stage/apr"), apr_dir.join("apr")).expect("apr stage bin");
    let tar = Command::new("tar")
        .args([
            "-czf",
            "../assets/apr-v1.0.0-x86_64-unknown-linux-gnu-cpu.tar.gz",
            "apr-v1.0.0-x86_64-unknown-linux-gnu-cpu",
        ])
        .current_dir(dir.join("stage"))
        .status()
        .expect("tar runs");
    assert!(tar.success(), "apr fixture tarball");
    dir
}

fn write_exec(path: &Path, body: &str) {
    use std::os::unix::fs::PermissionsExt;
    // The ETXTBSY probe runs the script once; it must leave no trace (curl.log).
    let (shebang, rest) = body.split_once('\n').expect("script has a shebang line");
    let body = format!("{shebang}\n[ \"$1\" = __probe__ ] && exit 0\n{rest}");
    std::fs::write(path, body).expect("write");
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o755)).expect("chmod");
    wait_until_executable(path);
}

/// Block until `path` can be exec'd without ETXTBSY (GH-26): a sibling test's
/// forked child may still hold the write fd inherited from `write_exec`.
#[allow(clippy::panic)]
fn wait_until_executable(path: &Path) {
    const ETXTBSY: i32 = 26;
    for _ in 0..500 {
        match Command::new(path).arg("__probe__").status() {
            Err(e) if e.raw_os_error() == Some(ETXTBSY) => {
                std::thread::sleep(std::time::Duration::from_millis(2));
            }
            other => {
                other.expect("probe exec of test script");
                return;
            }
        }
    }
    panic!("{} stayed ETXTBSY for 1s", path.display());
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

/// What one run of docker/install-tools.sh did.
#[derive(Debug, PartialEq, Eq)]
struct Run {
    ok: bool,
    /// Installed binaries that are executable and report the pinned version.
    working: Vec<String>,
    /// Every file left in the prefix.
    files: usize,
    /// Every curl invocation, one line of arguments each.
    fetches: Vec<String>,
    /// Lines of the script's stdout (the smoke tests).
    stdout: Vec<String>,
}

fn install(dir: &Path, env: &[(&str, String)]) -> Run {
    let prefix = dir.join("prefix");
    let _ = std::fs::remove_dir_all(&prefix);
    let _ = std::fs::remove_file(dir.join("curl.log"));
    std::fs::create_dir_all(&prefix).expect("prefix");
    let path = format!(
        "{}:{}",
        dir.join("fakebin").display(),
        std::env::var("PATH").unwrap_or_default()
    );
    let out = Command::new("sh")
        .arg(root().join("docker/install-tools.sh"))
        .env_clear()
        .env("PATH", path)
        .env("TMPDIR", dir.join("tmp"))
        .env("PREFIX", &prefix)
        .envs(env.iter().map(|(k, v)| (*k, v.as_str())))
        .output()
        .expect("sh runs");
    let working = ["forjar", "b3sum", "apr"]
        .iter()
        .filter(|b| {
            Command::new(prefix.join(b))
                .arg("--version")
                .output()
                .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == format!("{b} 1.0.0"))
        })
        .map(ToString::to_string)
        .collect();
    let lines = |s: &[u8]| {
        String::from_utf8_lossy(s)
            .lines()
            .map(String::from)
            .collect::<Vec<_>>()
    };
    Run {
        ok: out.status.success(),
        working,
        files: std::fs::read_dir(&prefix).map_or(0, Iterator::count),
        fetches: std::fs::read(dir.join("curl.log"))
            .map(|b| lines(&b))
            .unwrap_or_default(),
        stdout: lines(&out.stdout),
    }
}

#[test]
fn install_script_refuses_any_unverified_download() {
    // Guards against ACCIDENTAL weakening of the install step (a dropped or
    // softened check, a floating pin, an extra fetch); review guards intent.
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
        ("APR_VERSION", "1.0.0".to_string()),
        (
            "APR_SHA256",
            sha256(&dir.join("assets/apr-v1.0.0-x86_64-unknown-linux-gnu-cpu.tar.gz")),
        ),
    ];
    let ok = install(&dir, &good);
    assert_eq!(
        ok,
        Run {
            ok: true,
            working: vec!["forjar".into(), "b3sum".into(), "apr".into()],
            files: 3,
            fetches: vec![
                "-fsSL --retry 5 --retry-connrefused -o forjar.tgz https://github.com/paiml/forjar/releases/download/v1.0.0/forjar-1.0.0-x86_64-unknown-linux-musl.tar.gz".into(),
                "-fsSL --retry 5 --retry-connrefused -o b3sum https://github.com/BLAKE3-team/BLAKE3/releases/download/1.0.0/b3sum_linux_x64_bin".into(),
                "-fsSL --retry 5 --retry-connrefused -o apr.tgz https://github.com/paiml/aprender/releases/download/v1.0.0/apr-v1.0.0-x86_64-unknown-linux-gnu-cpu.tar.gz".into(),
            ],
            stdout: vec![
                "forjar.tgz: OK".into(),
                "b3sum: OK".into(),
                "apr.tgz: OK".into(),
                "forjar 1.0.0".into(),
                "b3sum 1.0.0".into(),
                "apr 1.0.0".into(),
            ],
        },
        "verified pins: exactly the three pinned https fetches, all installed and smoke-tested"
    );
    let wrong = "0".repeat(64);
    for i in 0..good.len() {
        for (how, value) in [
            ("wrong", Some(&wrong)),
            ("empty", Some(&String::new())),
            ("unset", None),
        ] {
            if how == "wrong" && i % 2 == 0 {
                continue; // a wrong version is a missing asset; covered by the fetch list
            }
            let mut env = good.to_vec();
            match value {
                Some(v) => env[i].1.clone_from(v),
                None => {
                    env.remove(i);
                }
            }
            let run = install(&dir, &env);
            assert!(
                !run.ok && run.files == 0,
                "{} {how}: must fail and install nothing: {run:?}",
                good[i].0
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A fetch in the image build retries before it fails: run 47364199662 lost a
/// whole qualify run to one apt exit 100 that a re-run did not repeat.
#[test]
fn image_build_fetches_retry() {
    let docker = root().join("docker");
    let ins = instructions(&read(&docker.join("Dockerfile.test-target")));
    let first_apt = ins.iter().position(|l| l.contains("apt-get"));
    let retries = ins.iter().position(|l| l.contains("Acquire::Retries"));
    if let Some(a) = first_apt {
        assert!(
            retries.is_some_and(|r| r < a),
            "Acquire::Retries must be set before the first apt-get in Dockerfile.test-target"
        );
    }
    let script = read(&docker.join("install-tools.sh"));
    for (name, text) in [
        ("Dockerfile.test-target", ins.join("\n")),
        ("install-tools.sh", script),
    ] {
        for line in text.lines().filter(|l| l.contains("curl ")) {
            for call in line
                .split("&&")
                .filter(|c| c.trim_start().starts_with("curl "))
            {
                assert!(
                    call.contains("--retry"),
                    "{name}: curl without --retry: {call}"
                );
            }
        }
    }
}

/// The image is `x86_64` only (`[arch=amd64]` docker apt source, `x86_64` musl
/// forjar, x64 b3sum), so the job must ask for an X64 runner by label. Runs
/// 47366772849 and 47364199662 landed on `aarch64` gx10 runners that carry
/// `clean-room`, and apt exited 100 at the docker-ce-cli layer.
#[test]
fn qualify_job_runs_on_x64_only() {
    let wf: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(&read(&root().join(".github/workflows/qualify-runner.yml")))
            .expect("workflow yaml");
    let labels: Vec<&str> = wf["jobs"]["qualify"]["runs-on"]
        .as_sequence()
        .expect("runs-on is a label list")
        .iter()
        .filter_map(serde_yaml_ng::Value::as_str)
        .collect();
    assert!(labels.contains(&"X64"), "runs-on lacks X64: {labels:?}");
    assert!(
        !labels.contains(&"ARM64"),
        "runs-on names ARM64: {labels:?}"
    );
}
