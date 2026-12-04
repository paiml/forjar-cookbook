//! A Hugging Face model source names one file: `hf://org/repo/path/file`.
//!
//! forjar's model resource sends any non-URL, non-path source containing `/`
//! to `apr pull`. Recipe 70's bare `TheBloke/TinyLlama-1.1B-GGUF` named a
//! repo that does not exist (HF 401), and the real repo makes `apr pull`
//! choose a ~669 MB quantization on every Qualify run (forjar-cookbook#41;
//! ruling neon-rulings/20261204T181900Z-cookbook-70-model-tool.md).

use std::fs;
use std::path::Path;

use serde_yaml_ng::Value;

/// Whether forjar would hand `source` to `apr pull` (its HF branch).
fn is_hf(source: &str) -> bool {
    !source.starts_with("http://")
        && !source.starts_with("https://")
        && !source.starts_with('/')
        && !source.starts_with("./")
        && !source.starts_with("~/")
        && source.contains('/')
}

/// `hf://org/repo/<file...>`: at least three `/`-separated segments, none empty.
fn names_one_file(source: &str) -> bool {
    source
        .strip_prefix("hf://")
        .map(|rest| rest.split('/').collect::<Vec<_>>())
        .is_some_and(|p| p.len() >= 3 && p.iter().all(|s| !s.is_empty()))
}

/// `raw` with every `{{params.<key>}}` replaced by that param's string value.
fn resolve(raw: &str, params: &Value) -> String {
    let mut out = String::new();
    let mut rest = raw;
    while let Some(at) = rest.find("{{params.") {
        out.push_str(&rest[..at]);
        let tail = &rest[at + "{{params.".len()..];
        let Some(end) = tail.find("}}") else {
            out.push_str(&rest[at..]);
            return out;
        };
        let key = &tail[..end];
        match params.get(key).and_then(Value::as_str) {
            Some(v) => out.push_str(v),
            None => out.push_str(&rest[at..at + "{{params.".len() + end + 2]),
        }
        rest = &tail[end + 2..];
    }
    out.push_str(rest);
    out
}

/// The recipe's HF model sources (param-resolved), and those naming no file.
fn hf_sources(doc: &Value) -> (usize, Vec<String>) {
    let params = doc.get("params").cloned().unwrap_or(Value::Null);
    let Some(resources) = doc.get("resources").and_then(Value::as_mapping) else {
        return (0, Vec::new());
    };
    let (mut hf, mut bad) = (0, Vec::new());
    for (id, r) in resources {
        if r.get("type").and_then(Value::as_str) != Some("model") {
            continue;
        }
        let Some(raw) = r.get("source").and_then(Value::as_str) else {
            continue;
        };
        let source = resolve(raw, &params);
        if !is_hf(&source) {
            continue;
        }
        hf += 1;
        if !names_one_file(&source) {
            bad.push(format!("{}: {source}", id.as_str().unwrap_or("?")));
        }
    }
    (hf, bad)
}

#[test]
fn hf_source_check_accepts_only_one_named_file() {
    for ok in ["hf://org/repo/file.gguf", "hf://org/repo/dir/file.gguf"] {
        assert!(names_one_file(ok), "{ok}");
    }
    for bad in [
        "org/repo",
        "hf://org/repo",
        "hf://org/repo/",
        "hf://org//f.gguf",
        "hf://org/repo//file.gguf",
    ] {
        assert!(!names_one_file(bad), "{bad}");
    }
    for not_hf in ["https://x/y.pt", "/opt/m.bin", "./m.bin", "~/m.bin", "name"] {
        assert!(!is_hf(not_hf), "{not_hf}");
    }
}

#[test]
fn every_hf_model_source_names_one_file() -> Result<(), String> {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../recipes");
    let mut bad = Vec::new();
    let mut hf_models = 0;
    for e in fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
        let p = e.map_err(|e| e.to_string())?.path();
        if p.extension().and_then(|x| x.to_str()) != Some("yaml") {
            continue;
        }
        let text = fs::read_to_string(&p).map_err(|e| e.to_string())?;
        let doc: Value =
            serde_yaml_ng::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        let (hf, wrong) = hf_sources(&doc);
        hf_models += hf;
        let file = p.file_name().unwrap_or_default().to_string_lossy();
        bad.extend(wrong.into_iter().map(|e| format!("{file}: {e}")));
    }
    if !bad.is_empty() {
        return Err(format!(
            "HF model sources naming no file:\n{}",
            bad.join("\n")
        ));
    }
    (hf_models > 0)
        .then_some(())
        .ok_or_else(|| "no recipe pulls a model from HF; the check is vacuous".into())
}

#[test]
fn hf_sources_parses_every_spelling_and_resolves_embedded_params() -> Result<(), String> {
    let doc: Value = serde_yaml_ng::from_str(
        "params:\n  dir: /opt/models\n  org: someorg\n  hf: \"hf://o/r/f.gguf\"\n\
         resources:\n\
         \x20 quoted:\n    type: \"model\"\n    source: \"org/repo\"\n\
         \x20 local:\n    type: model\n    source: \"{{params.dir}}/custom-v1.bin\"\n\
         \x20 embedded:\n    type: model\n    source: \"{{params.org}}/repo\"\n\
         \x20 named:\n    type: model\n    source: \"{{params.hf}}\"\n\
         \x20 not-a-model:\n    type: file\n    source: \"org/repo\"\n",
    )
    .map_err(|e| e.to_string())?;
    assert_eq!(
        hf_sources(&doc),
        (
            3,
            vec![
                "quoted: org/repo".to_string(),
                "embedded: someorg/repo".to_string()
            ]
        ),
        "a quoted type is still a model; a param-prefixed path is local; HF count is parsed, not textual"
    );
    assert_eq!(
        resolve("{{params.nope}}/x", &Value::Null),
        "{{params.nope}}/x"
    );
    assert_eq!(
        resolve("a{{params.unclosed", &Value::Null),
        "a{{params.unclosed"
    );
    Ok(())
}
