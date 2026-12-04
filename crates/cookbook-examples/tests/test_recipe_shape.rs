//! Recipe shape guards that need no target: a `type: file` resource whose
//! `pre_apply` makes its own `path` a directory fails first apply, because the
//! file write then lands on a directory (forjar-cookbook#41, cause 8, recipe 77).
//! A directory is declared with `state: directory`, never made by a hook.

use std::fs;
use std::path::Path;

use serde_yaml_ng::Value;

fn str_of<'a>(r: &'a Value, key: &str) -> Option<&'a str> {
    r.get(key).and_then(Value::as_str)
}

/// The resources in `doc` that are files whose `pre_apply` runs `mkdir -p <path>`.
fn self_mkdir_files(doc: &Value) -> Vec<String> {
    let Some(res) = doc.get("resources").and_then(Value::as_mapping) else {
        return Vec::new();
    };
    res.iter()
        .filter_map(|(name, r)| {
            let path = str_of(r, "path")?;
            let hook = str_of(r, "pre_apply")?;
            let is_file = str_of(r, "type") == Some("file");
            let is_dir = str_of(r, "state") == Some("directory");
            let mkdirs_self = hook.split("&&").any(|c| {
                let w: Vec<&str> = c.split_whitespace().collect();
                w.first() == Some(&"mkdir") && w.last() == Some(&path)
            });
            (is_file && !is_dir && mkdirs_self).then(|| name.as_str().unwrap_or("?").to_string())
        })
        .collect()
}

#[test]
fn self_mkdir_detector_flags_the_bad_shape_only() -> Result<(), String> {
    let bad: Value = serde_yaml_ng::from_str(
        "resources:\n  d:\n    type: file\n    path: /x\n    content: \"\"\n    pre_apply: \"mkdir -p /x\"\n",
    )
    .map_err(|e| e.to_string())?;
    let good: Value = serde_yaml_ng::from_str(
        "resources:\n  d:\n    type: file\n    state: directory\n    path: /x\n  f:\n    type: file\n    path: /x/a\n    pre_apply: \"mkdir -p /x\"\n",
    )
    .map_err(|e| e.to_string())?;
    if self_mkdir_files(&bad) != vec!["d".to_string()] {
        return Err("bad shape not flagged".into());
    }
    if !self_mkdir_files(&good).is_empty() {
        return Err("good shape flagged".into());
    }
    Ok(())
}

#[test]
fn no_recipe_mkdirs_the_path_of_its_own_file_resource() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    let mut bad = Vec::new();
    let mut scanned = 0;
    for e in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.extension().and_then(|x| x.to_str()) != Some("yaml") {
            continue;
        }
        let text = fs::read_to_string(&p).map_err(|e| e.to_string())?;
        let doc: Value =
            serde_yaml_ng::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        scanned += 1;
        for name in self_mkdir_files(&doc) {
            bad.push(format!("{}: {name}", p.display()));
        }
    }
    if scanned < 90 {
        return Err(format!(
            "scanned only {scanned} recipes under {}",
            dir.display()
        ));
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!("declare these with state: directory: {bad:?}"))
    }
}

/// The package resources in `doc` that pin `version: latest`. forjar hands it to
/// apt as `pkg=latest` ("Version 'latest' was not found"), so an unpinned
/// package omits `version` (forjar-cookbook#41, cause 2, recipes 88-92).
fn latest_pinned_packages(doc: &Value) -> Vec<String> {
    let Some(res) = doc.get("resources").and_then(Value::as_mapping) else {
        return Vec::new();
    };
    res.iter()
        .filter(|(_, r)| str_of(r, "type") == Some("package"))
        .filter(|(_, r)| str_of(r, "version").map(str::trim) == Some("latest"))
        .filter_map(|(k, _)| k.as_str().map(String::from))
        .collect()
}

#[test]
fn latest_detector_flags_the_bad_shape_only() -> Result<(), String> {
    let doc: Value = serde_yaml_ng::from_str(
        "resources:\n  bad:\n    type: package\n    version: latest\n  ok:\n    type: package\n  pinned:\n    type: package\n    version: \"1.2\"\n  other:\n    type: file\n    version: latest\n",
    )
    .map_err(|e| e.to_string())?;
    let got = latest_pinned_packages(&doc);
    if got == ["bad"] {
        Ok(())
    } else {
        Err(format!("expected [bad], got {got:?}"))
    }
}

#[test]
fn no_recipe_pins_a_package_to_latest() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    let mut bad = Vec::new();
    let mut scanned = 0;
    for e in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.extension().and_then(|x| x.to_str()) != Some("yaml") {
            continue;
        }
        let text = fs::read_to_string(&p).map_err(|e| e.to_string())?;
        let doc: Value =
            serde_yaml_ng::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        scanned += 1;
        for name in latest_pinned_packages(&doc) {
            bad.push(format!("{}: {name}", p.display()));
        }
    }
    if scanned < 90 {
        return Err(format!(
            "scanned only {scanned} recipes under {}",
            dir.display()
        ));
    }
    if bad.is_empty() {
        Ok(())
    } else {
        Err(format!("omit version instead of latest: {bad:?}"))
    }
}
