//! Every recipe that runs in the local `forjar-test-target` image must be
//! able to get it: the cookbook ships the Dockerfile and a `make test-image`
//! target, and the runner workflow builds it before qualifying.
//! (Runner run 47054938488 failed 93/98 recipes on "pull access denied".)

#![allow(clippy::expect_used)]

use std::path::Path;

const IMAGE: &str = "image: forjar-test-target";

fn root() -> std::path::PathBuf {
    cookbook_examples::find_project_root().expect("project root")
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).expect("readable file")
}

#[test]
fn recipes_using_test_target_have_a_build_path() {
    let root = root();
    let files = cookbook_examples::collect_yaml_files(&root.join("recipes")).expect("recipes");
    let users = files.iter().filter(|f| read(f).contains(IMAGE)).count();
    assert!(
        users > 0,
        "no recipe names {IMAGE}; drop this test and the image"
    );

    let dockerfile = read(&root.join("docker/Dockerfile.test-target"));
    assert!(dockerfile.contains("FROM "), "Dockerfile has no FROM");

    let makefile = read(&root.join("Makefile"));
    assert!(
        makefile.contains("\ntest-image:\n"),
        "Makefile lacks test-image"
    );
    assert!(makefile.contains("-t forjar-test-target -f docker/Dockerfile.test-target"));
    assert!(makefile.contains("qualify-all: test-image"));
    assert!(makefile.contains("qualify-recipe: test-image"));

    let wf = read(&root.join(".github/workflows/qualify-runner.yml"));
    let build = wf
        .find("run: make test-image")
        .expect("workflow builds the image");
    let qualify = wf.find("name: Qualify recipes").expect("qualify step");
    assert!(build < qualify, "image must be built before qualifying");
}
