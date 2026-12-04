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

/// Shell words that can precede a command in a segment without being it.
const WRAPPERS: [&str; 17] = [
    "if", "then", "else", "elif", "do", "while", "until", "!", "time", "exec", "sudo", "env",
    "command", "nohup", "xargs", "{", "nice",
];

/// The argv after `forjar` when `seg` runs forjar: leading wrappers
/// (`if`, `then`, `sudo`, `timeout N`, `NAME=value`, ...) and an opening
/// `(` or backtick are skipped (`forjar_calls` already split at every `$(`);
/// forjar is matched by basename. Options of a wrapper (`sudo -u x`) are not
/// skipped. The argv stops
/// at a redirection, a closing `)` or a backtick.
fn forjar_argv(seg: &str) -> Option<Vec<String>> {
    let words: Vec<&str> = seg.split_whitespace().collect();
    let start = wrapper_len(&words);
    let first = words.get(start)?.trim_start_matches(['(', '`']);
    let base = first.rsplit('/').next().unwrap_or(first);
    (base == "forjar").then(|| argv_until_stop(&words[start + 1..]))
}

/// How many leading words are wrappers rather than the command itself.
fn wrapper_len(words: &[&str]) -> usize {
    let mut i = 0;
    while let Some(w) = words.get(i) {
        i += match *w {
            "timeout" => 1 + timeout_args_len(&words[i + 1..]),
            w if WRAPPERS.contains(&w) || w == "(" => 1,
            w if w.contains('=') && !w.contains("$(") && !w.starts_with('-') => 1,
            _ => return i,
        };
    }
    i
}

/// Words `timeout` takes before its command: options (`-s KILL`, `-k 5`,
/// `--preserve-status`, `--signal=TERM`) and then the duration.
fn timeout_args_len(words: &[&str]) -> usize {
    let mut i = 0;
    while let Some(w) = words.get(i).filter(|w| w.starts_with('-')) {
        i += if ["-s", "-k", "--signal", "--kill-after"].contains(w) {
            2
        } else {
            1
        };
    }
    i + 1
}

/// Words up to a redirection, a backtick or a closing `)` (kept, unwrapped).
fn argv_until_stop(words: &[&str]) -> Vec<String> {
    let mut argv = Vec::new();
    for w in words {
        if w.contains(['>', '<', '`']) || w.starts_with(')') {
            break;
        }
        argv.push(w.trim_end_matches(')').to_string());
        if w.ends_with(')') {
            break;
        }
    }
    argv
}

/// `(resource, argv after "forjar")` for every forjar call anywhere in a task
/// `command` or `completion_check`, chains, fallbacks and `$(...)` anywhere in
/// a segment included. A fallback after `||` hides a call forjar rejects: the
/// recipe still converges, but only on the simulated branch (recipe 98:
/// `forjar recipe sign`, `forjar registry publish`). The existing parse test
/// skips chains.
fn forjar_calls(doc: &Value) -> Vec<(String, Vec<String>)> {
    let Some(res) = doc.get("resources").and_then(Value::as_mapping) else {
        return Vec::new();
    };
    let params = doc.get("params").cloned().unwrap_or(Value::Null);
    let mut out = Vec::new();
    for (k, r) in res {
        let (Some(name), Some("task")) = (k.as_str(), r.get("type").and_then(Value::as_str)) else {
            continue;
        };
        for field in ["command", "completion_check"] {
            let Some(cmd) = r.get(field).and_then(Value::as_str) else {
                continue;
            };
            let cmd = substitute(&cmd.replace("\\\n", " ").replace("$(", "\n"), &params);
            let calls = cmd.split(['\n', '|', ';', '&']).filter_map(forjar_argv);
            out.extend(calls.map(|argv| (name.to_string(), argv)));
        }
    }
    out
}

#[test]
fn forjar_call_extraction_sees_chains_and_wrappers() -> Result<(), String> {
    let doc: Value = serde_yaml_ng::from_str(
        "params:\n  d: /r\nresources:\n  a:\n    type: task\n    command: |\n      forjar recipe sign -f {{params.d}}/x 2>/dev/null || \\\n        b3sum x > y\n      echo forjar done && forjar digest --verify x\n      V=$(forjar lock bogus -f x)\n      W=$( forjar status -f x)\n      sudo env A=1 forjar show -f x\n      { forjar graph -f x; }\n      /usr/local/bin/forjar lint -f x\n      echo got $(forjar tree -f x)\n      timeout 5 forjar drift -f x\n      timeout -s KILL -k 2 5 forjar plan -f x\n      if forjar validate -f x; then echo ok; fi\n    completion_check: \"forjar digest --verify y\"\n  b:\n    type: file\n    command: \"forjar nope\"\n",
    )
    .map_err(|e| e.to_string())?;
    let got = forjar_calls(&doc);
    let want: Vec<(String, Vec<String>)> = [
        vec!["recipe", "sign", "-f", "/r/x"],
        vec!["digest", "--verify", "x"],
        vec!["lock", "bogus", "-f", "x"],
        vec!["status", "-f", "x"],
        vec!["show", "-f", "x"],
        vec!["graph", "-f", "x"],
        vec!["lint", "-f", "x"],
        vec!["tree", "-f", "x"],
        vec!["drift", "-f", "x"],
        vec!["plan", "-f", "x"],
        vec!["validate", "-f", "x"],
        vec!["digest", "--verify", "y"],
    ]
    .into_iter()
    .map(|v| ("a".to_string(), v.into_iter().map(String::from).collect()))
    .collect();
    if got == want {
        Ok(())
    } else {
        Err(format!("got {got:#?}"))
    }
}

#[test]
#[ignore = "needs the forjar binary: run by the validate-recipes CI job"]
fn every_recipe_forjar_call_parses_chains_included() -> Result<(), String> {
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
        for (name, argv) in forjar_calls(&doc) {
            checked += 1;
            let out = Command::new("forjar")
                .args(&argv)
                .arg("--help")
                .output()
                .map_err(|e| format!("forjar not runnable (CI installs it): {e}"))?;
            if !out.status.success() {
                let err = String::from_utf8_lossy(&out.stderr);
                let first = err.lines().find(|l| l.contains("error")).unwrap_or("");
                bad.push(format!(
                    "{}: {name}: forjar {} : {first}",
                    p.display(),
                    argv.join(" ")
                ));
            }
        }
    }
    if checked < 30 {
        return Err(format!("checked only {checked} forjar calls"));
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!("{} forjar calls do not parse: {bad:#?}", bad.len()))
    }
}

/// The key files a task's forjar calls read: the `P` of `--key file:P`.
/// forjar 1.34 refuses a missing or empty key file, so each one must be
/// written by a resource the task depends on.
fn key_files(argv: &[String]) -> Vec<String> {
    argv.windows(2)
        .filter(|w| w[0] == "--key")
        .filter_map(|w| w[1].strip_prefix("file:").map(str::to_string))
        .collect()
}

/// Every resource the named one depends on, directly or not.
fn dep_closure<'a>(res: &'a serde_yaml_ng::Mapping, name: &str) -> Vec<&'a Value> {
    let mut seen: Vec<String> = Vec::new();
    let mut todo = vec![name.to_string()];
    while let Some(n) = todo.pop() {
        let deps = res.get(n.as_str()).and_then(|r| r.get("depends_on"));
        for d in deps.and_then(Value::as_sequence).into_iter().flatten() {
            if let Some(d) = d.as_str().filter(|d| !seen.iter().any(|s| s == d)) {
                seen.push(d.to_string());
                todo.push(d.to_string());
            }
        }
    }
    seen.iter().filter_map(|s| res.get(s.as_str())).collect()
}

/// Whether a resource writes `path` (params substituted): its `path`, or one
/// of its `output_artifacts`.
fn writes(r: &Value, path: &str, params: &Value) -> bool {
    let is = |v: &Value| v.as_str().map(|s| substitute(s, params)).as_deref() == Some(path);
    let outs = r.get("output_artifacts").and_then(Value::as_sequence);
    r.get("path").is_some_and(is) || outs.into_iter().flatten().any(is)
}

/// Missing key files in one recipe, as `resource: path`.
fn unwritten_key_files(doc: &Value) -> Vec<String> {
    let Some(res) = doc.get("resources").and_then(Value::as_mapping) else {
        return Vec::new();
    };
    let params = doc.get("params").cloned().unwrap_or(Value::Null);
    let mut bad = Vec::new();
    for (name, argv) in forjar_calls(doc) {
        let deps = dep_closure(res, &name);
        for key in key_files(&argv) {
            let key = substitute(&key, &params);
            if !deps.iter().any(|r| writes(r, &key, &params)) {
                bad.push(format!("{name}: {key}"));
            }
        }
    }
    bad
}

#[test]
fn key_file_check_needs_a_writer_upstream() -> Result<(), String> {
    let doc: Value = serde_yaml_ng::from_str(
        "resources:\n  k:\n    type: task\n    command: make-key\n    output_artifacts: [/k]\n  \
         a:\n    type: task\n    command: forjar lock-sign --key file:/k\n    depends_on: [k]\n  \
         b:\n    type: task\n    command: forjar lock-sign --key file:/k\n  \
         c:\n    type: task\n    command: forjar lock-verify-sig --key env:K\n",
    )
    .map_err(|e| e.to_string())?;
    let got = unwritten_key_files(&doc);
    (got == ["b: /k"])
        .then_some(())
        .ok_or_else(|| format!("got {got:?}"))
}

#[test]
fn every_recipe_key_file_is_written_upstream() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    let mut bad = Vec::new();
    for e in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.extension().and_then(|x| x.to_str()) != Some("yaml") {
            continue;
        }
        let text = fs::read_to_string(&p).map_err(|e| e.to_string())?;
        let doc: Value =
            serde_yaml_ng::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        let file = p.file_name().unwrap_or_default().to_string_lossy();
        bad.extend(
            unwritten_key_files(&doc)
                .into_iter()
                .map(|b| format!("{file}: {b}")),
        );
    }
    bad.is_empty()
        .then_some(())
        .ok_or_else(|| format!("key files no upstream resource writes:\n{}", bad.join("\n")))
}

/// Tasks that declare no evidence of having run: no `completion_check`, no
/// `output_artifacts`, not a `task_mode: service`. forjar verifies every apply
/// against the host and reports such a task `task=pending` (check exit 1), so
/// the recipe fails Qualify with "NOT CONVERGED" even though the command exited
/// 0 (paiml/forjar `src/resources/task/check.rs`, "Absence of evidence is not
/// convergence"). `phony: true` is not counted: the pinned forjar 1.34.2 does
/// not honour it, and from 1.34.3 a plain apply skips a phony task entirely,
/// so Qualify would pass without running it.
fn tasks_without_evidence(doc: &Value) -> Vec<String> {
    let Some(res) = doc.get("resources").and_then(Value::as_mapping) else {
        return Vec::new();
    };
    let has = |r: &Value, k: &str| match r.get(k) {
        Some(Value::String(s)) => !s.trim().is_empty(),
        Some(Value::Sequence(v)) => !v.is_empty(),
        _ => false,
    };
    res.iter()
        .filter(|(_, r)| r.get("type").and_then(Value::as_str) == Some("task"))
        .filter(|(_, r)| {
            !has(r, "completion_check")
                && !has(r, "output_artifacts")
                && r.get("task_mode").and_then(Value::as_str) != Some("service")
        })
        .filter_map(|(k, _)| k.as_str().map(str::to_string))
        .collect()
}

#[test]
fn task_evidence_check_flags_only_evidence_free_tasks() -> Result<(), String> {
    let doc: Value = serde_yaml_ng::from_str(
        "resources:\n  a:\n    type: task\n    command: x\n    completion_check: x\n  \
         b:\n    type: task\n    command: x\n    output_artifacts: [/o]\n  \
         c:\n    type: task\n    command: x\n    task_mode: service\n  \
         d:\n    type: task\n    command: x\n  \
         e:\n    type: task\n    command: x\n    completion_check: ' '\n    output_artifacts: []\n  \
         f:\n    type: task\n    command: x\n    phony: true\n  \
         g:\n    type: file\n    path: /g\n",
    )
    .map_err(|e| e.to_string())?;
    let got = tasks_without_evidence(&doc);
    (got == ["d", "e", "f"])
        .then_some(())
        .ok_or_else(|| format!("got {got:?}"))
}

#[test]
fn every_recipe_task_declares_evidence() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    let mut bad = Vec::new();
    for e in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.extension().and_then(|x| x.to_str()) != Some("yaml") {
            continue;
        }
        let text = fs::read_to_string(&p).map_err(|e| e.to_string())?;
        let doc: Value =
            serde_yaml_ng::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        let file = p.file_name().unwrap_or_default().to_string_lossy();
        bad.extend(
            tasks_without_evidence(&doc)
                .into_iter()
                .map(|t| format!("{file}: {t}")),
        );
    }
    bad.sort();
    bad.is_empty().then_some(()).ok_or_else(|| {
        format!(
            "{} task(s) declare no completion_check or output_artifacts:\n{}",
            bad.len(),
            bad.join("\n")
        )
    })
}
/// The input paths of a forjar argv (after the subcommand): its positional
/// arguments and `-f` values, skipping other flags and the value of
/// `-o`/`--output`.
fn input_paths(args: &[String]) -> Vec<&String> {
    let mut skip = false;
    args.iter()
        .filter(|a| {
            let after_output = std::mem::replace(&mut skip, *a == "-o" || *a == "--output");
            !after_output && !a.starts_with('-')
        })
        .collect()
}

/// The forjar calls in `doc` that `keep` selects, each with the recipe's own
/// `content` for its input files (the file resources whose `path` is an
/// input).
fn embedded_inputs(
    doc: &Value,
    keep: impl Fn(&[String]) -> bool,
) -> Vec<(String, Vec<(String, String)>)> {
    let params = doc.get("params").cloned().unwrap_or(Value::Null);
    let Some(res) = doc.get("resources").and_then(Value::as_mapping) else {
        return Vec::new();
    };
    let content_at = |path: &str| {
        res.values().find_map(|r| {
            let p = substitute(r.get("path")?.as_str()?, &params);
            (p == path).then(|| r.get("content")?.as_str().map(str::to_string))?
        })
    };
    forjar_calls(doc)
        .into_iter()
        .filter(|(_, argv)| keep(argv))
        .map(|(name, argv)| {
            let inputs = input_paths(&argv[1..])
                .into_iter()
                .filter_map(|a| content_at(a).map(|c| (a.clone(), c)))
                .collect();
            (name, inputs)
        })
        .collect()
}

/// The `forjar config-merge A B` calls a recipe makes without
/// `--allow-collisions`, each with the recipe's own `content` for A and B.
/// forjar refuses a merge whose inputs define the same machine or resource,
/// so a recipe that merges such files fails at apply (recipe 83, Qualify at
/// 77dfa3b).
fn config_merges(doc: &Value) -> Vec<(String, Vec<(String, String)>)> {
    embedded_inputs(doc, |argv| {
        argv.first().map(String::as_str) == Some("config-merge")
            && !argv.iter().any(|a| a == "--allow-collisions")
    })
}

/// The `forjar prove -f C` calls a recipe makes, each with the recipe's own
/// `content` for C. `forjar prove` exits 1 when any proof obligation is not
/// met, so a recipe that proves a config forjar cannot prove fails at apply
/// (recipe 79 `convergence-proof`, Qualify at 77dfa3b: I9 input-purity,
/// "unpinned package version").
fn proves(doc: &Value) -> Vec<(String, Vec<(String, String)>)> {
    embedded_inputs(doc, |argv| {
        argv.first().map(String::as_str) == Some("prove")
    })
}

#[test]
fn config_merge_extraction_pairs_inputs_with_content() -> Result<(), String> {
    let doc: Value = serde_yaml_ng::from_str(
        "params:\n  a: /a.yaml\nresources:\n  fa:\n    type: file\n    path: '{{params.a}}'\n    content: A\n  \
         fb:\n    type: file\n    path: /b.yaml\n    content: B\n  \
         m:\n    type: task\n    command: forjar config-merge {{params.a}} /b.yaml -o /out.yaml\n  \
         n:\n    type: task\n    command: forjar config-merge /a.yaml /b.yaml --allow-collisions\n",
    )
    .map_err(|e| e.to_string())?;
    let got = config_merges(&doc);
    let want = vec![(
        "m".to_string(),
        vec![
            ("/a.yaml".to_string(), "A".to_string()),
            ("/b.yaml".to_string(), "B".to_string()),
        ],
    )];
    (got == want)
        .then_some(())
        .ok_or_else(|| format!("got {got:?}"))
}

/// Run `forjar config-merge` on `inputs` (written under `case`): the error
/// text if forjar refuses the merge, `None` if it merges.
fn merge_refusal(case: &Path, inputs: &[(String, String)]) -> Result<Option<String>, String> {
    fs::create_dir_all(case).map_err(|e| e.to_string())?;
    let mut args = vec!["config-merge".to_string()];
    for (i, (_, content)) in inputs.iter().enumerate() {
        let f = case.join(format!("in{i}.yaml"));
        fs::write(&f, content).map_err(|e| e.to_string())?;
        args.push(f.to_string_lossy().into_owned());
    }
    args.extend([
        "-o".into(),
        case.join("out.yaml").to_string_lossy().into_owned(),
    ]);
    let out = Command::new("forjar")
        .args(&args)
        .output()
        .map_err(|e| format!("forjar not runnable (CI installs it): {e}"))?;
    Ok((!out.status.success()).then(|| String::from_utf8_lossy(&out.stderr).trim().to_string()))
}

#[test]
#[ignore = "needs the forjar binary: run by the validate-recipes CI job"]
fn every_recipe_config_merge_inputs_merge() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    let tmp = std::env::temp_dir().join(format!("cookbook-config-merge-{}", std::process::id()));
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
        let file = p.file_name().unwrap_or_default().to_string_lossy();
        for (name, inputs) in config_merges(&doc) {
            if inputs.len() < 2 {
                continue;
            }
            checked += 1;
            let case = tmp.join(format!("{file}-{name}"));
            if let Some(err) = merge_refusal(&case, &inputs)? {
                bad.push(format!("{file}: {name}: {err}"));
            }
        }
    }
    let _ = fs::remove_dir_all(&tmp);
    if checked == 0 {
        return Err("no config-merge call found (recipe 83 has one)".into());
    }
    bad.is_empty().then_some(()).ok_or_else(|| {
        format!(
            "config-merge inputs that forjar refuses:\n{}",
            bad.join("\n")
        )
    })
}

#[test]
fn prove_extraction_pairs_the_config_with_content() -> Result<(), String> {
    let doc: Value = serde_yaml_ng::from_str(
        "params:\n  c: /c.yaml\nresources:\n  fc:\n    type: file\n    path: '{{params.c}}'\n    content: C\n  \
         p:\n    type: task\n    command: forjar prove -f {{params.c}}\n    completion_check: forjar prove -f /other.yaml\n  \
         m:\n    type: task\n    command: forjar lineage -f {{params.c}}\n",
    )
    .map_err(|e| e.to_string())?;
    let got = proves(&doc);
    let want = vec![
        (
            "p".to_string(),
            vec![("/c.yaml".to_string(), "C".to_string())],
        ),
        ("p".to_string(), vec![]),
    ];
    (got == want)
        .then_some(())
        .ok_or_else(|| format!("got {got:?}"))
}

/// Run `forjar prove -f` on `content` (written under `case`): its output if
/// forjar cannot prove it, `None` if every obligation passes.
fn prove_refusal(case: &Path, content: &str) -> Result<Option<String>, String> {
    fs::create_dir_all(case).map_err(|e| e.to_string())?;
    let f = case.join("config.yaml");
    fs::write(&f, content).map_err(|e| e.to_string())?;
    let out = Command::new("forjar")
        .args(["prove", "-f"])
        .arg(&f)
        .output()
        .map_err(|e| format!("forjar not runnable (CI installs it): {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let fails: Vec<&str> = text.lines().filter(|l| l.starts_with("[FAIL]")).collect();
    Ok((!out.status.success()).then(|| fails.join("; ")))
}

#[test]
#[ignore = "needs the forjar binary: run by the validate-recipes CI job"]
fn every_recipe_proved_config_proves() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    let tmp = std::env::temp_dir().join(format!("cookbook-prove-{}", std::process::id()));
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
        let file = p.file_name().unwrap_or_default().to_string_lossy();
        for (name, inputs) in proves(&doc) {
            for (i, (_, content)) in inputs.iter().enumerate() {
                checked += 1;
                let case = tmp.join(format!("{file}-{name}-{i}"));
                if let Some(err) = prove_refusal(&case, content)? {
                    bad.push(format!("{file}: {name}: {err}"));
                }
            }
        }
    }
    let _ = fs::remove_dir_all(&tmp);
    if checked == 0 {
        return Err("no forjar prove call found (recipe 79 has one)".into());
    }
    bad.is_empty()
        .then_some(())
        .ok_or_else(|| format!("configs forjar cannot prove:\n{}", bad.join("\n")))
}

/// `(task, check, [(path, content)])` for each task whose `completion_check`
/// pipes forjar into grep and reads a file this recipe writes with `content`.
/// Running the check on that content shows whether the grep can ever match
/// (forjar-cookbook#41: recipe 80 grepped `est_seconds`, which forjar
/// `cost-estimate` never prints; it prints `total_seconds`).
/// `(task, check, [(path, content)])`: see [`grep_checks`].
type GrepCheck = (String, String, Vec<(String, String)>);

fn grep_checks(doc: &Value) -> Vec<GrepCheck> {
    let params = doc.get("params").cloned().unwrap_or(Value::Null);
    let Some(res) = doc.get("resources").and_then(Value::as_mapping) else {
        return Vec::new();
    };
    let files: Vec<(String, String)> = res
        .values()
        .filter(|r| r.get("type").and_then(Value::as_str) == Some("file"))
        .filter_map(|r| {
            let path = r.get("path").and_then(Value::as_str)?;
            let content = r.get("content").and_then(Value::as_str)?;
            Some((substitute(path, &params), content.to_string()))
        })
        .collect();
    let mut out = Vec::new();
    for (name, r) in res {
        if r.get("type").and_then(Value::as_str) != Some("task") {
            continue;
        }
        let Some(check) = r.get("completion_check").and_then(Value::as_str) else {
            continue;
        };
        let check = substitute(check, &params);
        if !check.starts_with("forjar ") || !check.contains("| grep") {
            continue;
        }
        let reads: Vec<(String, String)> = files
            .iter()
            .filter(|(p, _)| check.contains(p.as_str()))
            .cloned()
            .collect();
        if !reads.is_empty() {
            out.push((name.as_str().unwrap_or("?").to_string(), check, reads));
        }
    }
    out
}

#[test]
fn grep_check_extraction_pairs_the_check_with_the_file_it_reads() -> Result<(), String> {
    let doc: Value = serde_yaml_ng::from_str(
        "params:\n  c: /c.yaml\nresources:\n  fc:\n    type: file\n    path: '{{params.c}}'\n    content: C\n  \
         g:\n    type: task\n    command: forjar cost-estimate -f {{params.c}} --json\n    \
         completion_check: \"forjar cost-estimate -f {{params.c}} --json | grep -q 'k'\"\n  \
         plain:\n    type: task\n    command: x\n    completion_check: forjar validate -f {{params.c}}\n  \
         elsewhere:\n    type: task\n    command: x\n    completion_check: \"forjar drift-predict --json | grep -q 'k'\"\n",
    )
    .map_err(|e| e.to_string())?;
    let got = grep_checks(&doc);
    let want = vec![(
        "g".to_string(),
        "forjar cost-estimate -f /c.yaml --json | grep -q 'k'".to_string(),
        vec![("/c.yaml".to_string(), "C".to_string())],
    )];
    (got == want)
        .then_some(())
        .ok_or_else(|| format!("got {got:?}"))
}

#[test]
#[ignore = "needs the forjar binary: run by the validate-recipes CI job"]
fn every_forjar_grep_check_matches_the_recipes_own_config() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    let tmp = std::env::temp_dir().join(format!("cookbook-grep-check-{}", std::process::id()));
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
        let file = p.file_name().unwrap_or_default().to_string_lossy();
        for (name, check, reads) in grep_checks(&doc) {
            checked += 1;
            let case = tmp.join(format!("{file}-{name}"));
            fs::create_dir_all(&case).map_err(|e| e.to_string())?;
            let mut run = check.clone();
            for (i, (path, content)) in reads.iter().enumerate() {
                let f = case.join(format!("in{i}.yaml"));
                fs::write(&f, content).map_err(|e| e.to_string())?;
                run = run.replace(path.as_str(), &f.to_string_lossy());
            }
            let st = Command::new("sh")
                .args(["-c", &run])
                .status()
                .map_err(|e| format!("sh: {e}"))?;
            if !st.success() {
                bad.push(format!("{file}: {name}: {check}"));
            }
        }
    }
    let _ = fs::remove_dir_all(&tmp);
    if checked == 0 {
        return Err("no forjar | grep completion check found (recipe 80 has one)".into());
    }
    bad.is_empty().then_some(()).ok_or_else(|| {
        format!(
            "completion checks that never match the recipe's own config:\n{}",
            bad.join("\n")
        )
    })
}
