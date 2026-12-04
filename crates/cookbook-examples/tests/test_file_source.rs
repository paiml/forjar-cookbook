//! A `file` resource's `source:` is read on the machine running forjar, not on
//! the target (forjar hashes and uploads it from the controller). A `source:`
//! that names a path another resource in the same recipe creates on a target
//! can never exist on the controller, so the apply fails with "cannot read
//! source file". Measured in #53: recipe 02 `nginx-enable` (should be a
//! symlink) and recipe 90 `haproxy-cfg-standby` (should reuse the primary's
//! content).

#![allow(clippy::expect_used)]

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// `resource: source` for every `file` resource whose `source:` is a `path:`
/// that some resource of the same recipe manages.
fn target_path_sources(yaml: &str) -> Vec<String> {
    let doc: serde_yaml_ng::Value = serde_yaml_ng::from_str(yaml).expect("recipe parses as YAML");
    let Some(resources) = doc.get("resources").and_then(|r| r.as_mapping()) else {
        return Vec::new();
    };
    let managed: BTreeSet<&str> = resources
        .values()
        .filter_map(|r| r.get("path").and_then(|p| p.as_str()))
        .collect();
    resources
        .iter()
        .filter(|(_, r)| r.get("type").and_then(|t| t.as_str()) == Some("file"))
        .filter_map(|(name, r)| {
            let src = r.get("source").and_then(|s| s.as_str())?;
            managed
                .contains(src)
                .then(|| format!("{}: {src}", name.as_str().unwrap_or("?")))
        })
        .collect()
}

#[test]
fn planted_target_path_source_is_flagged() {
    let planted = "resources:\n  site:\n    type: file\n    path: /etc/a\n    content: x\n  \
                   link:\n    type: file\n    path: /etc/b\n    source: /etc/a\n";
    assert_eq!(
        target_path_sources(planted),
        vec!["link: /etc/a".to_string()]
    );
}

#[test]
fn symlink_and_controller_source_are_clean() {
    let clean = "resources:\n  site:\n    type: file\n    path: /etc/a\n    content: x\n  \
                 link:\n    type: file\n    state: symlink\n    path: /etc/b\n    target: /etc/a\n  \
                 up:\n    type: file\n    path: /etc/c\n    source: files/c.conf\n";
    assert_eq!(target_path_sources(clean), Vec::<String>::new());
}

#[test]
fn no_recipe_sources_a_target_managed_path() {
    let dir = root().join("recipes");
    let mut bad = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("recipes dir") {
        let p = entry.expect("dir entry").path();
        if p.extension().and_then(|e| e.to_str()) != Some("yaml") {
            continue;
        }
        let text = std::fs::read_to_string(&p).expect("readable recipe");
        for hit in target_path_sources(&text) {
            bad.push(format!(
                "{}: {hit}",
                p.file_name().and_then(|n| n.to_str()).unwrap_or("?")
            ));
        }
    }
    assert!(
        bad.is_empty(),
        "file source names a path managed on the target: {bad:?}"
    );
}
