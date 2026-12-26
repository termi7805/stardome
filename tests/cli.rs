mod support;

use std::process::{Command, Output, Stdio};

use support::Project;

fn stardome(project: &Project, args: &[&str]) -> Output {
    let broken = format!("betterleaks{}", std::env::consts::EXE_SUFFIX);
    support::outside(project.home.path(), &broken, "");
    let path = std::env::var_os("PATH").unwrap();
    let folders =
        [project.home.path().to_path_buf()].into_iter().chain(std::env::split_paths(&path));
    let mut command = Command::new(env!("CARGO_BIN_EXE_stardome"));
    command.env("PATH", std::env::join_paths(folders).unwrap()).stdin(Stdio::null());
    command.env("XDG_DATA_HOME", project.home.path()).env("LOCALAPPDATA", project.home.path());
    command.args(args).current_dir(&project.root).env("HOME", project.home.path());
    command.env("LC_ALL", "es_ES.UTF-8").output().unwrap()
}

#[test]
fn the_program_reviews_with_its_modules() {
    let project = Project::with(&[("a.txt", "a\n"), ("src/a.rs", "fn a() {}\n")]);
    for (args, code) in [(&["check"][..], 3), (&["check", "--changes"], 0)] {
        let output = stardome(&project, args);
        let out = String::from_utf8(output.stdout).unwrap();
        assert_eq!(output.status.code(), Some(code), "{out}");
        assert!(
            out.contains("stardome:secrets: ")
                && out.contains("stardome:traps: ")
                && !out.contains('\u{1b}'),
            "{out}"
        );
    }
    project.write("tests/a.rs", "#[test]\nfn a() {}\n");
    project.write("a.test.js", "it.only('a', () => run())\n");
    let output = stardome(&project, &["check", "--changes", "--format", "sarif"]);
    assert_eq!(output.status.code(), Some(1));
    let log = serde_json::from_slice(&output.stdout).unwrap();
    support::validate(&log);
    assert_eq!(log["runs"][0]["results"].as_array().unwrap().len(), 2);
    assert_eq!(log["runs"][0]["invocations"][0]["executionSuccessful"], false);
    assert!(!output.stderr.is_empty());
}

#[test]
fn without_modules_the_review_is_incomplete() {
    let project = Project::with(&[("a.txt", "a\n")]);
    let answer = project.check(&[], &[]);
    assert_eq!(answer.code, 3);
    assert!(answer.out.contains("no tiene ningún módulo"), "{}", answer.out);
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
