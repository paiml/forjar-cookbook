//! Which recipes the container qualify run cannot reach.
//!
//! The Qualify on Runner job applies recipes inside one container. A recipe
//! whose every machine is a remote SSH host (recipe 78: `jetson.local`) can
//! never apply there, so the job validates it and counts it as skipped, and
//! the ledger may not mark it qualified (forjar-cookbook#41).

/// Addresses that run in the qualify container itself.
const LOCAL_ADDRS: [&str; 4] = ["container", "localhost", "127.0.0.1", "::1"];

/// The SSH addresses of a recipe whose machines are all remote SSH hosts.
///
/// `None` when any machine runs in the container or on localhost, when an
/// address is a template, or when the recipe has no machines.
#[must_use]
pub fn ssh_only_targets(yaml: &str) -> Option<Vec<String>> {
    let doc: serde_yaml_ng::Value = serde_yaml_ng::from_str(yaml).ok()?;
    let machines = doc.get("machines")?.as_mapping()?;
    let mut addrs = machines
        .values()
        .map(remote_addr)
        .collect::<Option<Vec<String>>>()?;
    if addrs.is_empty() {
        return None;
    }
    addrs.sort();
    Some(addrs)
}

/// A machine's address if it is a remote SSH host; `None` if it is local,
/// a container, templated, or has no address.
fn remote_addr(machine: &serde_yaml_ng::Value) -> Option<String> {
    let addr = machine.get("addr")?.as_str()?;
    let container = machine
        .get("transport")
        .and_then(serde_yaml_ng::Value::as_str)
        == Some("container");
    let local = LOCAL_ADDRS.contains(&addr) || addr.contains("{{");
    (!container && !local).then(|| addr.to_string())
}

#[cfg(test)]
mod tests;
