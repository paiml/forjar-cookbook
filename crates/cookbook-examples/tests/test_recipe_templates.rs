//! Every `{{…}}` in a recipe must be a template forjar can resolve.
//!
//! forjar resolves templates the same way in every string: it takes each
//! `{{`, ends it at the next `}}`, and fails the resource on a key that is not
//! `params.<defined param>`, `secrets.`, `machine.` or `data.`. It has no
//! escape, so a literal `{{` (a Go template for podman or docker, say) breaks
//! the resource at apply: recipe 91, Qualify at 77dfa3b.

use std::fs;
use std::path::Path;

use serde_yaml_ng::Value;

/// The template keys in `s`, found the way forjar finds them; `Err` for an
/// unclosed `{{`.
fn template_keys(s: &str) -> Result<Vec<String>, String> {
    let mut keys = Vec::new();
    let mut rest = s;
    while let Some(open) = rest.find("{{") {
        let after = &rest[open + 2..];
        let close = after
            .find("}}")
            .ok_or_else(|| format!("unclosed template in {s:?}"))?;
        keys.push(after[..close].trim().to_string());
        rest = &after[close + 2..];
    }
    Ok(keys)
}

/// Why forjar would refuse `key`, or `None` if it resolves.
fn key_problem(key: &str, params: &Value) -> Option<String> {
    if let Some(p) = key.strip_prefix("params.") {
        return params
            .get(p)
            .is_none()
            .then(|| format!("unknown param: {p}"));
    }
    let known = ["secrets.", "machine.", "data."]
        .iter()
        .any(|pre| key.starts_with(pre));
    (!known).then(|| format!("unknown template variable: {key}"))
}

fn strings<'a>(v: &'a Value, out: &mut Vec<&'a str>) {
    match v {
        Value::String(s) => out.push(s),
        Value::Sequence(seq) => seq.iter().for_each(|x| strings(x, out)),
        Value::Mapping(m) => m.values().for_each(|x| strings(x, out)),
        Value::Tagged(t) => strings(&t.value, out),
        _ => {}
    }
}

/// Every problem forjar would report for the templates in `doc`'s resources.
fn template_problems(doc: &Value) -> Vec<String> {
    let params = doc.get("params").cloned().unwrap_or(Value::Null);
    let mut all = Vec::new();
    if let Some(res) = doc.get("resources") {
        strings(res, &mut all);
    }
    let mut out = Vec::new();
    for s in all {
        match template_keys(s) {
            Ok(keys) => out.extend(keys.iter().filter_map(|k| key_problem(k, &params))),
            Err(e) => out.push(e),
        }
    }
    out
}

#[test]
fn template_check_flags_only_what_forjar_refuses() -> Result<(), String> {
    let doc: Value = serde_yaml_ng::from_str(
        "params:\n  a: x\nresources:\n  r:\n    content: |\n      {{params.a}} {{ secrets.k }} {{machine.m.addr}} {{data.d}}\n      \
         {{params.b}} {{`{{.State.Status}}`}} }} lone\n    list: ['{{.Id}}']\n",
    )
    .map_err(|e| e.to_string())?;
    let got = template_problems(&doc);
    let want = [
        "unknown param: b",
        "unknown template variable: `{{.State.Status",
        "unknown template variable: .Id",
    ];
    (got == want)
        .then_some(())
        .ok_or_else(|| format!("got {got:?}"))
}

#[test]
fn every_recipe_template_resolves() -> Result<(), String> {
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
        let doc: Value =
            serde_yaml_ng::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        let file = p.file_name().unwrap_or_default().to_string_lossy();
        bad.extend(
            template_problems(&doc)
                .into_iter()
                .map(|e| format!("{file}: {e}")),
        );
    }
    if recipes < 10 {
        return Err(format!("found only {recipes} recipes in {}", dir.display()));
    }
    bad.is_empty()
        .then_some(())
        .ok_or_else(|| format!("templates forjar cannot resolve:\n{}", bad.join("\n")))
}
