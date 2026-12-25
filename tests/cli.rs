mod support;

use std::process::{Command, Output};

use support::Project;

fn stardome(project: &Project, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_stardome"));
    command.args(args).current_dir(&project.root).env("HOME", project.home.path());
    command.env("LC_ALL", "es_ES.UTF-8").output().unwrap()
}

#[test]
fn without_modules_the_review_is_incomplete() {
    let project = Project::with(&[("a.txt", "a\n")]);
    for args in [&["check"][..], &["check", "--changes"]] {
        let output = stardome(&project, args);
        let out = String::from_utf8(output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(3));
        assert!(!out.contains("Sin avisos") && !out.contains('\u{1b}'));
        if cfg!(target_os = "linux") {
            assert!(out.contains("no tiene ningún módulo"), "{out}");
        }
    }
    let output = stardome(&project, &["check", "--format", "sarif"]);
    let log = serde_json::from_slice(&output.stdout).unwrap();
    support::validate(&log);
    assert_eq!(log["runs"][0]["invocations"][0]["executionSuccessful"], false);
    assert!(!output.stderr.is_empty());
}

#[test]
fn wrong_orders_are_explained() {
    let project = Project::empty();
    let wrong = [
        &["chek"][..],
        &["--changes"],
        &["check", "--base", "main"],
        &["check", "--format", "xml"],
        &["check", "extra"],
        &["check", "--changes", "--base"],
    ];
    for args in wrong {
        let output = stardome(&project, args);
        assert_eq!(output.status.code(), Some(2), "{args:?}");
        assert!(output.stdout.is_empty() && !output.stderr.is_empty());
    }
    for args in [&["--help"][..], &["--version"], &[]] {
        assert_eq!(stardome(&project, args).status.code(), Some(0));
    }
}
