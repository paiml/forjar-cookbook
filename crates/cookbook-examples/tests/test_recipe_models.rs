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

/// `hf://org/repo/<file...>` with a non-empty file part.
fn names_one_file(source: &str) -> bool {
    source
        .strip_prefix("hf://")
        .map(|rest| rest.splitn(3, '/').collect::<Vec<_>>())
        .is_some_and(|p| p.len() == 3 && p.iter().all(|s| !s.is_empty()) && !p[2].ends_with('/'))
}

/// Model resources whose (param-resolved) HF source is not one named file.
fn whole_repo_sources(doc: &Value) -> Vec<String> {
    let params = doc.get("params").cloned().unwrap_or(Value::Null);
    let Some(resources) = doc.get("resources").and_then(Value::as_mapping) else {
        return Vec::new();
    };
    let mut bad = Vec::new();
    for (id, r) in resources {
        if r.get("type").and_then(Value::as_str) != Some("model") {
            continue;
        }
        let Some(raw) = r.get("source").and_then(Value::as_str) else {
            continue;
        };
        let source = raw
            .strip_prefix("{{params.")
            .and_then(|k| k.strip_suffix("}}"))
            .and_then(|k| params.get(k)?.as_str())
            .unwrap_or(raw);
        if is_hf(source) && !names_one_file(source) {
            bad.push(format!("{}: {source}", id.as_str().unwrap_or("?")));
        }
    }
    bad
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
        if !text.contains("type: model") {
            continue;
        }
        let doc: Value =
            serde_yaml_ng::from_str(&text).map_err(|e| format!("{}: {e}", p.display()))?;
        hf_models += text.matches("hf://").count();
        let file = p.file_name().unwrap_or_default().to_string_lossy();
        bad.extend(
            whole_repo_sources(&doc)
                .into_iter()
                .map(|e| format!("{file}: {e}")),
        );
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
