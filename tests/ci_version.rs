//! What `scripts/ci-version.sh` tells the packaging workflow: how to name the
//! packages, and whether they go into a release. The workflow itself only
//! runs on GitHub, so this is where its decisions are checked.
#![cfg(unix)]

use std::process::{Command, Output};

const VERSION: &str = env!("CARGO_PKG_VERSION");
const COMMIT: &str = "c66f3db1b46579f41983be858b4553c82c2b5d11";

/// Runs the script as GitHub Actions would for an event, with nothing of
/// the environment it runs in leaking into the GitHub variables.
fn run(variables: &[(&str, &str)]) -> Output {
    let mut command = Command::new("sh");
    command.arg(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/scripts/ci-version.sh"
    ));
    for name in [
        "GITHUB_EVENT_NAME",
        "GITHUB_REF_TYPE",
        "GITHUB_REF_NAME",
        "GITHUB_SHA",
        "RELEASE",
    ] {
        command.env_remove(name);
    }
    command.envs(variables.iter().copied());
    command.output().expect("the script runs")
}

fn printed(variables: &[(&str, &str)]) -> String {
    let output = run(variables);
    assert!(
        output.status.success(),
        "the script failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("the output is text")
}

#[test]
fn a_run_started_by_hand_keeps_its_packages_out_of_releases() {
    let output = printed(&[
        ("GITHUB_EVENT_NAME", "workflow_dispatch"),
        ("GITHUB_REF_TYPE", "branch"),
        ("GITHUB_REF_NAME", "main"),
        ("GITHUB_SHA", COMMIT),
        ("RELEASE", "false"),
    ]);
    assert_eq!(output, format!("version={VERSION}-c66f3db\n"));
}

#[test]
fn a_run_started_by_hand_and_asked_to_release_takes_the_version_from_cargo() {
    let output = printed(&[
        ("GITHUB_EVENT_NAME", "workflow_dispatch"),
        ("GITHUB_REF_TYPE", "branch"),
        ("GITHUB_REF_NAME", "main"),
        ("GITHUB_SHA", COMMIT),
        ("RELEASE", "true"),
    ]);
    assert_eq!(output, format!("version={VERSION}\ntag=v{VERSION}\n"));
}

#[test]
fn a_pushed_tag_releases_its_version() {
    let tag = format!("v{VERSION}");
    let output = printed(&[
        ("GITHUB_EVENT_NAME", "push"),
        ("GITHUB_REF_TYPE", "tag"),
        ("GITHUB_REF_NAME", &tag),
        ("GITHUB_SHA", COMMIT),
        ("RELEASE", ""),
    ]);
    assert_eq!(output, format!("version={VERSION}\ntag={tag}\n"));
}

#[test]
fn a_tag_that_is_not_the_version_in_cargo_stops_the_run() {
    let output = run(&[
        ("GITHUB_EVENT_NAME", "push"),
        ("GITHUB_REF_TYPE", "tag"),
        ("GITHUB_REF_NAME", "v999.0.0"),
        ("GITHUB_SHA", COMMIT),
    ]);
    assert!(!output.status.success());
    assert!(output.stdout.is_empty());
    let complaint = String::from_utf8_lossy(&output.stderr);
    assert!(complaint.contains("999.0.0") && complaint.contains(VERSION));
}

#[test]
fn a_run_started_by_hand_from_a_tag_names_its_packages_like_the_tag_without_releasing() {
    let tag = format!("v{VERSION}");
    let output = printed(&[
        ("GITHUB_EVENT_NAME", "workflow_dispatch"),
        ("GITHUB_REF_TYPE", "tag"),
        ("GITHUB_REF_NAME", &tag),
        ("GITHUB_SHA", COMMIT),
        ("RELEASE", "false"),
    ]);
    assert_eq!(output, format!("version={VERSION}\n"));
}

#[test]
fn outside_github_the_packages_are_named_local() {
    assert_eq!(printed(&[]), format!("version={VERSION}-local\n"));
}
