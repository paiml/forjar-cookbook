use super::ssh_only_targets;

fn recipe(machines: &str) -> String {
    format!("version: '1.0'\nname: t\nmachines:\n{machines}resources: {{}}\n")
}

#[test]
fn remote_ssh_machines_are_ssh_only() {
    let y = recipe(
        "  jetson:\n    hostname: jetson\n    addr: jetson.local\n  b:\n    hostname: b\n    addr: 10.0.0.5\n",
    );
    assert_eq!(
        ssh_only_targets(&y),
        Some(vec!["10.0.0.5".to_string(), "jetson.local".to_string()])
    );
}

#[test]
fn any_local_machine_means_the_recipe_runs() {
    for local in ["container", "localhost", "127.0.0.1", "::1"] {
        let y = recipe(&format!(
            "  jetson:\n    hostname: j\n    addr: jetson.local\n  here:\n    hostname: h\n    addr: {local}\n"
        ));
        assert_eq!(ssh_only_targets(&y), None, "{local}");
    }
    let y = recipe("  t:\n    hostname: t\n    addr: box.local\n    transport: container\n");
    assert_eq!(ssh_only_targets(&y), None, "transport: container");
}

#[test]
fn unknown_or_templated_addresses_are_qualified_not_skipped() {
    let templated = recipe("  t:\n    hostname: t\n    addr: \"{{params.host}}\"\n");
    assert_eq!(ssh_only_targets(&templated), None);
    let no_addr = recipe("  t:\n    hostname: t\n");
    assert_eq!(ssh_only_targets(&no_addr), None);
    assert_eq!(
        ssh_only_targets("version: '1.0'\nname: t\nresources: {}\n"),
        None
    );
    assert_eq!(ssh_only_targets("not: [valid"), None);
}
