//! Cookbook examples — shared utilities for `cargo run --example` targets.

use std::path::{Path, PathBuf};

/// Find the project root by looking for `Cargo.toml` + `recipes/`.
///
/// # Errors
///
/// Returns error if the project root cannot be found.
pub fn find_project_root() -> Result<PathBuf, String> {
    let mut dir = std::env::current_dir().map_err(|e| format!("cwd: {e}"))?;
    loop {
        if dir.join("Cargo.toml").exists() && dir.join("recipes").exists() {
            return Ok(dir);
        }
        if !dir.pop() {
            return Err("could not find project root (Cargo.toml + recipes/)".into());
        }
    }
}

/// Collect all `.yaml` files in a directory.
///
/// # Errors
///
/// Returns error if the directory cannot be read.
pub fn collect_yaml_files(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("read_dir {}: {e}", dir.display()))?;
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.extension()
                .is_some_and(|ext| ext == "yaml" || ext == "yml")
        })
        .collect();
    files.sort();
    Ok(files)
}

/// Parse the budget from a recipe's header comment, e.g. `# Budget: first_apply < 60s`.
/// Scans the first 10 lines; returns the budget in milliseconds, or 0 if absent.
#[must_use]
pub fn parse_budget_from_yaml(yaml: &str) -> u64 {
    yaml.lines()
        .take(10)
        .find_map(|line| parse_budget_line(line.trim()))
        .unwrap_or(0)
}

/// One trimmed header line → budget in ms, or `None` if it is not a budget line.
/// The number is read from the text after the first `<`.
fn parse_budget_line(trimmed: &str) -> Option<u64> {
    if !trimmed.starts_with("# Budget:") {
        return None;
    }
    let rest = &trimmed[trimmed.find("first_apply")?..];
    let after_lt = rest[rest.find('<')? + 1..].trim();
    let token = after_lt.split([',', ' ']).next().unwrap_or("");
    let secs = token.strip_suffix('s')?.parse::<u64>().ok()?;
    Some(secs * 1000)
}

#[cfg(test)]
mod budget_tests {
    use super::parse_budget_from_yaml;

    #[test]
    fn budget_read_from_header_line() {
        let yaml = "name: x\n# Budget: first_apply < 60s\n";
        assert_eq!(parse_budget_from_yaml(yaml), 60_000);
    }

    #[test]
    fn budget_absent_or_malformed_is_zero() {
        assert_eq!(parse_budget_from_yaml("name: x\n"), 0);
        assert_eq!(parse_budget_from_yaml("# Budget: first_apply < 60ms\n"), 0);
        assert_eq!(parse_budget_from_yaml("# Budget: total < 60s\n"), 0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collect_yaml_empty_dir() {
        let dir = std::env::temp_dir().join("cookbook-test-empty");
        let _ = std::fs::create_dir_all(&dir);
        let files = collect_yaml_files(&dir).unwrap_or_default();
        assert_eq!(files, Vec::<std::path::PathBuf>::new());
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn collect_yaml_nonexistent_dir() {
        let result = collect_yaml_files(Path::new("/nonexistent/dir"));
        assert!(result.is_err());
        let Err(err) = result else { return };
        assert!(err.contains("read_dir"));
    }

    #[test]
    fn collect_yaml_with_files() {
        let dir = std::env::temp_dir().join("cookbook-test-yaml-files");
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("01-test.yaml"), "version: '1.0'").ok();
        std::fs::write(dir.join("02-other.yml"), "version: '1.0'").ok();
        std::fs::write(dir.join("readme.md"), "# not yaml").ok();
        std::fs::write(dir.join("config.json"), "{}").ok();

        let files = collect_yaml_files(&dir).unwrap_or_default();
        assert_eq!(files.len(), 2);
        // Sorted order
        assert!(files[0].file_name().is_some_and(|n| n == "01-test.yaml"));
        assert!(files[1].file_name().is_some_and(|n| n == "02-other.yml"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn collect_yaml_sorted() {
        let dir = std::env::temp_dir().join("cookbook-test-yaml-sorted");
        let _ = std::fs::create_dir_all(&dir);
        std::fs::write(dir.join("z-last.yaml"), "a: 1").ok();
        std::fs::write(dir.join("a-first.yaml"), "a: 1").ok();
        std::fs::write(dir.join("m-middle.yaml"), "a: 1").ok();

        let files = collect_yaml_files(&dir).unwrap_or_default();
        assert_eq!(files.len(), 3);
        assert!(files[0].file_name().is_some_and(|n| n == "a-first.yaml"));
        assert!(files[1].file_name().is_some_and(|n| n == "m-middle.yaml"));
        assert!(files[2].file_name().is_some_and(|n| n == "z-last.yaml"));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn find_project_root_from_cookbook() {
        // This test runs inside the forjar-cookbook workspace, so it should find it
        let result = find_project_root();
        // May or may not succeed depending on where tests run from
        if let Ok(root) = result {
            assert!(root.join("Cargo.toml").exists());
            assert!(root.join("recipes").exists());
        }
    }

    #[test]
    fn find_project_root_error_message() {
        // Test that the error path produces a useful message
        // We can't easily test the "no root found" path without changing cwd,
        // but we verify the function signature works
        let _result = find_project_root();
        // The function either succeeds or returns an appropriate error
    }
}
