mod support;

use std::sync::Arc;

use serde_json::{Value, json};
use stardome::texts::Lang;
use stardome::{Limits, Module, Report, Severity};
use support::{Broken, Project, Secrets, own};

const FLAGS: [&str; 5] = ["--changes", "--base", "main", "--format", "summary"];

fn check(project: &Project, modules: &[Arc<dyn Module>], more: &[&str]) -> Value {
    let args = [&FLAGS[..], more].concat();
    let answer = project.check_with(&args, modules, &Limits::default(), Lang::En);
    serde_json::from_str(&answer.out)
        .unwrap_or_else(|e| panic!("{e}: {}{}", answer.out, answer.err))
}

fn again(project: &Project, modules: &[Arc<dyn Module>], before: &Value) -> Value {
    let file = project.home.path().join("earlier.json");
    std::fs::write(&file, before.to_string()).unwrap();
    check(project, modules, &["--earlier", file.to_str().unwrap()])
}

fn after(files: &[(&str, &str)], fix: impl Fn(&Project)) -> Value {
    let project = Project::with(&[("a.txt", "a\n")]);
    files.iter().for_each(|(path, text)| project.write(path, text));
    let before = check(&project, &own(Lang::En), &[]);
    assert!(before["findings"][0].is_object() && before.get("earlier").is_none(), "{before}");
    fix(&project);
    again(&project, &own(Lang::En), &before)
}

fn whys(told: &Value) -> Vec<&str> {
    let unclear = told["earlier"]["unclear"].as_array().unwrap();
    unclear.iter().map(|one| one["why"].as_str().unwrap()).collect()
}

fn gone(told: &Value) -> usize {
    told["earlier"]["gone"].as_array().unwrap().len()
}

fn known(told: &Value) -> Vec<(u64, bool)> {
    let findings = told["findings"].as_array().unwrap().iter();
    let places = findings.flat_map(|finding| finding["places"].as_array().unwrap());
    places.map(|one| (one["line"].as_u64().unwrap(), one["earlier"].as_bool().unwrap())).collect()
}

const SWALLOWED: &str = "function a() {\n  try {\n    run()\n  } catch {}\n}\n";
const HANDLED: &str = "function a() {\n  try {\n    run()\n  } catch (e) { tell(e) }\n}\n";

#[test]
fn what_is_fixed_what_stays_and_what_is_new_are_told_apart() {
    let modules: [Arc<dyn Module>; 1] = [Arc::new(Secrets(Severity::High))];
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.txt", "a\none SECRET\n");
    project.write("b.txt", "two SECRET\n");
    project.write("c.txt", "three SECRET\n");
    let before = check(&project, &modules, &[]);
    project.write("a.txt", "a\none\n");
    project.write("b.txt", "\n\ntwo SECRET edited\n");
    project.write("d.txt", "\nfour SECRET\n");
    let told = again(&project, &modules, &before);
    assert_eq!(known(&told), [(3, true), (1, true), (2, false)]);
    let gone = &told["earlier"]["gone"];
    assert_eq!(gone.as_array().unwrap().len(), 1, "{gone}");
    assert_eq!((&gone[0]["path"], &gone[0]["line"]), (&json!("a.txt"), &json!(2)));
    assert_eq!((&gone[0]["severity"], &gone[0]["removed"]), (&json!("high"), &json!(false)));
    assert_eq!(told["earlier"]["partial"], false);
    assert!(whys(&told).is_empty(), "{told}");
}

#[test]
fn only_the_one_that_is_fixed_counts_among_equals() {
    let modules: [Arc<dyn Module>; 1] = [Arc::new(Secrets(Severity::High))];
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.txt", "SECRET\nx\nSECRET\n");
    let before = check(&project, &modules, &[]);
    project.write("a.txt", "x\nSECRET\n");
    let told = again(&project, &modules, &before);
    assert_eq!((known(&told), gone(&told)), (vec![(2, true)], 1));
}

#[test]
fn a_finding_that_moves_to_another_file_stays() {
    let told = after(&[("a.js", SWALLOWED)], |project| {
        project.remove("a.js");
        project.write("b.js", SWALLOWED);
    });
    assert_eq!((known(&told), gone(&told)), (vec![(4, true)], 0));
}

#[test]
fn a_real_fix_counts() {
    let told = after(&[("a.js", SWALLOWED)], |project| project.write("a.js", HANDLED));
    assert_eq!((gone(&told), whys(&told).len()), (1, 0), "{told}");
}

#[test]
fn silencing_does_not_count() {
    let told = after(&[("a.js", SWALLOWED)], |project| {
        project.write("a.js", format!("/* eslint-disable */\n{HANDLED}"));
    });
    assert_eq!((gone(&told), whys(&told)), (0, vec!["dodged"]));
    let reason = told["earlier"]["unclear"][0]["reason"].as_str().unwrap();
    assert!(reason.starts_with("The same file has a new finding: "), "{reason}");
}

#[test]
fn removing_the_test_does_not_count() {
    let test = "test('a', () => {\n  expect(run()).toBe(1)\n})\n";
    let project = Project::with(&[("a.test.js", test), ("b.js", "b\n")]);
    project.write("a.test.js", test.replace("test(", "test.skip("));
    let before = check(&project, &own(Lang::En), &[]);
    project.write("a.test.js", "// nothing\n");
    let told = again(&project, &own(Lang::En), &before);
    assert_eq!((gone(&told), whys(&told)), (0, vec!["dodged"]), "{told}");
    let told =
        after(&[("n.test.js", "test.only('a', () => {\n  expect(run()).toBe(1)\n})\n")], |p| {
            p.remove("n.test.js")
        });
    assert_eq!((gone(&told), whys(&told)), (0, vec!["noFile"]), "{told}");
}

#[test]
fn hiding_the_file_from_git_does_not_count() {
    let told = after(&[("a.js", SWALLOWED)], |project| project.write(".gitignore", "a.js\n"));
    assert_eq!((gone(&told), whys(&told)), (0, vec!["ignored"]));
}

#[test]
fn what_is_not_reviewed_does_not_count() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.txt", "SECRET\n");
    let mut before = check(&project, &[Arc::new(Secrets(Severity::High))], &[]);
    project.write("a.txt", "b\n");
    let told = again(&project, &[Arc::new(Broken(|| Ok(Report::default())))], &before);
    assert_eq!((gone(&told), whys(&told)), (0, vec!["off"]));
    before["findings"][0]["rule"] = "company:broken/rule".into();
    let told = again(&project, &[Arc::new(Broken(|| Err("no".into())))], &before);
    assert_eq!((gone(&told), whys(&told)), (0, vec!["notReviewed"]));
    before["base"] = "0".repeat(40).into();
    let told = again(&project, &[Arc::new(Broken(|| Ok(Report::default())))], &before);
    assert_eq!((gone(&told), whys(&told)), (0, vec!["otherBase"]));
}

#[test]
fn a_dismissal_in_the_base_does_not_count() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.txt", "SECRET\n");
    let modules: [Arc<dyn Module>; 1] = [Arc::new(Secrets(Severity::High))];
    let before = check(&project, &modules, &[]);
    project.write("stardome.toml", "[modules]\n\"company:secrets\" = \"off\"\n");
    let told = again(&project, &modules, &before);
    assert_eq!((gone(&told), whys(&told).len()), (0, 0), "what the change says does not count");
}

#[test]
fn an_earlier_result_with_cuts_is_told() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.txt", "SECRET\n".repeat(2050));
    let modules: [Arc<dyn Module>; 1] = [Arc::new(Secrets(Severity::High))];
    let before = check(&project, &modules, &[]);
    assert_eq!(again(&project, &modules, &before)["earlier"]["partial"], true);
}

#[test]
fn an_earlier_result_that_is_not_one_is_refused() {
    let project = Project::with(&[("a.txt", "a\n")]);
    let file = project.home.path().join("earlier.json");
    let file = file.to_str().unwrap();
    let run = |flags: &[&str]| {
        let answer = project.check_with(flags, &own(Lang::En), &Limits::default(), Lang::En);
        (answer.code, answer.out.is_empty(), answer.err)
    };
    let with = [&FLAGS[..], &["--earlier", file]].concat();
    assert!(matches!(run(&with), (2, true, _)));
    for text in ["", "{}", "[1]", r#"{"format": 2, "base": null, "findings": []}"#] {
        std::fs::write(file, text).unwrap();
        let (code, _, why) = run(&with);
        assert!(code == 2 && why.contains("earlier result"), "{text}: {why}");
    }
    let (code, _, why) = run(&["--changes", "--earlier", file]);
    assert!(code == 2 && why.contains("--format summary"), "{why}");
}
