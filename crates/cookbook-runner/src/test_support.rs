//! Shared test helpers for cookbook-runner (test builds only).

/// Block until `path` can be exec'd without ETXTBSY (GH-26).
///
/// fsync does not prevent "Text file busy". While the write fd that created
/// the script was open, a test on another thread may have forked; its child
/// inherits that fd until it execs, and the kernel refuses to exec an inode
/// that any process holds open for writing. The caller's own fd is closed by
/// now, so no NEW holder can appear: once one exec gets past ETXTBSY, every
/// later exec does too. Probe until that happens, so the code under test
/// never sees the race.
#[allow(clippy::expect_used, clippy::panic)]
pub fn wait_until_executable(path: &std::path::Path) {
    const ETXTBSY: i32 = 26;
    for _ in 0..500 {
        match std::process::Command::new(path)
            .arg("__probe__")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
        {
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

/// Poka-yoke for the ETXTBSY class: every workspace source file that marks a
/// test-written script executable (`from_mode(0o755)`) must also wait for it
/// with `wait_until_executable` before anything execs it. A fake binary
/// written without the wait fails tests at random under parallel execution.
#[test]
fn every_test_written_executable_waits_out_etxtbsy() -> Result<(), String> {
    let crates_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .ok_or("cookbook-runner has no parent dir")?;
    let mut pending = vec![crates_dir.to_path_buf()];
    let mut offenders = Vec::new();
    let mut scanned = 0usize;
    while let Some(dir) = pending.pop() {
        for entry in std::fs::read_dir(&dir).map_err(|e| format!("{}: {e}", dir.display()))? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n != "target") {
                    pending.push(path);
                }
            } else if path.extension().is_some_and(|x| x == "rs") {
                let text = std::fs::read_to_string(&path)
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                scanned += 1;
                if text.contains(concat!("from_mode(0o", "755)"))
                    && !text.contains("wait_until_executable(")
                {
                    offenders.push(path.display().to_string());
                }
            }
        }
    }
    if scanned == 0 {
        return Err("scanned no .rs files".into());
    }
    if offenders.is_empty() {
        Ok(())
    } else {
        Err(format!(
            "chmod 0o755 without wait_until_executable: {offenders:?}"
        ))
    }
}
