//! What `scripts/ci-version.sh` tells the packaging workflow: how to name the
//! packages, and whether they go into a release; and what
//! `scripts/ci-release-note.sh` writes at the top of a draft that is not
//! whole. The workflow itself only runs on GitHub, so this is where its
//! decisions are checked.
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

/// What `scripts/ci-release-note.sh` prints for the results of the jobs
/// that test, and build for macOS, Windows and Linux, in that order.
fn draft_note(test: &str, macos: &str, windows: &str, linux: &str) -> String {
    let output = Command::new("sh")
        .arg(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/scripts/ci-release-note.sh"
        ))
        .env("TEST", test)
        .env("MACOS", macos)
        .env("WINDOWS", windows)
        .env("LINUX", linux)
        .output()
        .expect("the script runs");
    assert!(
        output.status.success(),
        "the script failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).expect("the output is text")
}

#[test]
fn a_draft_with_every_package_and_the_tests_passed_says_nothing_more() {
    assert_eq!(draft_note("success", "success", "success", "success"), "");
}

/// GitHub had no macOS runner for an hour: the tests and the macOS package
/// did not run, and the Windows package that was built went into no draft.
/// The user asked why what could be packaged was not put there. It is now,
/// and the draft says what it lacks.
#[test]
fn a_draft_says_which_packages_it_lacks_and_that_the_tests_did_not_run() {
    let note = draft_note("cancelled", "cancelled", "success", "success");
    assert!(note.contains("没有 macOS 的包：这一步没有运行"), "{note}");
    assert!(note.contains("测试没有运行"), "{note}");
    assert!(!note.contains("Windows") && !note.contains("Linux"), "{note}");
    // Between the marks the workflow takes it out of the draft by, when a
    // later run has what this one lacked.
    assert!(note.starts_with("<!-- fastText:incomplete -->\n"), "{note}");
    assert!(note.ends_with("<!-- /fastText:incomplete -->\n"), "{note}");
}

#[test]
fn a_draft_tells_a_build_that_failed_from_one_that_did_not_run() {
    let note = draft_note("failure", "success", "failure", "skipped");
    assert!(note.contains("没有 Windows 的包：这一步失败了"), "{note}");
    assert!(note.contains("没有 Linux 的包：这一步没有运行"), "{note}");
    assert!(note.contains("测试没有通过"), "{note}");
    assert!(!note.contains("macOS"), "{note}");
}
