mod support;

use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use stardome::texts::Lang;
use stardome::{Limits, Module, Report, Severity};
use support::{Broken, Ignored, Project, RemovedTests, Secrets, quick, secrets};

type Review = fn() -> Result<Report, String>;

fn prints(project: &Project, args: &[&str], modules: &[Arc<dyn Module>]) -> Vec<String> {
    let log = project.sarif(args, modules);
    let results = log["runs"][0]["results"].as_array().unwrap();
    let print = |result: &serde_json::Value| {
        result["partialFingerprints"]["stardome/v1"].as_str().unwrap().to_string()
    };
    results.iter().map(print).collect()
}

fn verdict(project: &Project, modules: &[Arc<dyn Module>]) -> (u8, String) {
    let log = project.sarif_with(&["--changes"], modules, &quick());
    let code = project.check_with(&["--changes"], modules, &quick(), Lang::Es).code;
    let run = &log["runs"][0];
    assert_eq!(run["invocations"][0]["exitCode"], code);
    (code, run["properties"]["verdict"].as_str().unwrap().to_string())
}

#[test]
fn the_four_results_are_different() {
    let project = Project::with(&[("a.txt", "a\n")]);
    let low: Vec<Arc<dyn Module>> = vec![Arc::new(Secrets(Severity::Medium))];
    assert_eq!(verdict(&project, &secrets()), (0, "clean".into()));
    project.write("b.txt", "SECRET\n");
    assert_eq!(verdict(&project, &low), (0, "warnings".into()));
    assert_eq!(verdict(&project, &secrets()), (1, "blocking".into()));
    assert_eq!(verdict(&project, &[]), (3, "incomplete".into()));
}

#[test]
fn a_failed_module_is_never_clean_and_does_not_stop_the_rest() {
    stardome::silence_module_panics();
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("b.txt", "b\n");
    let failures: [(Review, &str); 3] = [
        (|| Err("\u{1b}[2Jno permission".into()), "ha fallado (\\u{1b}[2Jno permission)"),
        (|| panic!("boom"), "error interno"),
        (
            || {
                thread::sleep(Duration::from_secs(20));
                Ok(Report::default())
            },
            "no ha terminado",
        ),
    ];
    for (failure, text) in failures {
        let broken: Arc<dyn Module> = Arc::new(Broken(failure));
        let start = Instant::now();
        let alone =
            project.check_with(&["--changes"], std::slice::from_ref(&broken), &quick(), Lang::Es);
        assert_eq!(alone.code, 3, "{}", alone.out);
        assert!(alone.out.contains(text) && !alone.out.contains("Sin avisos"), "{}", alone.out);
        project.write("b.txt", "SECRET\n");
        let modules = [broken, secrets().remove(0)];
        let both = project.check_with(&["--changes"], &modules, &quick(), Lang::Es);
        assert_eq!(both.code, 1);
        assert!(both.out.contains("b.txt:1:1") && both.out.contains("Revisión incompleta"));
        assert!(start.elapsed() < Duration::from_secs(10));
        project.write("b.txt", "b\n");
    }
}

#[test]
fn modules_run_at_the_same_time() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("b.txt", "b\n");
    let wait = || {
        thread::sleep(Duration::from_millis(400));
        Ok(Report::default())
    };
    let modules: Vec<Arc<dyn Module>> =
        (0..10).map(|_| Arc::new(Broken(wait)) as Arc<dyn Module>).collect();
    let start = Instant::now();
    let answer = project.check_with(&["--changes"], &modules, &Limits::default(), Lang::Es);
    assert_eq!(answer.code, 0);
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn repeated_findings_appear_once() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("b.txt", "SECRET SECRET\nSECRET\n");
    let modules: [Arc<dyn Module>; 2] =
        [Arc::new(Secrets(Severity::Low)), Arc::new(Secrets(Severity::High))];
    let log = project.sarif(&["--changes"], &modules);
    let results = log["runs"][0]["results"].as_array().unwrap();
    assert_eq!(results.len(), 3);
    assert!(results.iter().all(|result| result["level"] == "error"));
}

#[test]
fn the_fingerprint_survives_moves_and_tells_twins_apart() {
    let project = Project::with(&[("a.txt", "one\nSECRET\ntwo\nthree\nSECRET\nfour\n")]);
    let first = prints(&project, &[], &secrets());
    assert_ne!(first[0], first[1]);
    project.write("a.txt", "zero\none\ntwo\n\tSECRET\nthree\r\nfour\n\nSECRET\r\n");
    assert_eq!(prints(&project, &[], &secrets()), first);
    project.git(&["mv", "a.txt", "b.txt"]);
    assert_eq!(prints(&project, &["--changes"], &secrets()), first);
    project.write("b.txt", "SECRET\nSECRET and more\n");
    let changed = prints(&project, &[], &secrets());
    assert_eq!(changed[0], first[0]);
    assert!(!first.contains(&changed[1]));
}

#[test]
fn a_second_twin_is_new_and_the_first_is_not() {
    let project = Project::with(&[("a.txt", "one\nSECRET\ntwo\n")]);
    project.write("a.txt", "SECRET\none\nSECRET\ntwo\nSECRET\n");
    let states: Vec<_> =
        project.found(&["--changes"], &secrets()).into_iter().map(|(state, ..)| state).collect();
    assert_eq!(states, ["new", "unchanged", "new"]);
}

#[test]
fn turning_off_another_test_is_new_even_if_the_mark_is_the_same() {
    let modules: [Arc<dyn Module>; 1] = [Arc::new(Ignored)];
    let project = Project::with(&[("a.rs", "#[ignore]\nfn one() {}\nfn two() {}\n")]);
    project.write("a.rs", "fn one() {}\n#[ignore]\nfn two() {}\n");
    assert_eq!(project.found(&["--changes"], &modules), [("new".into(), "a.rs".into(), 2)]);
    project.write("a.rs", "fn two() {}\n");
    project.write("b.rs", "#[ignore]\nfn one() {}\n");
    assert_eq!(project.found(&["--changes"], &modules), [("unchanged".into(), "b.rs".into(), 1)]);
}

#[test]
fn a_module_can_compare_before_and_after() {
    let modules: [Arc<dyn Module>; 1] = [Arc::new(RemovedTests)];
    let body = "fn test_one()\nfn test_two()\nx\n";
    let project = Project::with(&[("a.rs", body), ("b.rs", "fn test_three()\n")]);
    project.write("a.rs", "fn test_one()\nx\n");
    project.write("c.rs", "fn test_two()\n");
    assert!(project.found(&["--changes"], &modules).is_empty());
    project.remove("c.rs");
    project.remove("b.rs");
    assert_eq!(
        project.found(&["--changes"], &modules),
        [("new".into(), "a.rs".into(), 2), ("new".into(), "b.rs".into(), 1)]
    );
    let out = project.check(&["--changes"], &modules).out;
    assert!(out.contains("-b.rs:1:1") && out.contains("versión anterior"), "{out}");
}

#[test]
fn the_same_change_always_gives_the_same_answer() {
    let project = Project::with(&[("a.txt", "a\nSECRET\n")]);
    for number in 0..30 {
        project.write(&format!("{number}.txt"), "x\nSECRET\ny\nSECRET\n");
    }
    let modules: [Arc<dyn Module>; 3] =
        [Arc::new(Ignored), Arc::new(Secrets(Severity::High)), Arc::new(RemovedTests)];
    let first = project.check(&["--changes", "--format=sarif"], &modules).out;
    for _ in 0..5 {
        assert_eq!(project.check(&["--changes", "--format=sarif"], &modules).out, first);
    }
}

#[test]
fn the_answer_is_in_the_language_asked_for() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("b.txt", "SECRET\n");
    let in_lang = |lang| project.check_with(&["--changes"], &secrets(), &quick(), lang).out;
    assert!(in_lang(Lang::Es).contains("1 aviso (1 alta). Bloquea."));
    assert!(in_lang(Lang::En).contains("1 finding (1 high). Blocking."));
    assert!(in_lang(Lang::En).contains("does not guarantee"));
}
