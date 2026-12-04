//! A recipe that owns a file by a user from its params must create that user.
//!
//! Qualify at b8d720b failed recipe 91 at `systemd-user-dir` with
//! `chown: invalid user: 'appuser'`: the owner came from `params.host_user`,
//! and nothing in the recipe created that user (forjar-cookbook#41). `root`
//! always exists; a recipe whose machines are all SSH hosts runs against a
//! real host whose users the recipe does not declare, so it is exempt.

use std::collections::BTreeSet;
use std::fs;
use std::path::Path;

use serde_yaml_ng::Value;

/// `params.<key>`'s value when `raw` is exactly `{{params.<key>}}`.
fn param_value<'a>(raw: &str, params: &'a Value) -> Option<&'a str> {
    let key = raw.strip_prefix("{{params.")?.strip_suffix("}}")?;
    params.get(key)?.as_str()
}

/// Resource names whose `owner` or `group` is a non-root param value that no
/// `type: user` resource in the recipe creates.
fn uncreated_owners(doc: &Value) -> Vec<String> {
    let params = doc.get("params").cloned().unwrap_or(Value::Null);
    let Some(resources) = doc.get("resources").and_then(Value::as_mapping) else {
        return Vec::new();
    };
    let field = |r: &Value, k: &str| r.get(k).and_then(Value::as_str).map(str::to_owned);
    let created: BTreeSet<String> = resources
        .values()
        .filter(|r| field(r, "type").as_deref() == Some("user"))
        .filter_map(|r| field(r, "name"))
        .map(|n| param_value(&n, &params).map_or_else(|| n.clone(), str::to_owned))
        .collect();
    let mut bad = Vec::new();
    for (id, r) in resources {
        for k in ["owner", "group"] {
            let Some(user) =
                field(r, k).and_then(|raw| param_value(&raw, &params).map(str::to_owned))
            else {
                continue;
            };
            if user != "root" && !created.contains(&user) {
                bad.push(format!("{}: {k} {user}", id.as_str().unwrap_or("?")));
            }
        }
    }
    bad
}

#[test]
fn uncreated_owner_check_flags_only_missing_param_users() -> Result<(), String> {
    let doc = |res: &str| -> Result<Value, String> {
        serde_yaml_ng::from_str(&format!(
            "params:\n  u: appuser\n  r: root\nresources:\n{res}"
        ))
        .map_err(|e| e.to_string())
    };
    let missing = doc("  d:\n    type: file\n    owner: \"{{params.u}}\"\n")?;
    assert_eq!(
        uncreated_owners(&missing),
        vec!["d: owner appuser".to_string()]
    );
    let created = doc(
        "  usr:\n    type: user\n    name: \"{{params.u}}\"\n  d:\n    type: file\n    owner: \"{{params.u}}\"\n    group: \"{{params.u}}\"\n",
    )?;
    assert_eq!(uncreated_owners(&created), Vec::<String>::new());
    let root_or_literal =
        doc("  d:\n    type: file\n    owner: \"{{params.r}}\"\n    group: www-data\n")?;
    assert_eq!(uncreated_owners(&root_or_literal), Vec::<String>::new());
    Ok(())
}

#[test]
fn every_recipe_creates_the_users_its_params_own_files_by() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    let mut bad = Vec::new();
    let mut recipes = 0;
    for e in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.extension().and_then(|x| x.to_str()) != Some("yaml") {
            continue;
        }
        recipes += 1;
        let text = fs::read_to_string(&p).map_err(|e| e.to_string())?;
        if cookbook_qualify::ssh_only_targets(&text).is_some() {
            continue;
        }
        let doc: Value =
            serde_yaml_ng::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        let file = p.file_name().unwrap_or_default().to_string_lossy();
        bad.extend(
            uncreated_owners(&doc)
                .into_iter()
                .map(|e| format!("{file}: {e}")),
        );
    }
    if recipes < 10 {
        return Err(format!("found only {recipes} recipes in {}", dir.display()));
    }
    bad.is_empty()
        .then_some(())
        .ok_or_else(|| format!("owners no resource creates:\n{}", bad.join("\n")))
}
