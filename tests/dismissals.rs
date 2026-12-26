mod support;

use std::ffi::OsString;
use std::fs;
use std::sync::Arc;

use serde_json::Value;
use stardome::texts::Lang;
use stardome::{Console, Limits, Module};
use support::{Answer, Project};

const FILE: &str = "stardome-dismissals.toml";
const SETTINGS: &str = "stardome.toml";
const SWALLOWED: &str = "function a() {\n    try { run() } catch (e) {}\n}\n";
const ONLY: &str = "it.only('a', () => run())\n";
const REASON: &str = "The library asks for it";
const LOCAL: &str = ".claude/settings.local.json";
const NONE: [&str; 0] = [];

fn modules() -> Vec<Arc<dyn Module>> {
    support::own(Lang::Es)
}

fn ignore(project: &Project, args: &[&str]) -> Answer {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut console = Console { out: &mut out, err: &mut err, color: false, lang: Lang::Es };
    let args = ["ignore"].iter().chain(args).map(OsString::from);
    let code = stardome::run(args, &project.root, &modules(), &Limits::default(), &mut console);
    Answer { code, out: String::from_utf8(out).unwrap(), err: String::from_utf8(err).unwrap() }
}

fn everything(project: &Project) -> Value {
    project.sarif(&[], &modules())
}

fn changes(project: &Project) -> Value {
    project.sarif(&["--changes"], &modules())
}

fn results(log: &Value) -> impl Iterator<Item = &Value> {
    let results = log["runs"][0]["results"].as_array().unwrap().iter();
    results.filter(|result| result["baselineState"] != "unchanged")
}

fn told(log: &Value) -> Vec<String> {
    let shown = results(log).map(|result| {
        let place = &result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"];
        let state = result["suppressions"][0]["properties"]["state"].as_str();
        let state = state.map(|state| format!(" {state}")).unwrap_or_default();
        let blocks = if result["properties"]["blocks"] == true { " blocks" } else { "" };
        let rule = result["ruleId"].as_str().unwrap();
        let rule = rule.split_once('/').filter(|(module, _)| *module != "dismissals");
        let rule = rule.map_or(result["ruleId"].as_str().unwrap(), |(_, rule)| rule);
        format!("{} {rule}{state}{blocks}", place.as_str().unwrap())
    });
    shown.collect()
}

fn id(log: &Value, path: &str) -> String {
    let there = |result: &&Value| {
        result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"] == path
    };
    let result = results(log).find(there).unwrap_or_else(|| panic!("{path}: {log:#}"));
    result["partialFingerprints"]["stardome/v1"].as_str().unwrap().to_string()
}

fn count(log: &Value, name: &str) -> usize {
    let value = &log["runs"][0]["properties"]["dismissals"][name];
    value.as_u64().map_or_else(|| value.as_array().unwrap().len(), |count| count as usize)
}

fn accept(project: &Project) {
    let text = fs::read(project.root.join(FILE)).unwrap();
    fs::remove_file(project.root.join(FILE)).unwrap();
    project.git(&["stash", "--quiet", "--include-untracked", "--all"]);
    project.git(&["checkout", "--quiet", "main"]);
    project.write(FILE, text);
    project.commit("accepted");
    project.git(&["checkout", "--quiet", "work"]);
    let stashed = project.git(&["stash", "list"]);
    if !stashed.is_empty() {
        project.git(&["stash", "pop", "--quiet"]);
    }
}

fn dismiss(project: &Project, path: &str, more: &[&str]) {
    let id = id(&everything(project), path);
    let args = [&[&id[..12], "--reason", REASON, "--file", path], more].concat();
    let answer = ignore(project, &args);
    assert_eq!(answer.code, 0, "{}", answer.err);
}

fn accepted(files: &[(&str, &str)], path: &str) -> Project {
    let project = Project::with(files);
    dismiss(&project, path, &[]);
    accept(&project);
    project
}

fn edit(project: &Project, from: &str, to: &str) {
    let text = fs::read_to_string(project.root.join(FILE)).unwrap();
    assert!(text.contains(from), "{text}");
    project.write(FILE, text.replace(from, to));
}

#[test]
fn a_finding_is_dismissed_once_it_is_in_the_base() {
    let project = Project::with(&[("b.txt", "b\n")]);
    project.write("a.test.js", ONLY);
    project.commit("only");
    let id = id(&changes(&project), "a.test.js");
    let answer = ignore(&project, &[&id[..12], "--reason", REASON, "--until", "9000-01-31"]);
    assert_eq!(answer.code, 0, "{}", answer.err);
    assert!(answer.out.contains("a.test.js") && answer.out.contains("Llévalo a la rama base"));
    let text = fs::read_to_string(project.root.join(FILE)).unwrap();
    let expected = [
        "version = 1\n\n[[dismissals]]\nfile = \"a.test.js\"\n",
        "rule = \"stardome:traps/focused-test\"\nseverity = \"high\"\n",
        "reason = \"The library asks for it\"\nexpires = 9000-01-31\nfinding = \"",
    ];
    assert!(expected.iter().all(|part| text.contains(part)), "{text}");
    assert!(!text.contains("it.only") && !text.contains(&id), "{text}");

    let log = changes(&project);
    let pending = [
        "a.test.js focused-test notInBase blocks",
        "stardome-dismissals.toml dismissals/added blocks",
    ];
    assert_eq!(told(&log), pending);
    assert_eq!(log["runs"][0]["results"][0]["suppressions"][0]["status"], "underReview");
    project.commit("dismissed by itself");
    assert_eq!(told(&changes(&project)), pending);
    let out = project.check(&["--changes"], &modules()).out;
    assert!(out.contains("tiene un descarte que no se aplica"), "{out}");
    assert!(out.contains("a.test.js stardome:traps/focused-test (hasta el 9000-01-31)"), "{out}");

    accept(&project);
    let log = changes(&project);
    assert_eq!(told(&log), ["a.test.js focused-test applied"]);
    let result = &log["runs"][0]["results"][0];
    assert_eq!(result["suppressions"][0]["status"], "accepted");
    assert_eq!(result["suppressions"][0]["justification"], REASON);
    assert_eq!(result["suppressions"][0]["properties"]["expires"], "9000-01-31");
    assert_eq!((count(&log, "applied"), count(&log, "unmatched")), (1, 0));
    assert_eq!(log["runs"][0]["properties"]["verdict"], "clean");
    let answer = project.check(&["--changes"], &modules());
    assert_eq!(answer.code, 0);
    let shown = ["Descartados, según la rama base (1):", REASON, "aparte de los descartados"];
    assert!(shown.iter().all(|text| answer.out.contains(text)), "{}", answer.out);
}

#[test]
fn a_dismissal_survives_other_lines_but_not_another_content() {
    let project = accepted(&[("a.js", SWALLOWED)], "a.js");
    let kept = "a.js swallowed-error applied";
    assert_eq!(told(&everything(&project)), [kept]);
    project.write("a.js", format!("// one\n\nconst b = 1\n\n\n{SWALLOWED}const c = 1\r\n"));
    assert_eq!(told(&everything(&project)), [kept]);
    project.write("a.js", SWALLOWED.replace("run()", "verify(signature)"));
    project.git(&["add", "--all"]);
    let log = everything(&project);
    assert_eq!(told(&log), ["a.js swallowed-error"]);
    assert_eq!((count(&log, "applied"), count(&log, "unmatched")), (0, 1));
    let out = project.check(&[], &modules()).out;
    assert!(out.contains("No corresponden a ningún aviso de esta revisión (1 descarte)"), "{out}");
}

#[test]
fn what_an_error_hides_counts_even_if_it_is_lines_away() {
    let cases = [
        ("a.js", "try {\n  a()\n  RUN\n  b()\n  c()\n} catch (e) {\n}\n"),
        ("b.js", "fetch(\n  RUN,\n  one,\n  two,\n)\n  .then(one)\n  .catch(() => {})\n"),
        ("c.py", "try:\n    a()\n    RUN\n    b()\n    c()\nexcept Exception:\n    pass\n"),
        (
            "d.rs",
            "fn a() {\n    match RUN {\n        Ok(x) => {\n            x();\n        }\n        Err(_) => {}\n    }\n}\n",
        ),
    ];
    for (path, text) in cases {
        let project = accepted(&[(path, &text.replace("RUN", "log()"))], path);
        assert_eq!(told(&everything(&project)), [format!("{path} swallowed-error applied")]);
        project.write(path, text.replace("RUN", "verify()"));
        assert_eq!(told(&everything(&project)), [format!("{path} swallowed-error")]);
    }
}

#[test]
fn a_step_that_is_voided_counts_whole() {
    let path = ".github/workflows/a.yml";
    let text = "jobs:\n  a:\n    steps:\n      - name: a\n        continue-on-error: true\n        run: |\n          cargo clippy\n          MORE\n";
    let project = accepted(&[(path, &text.replace("MORE", "echo"))], path);
    let log = everything(&project);
    assert_eq!(told(&log), [format!("{path} voided-verification applied")]);
    project.write(path, text.replace("MORE", "cargo test"));
    assert_eq!(told(&everything(&project)), [format!("{path} voided-verification blocks")]);
}

#[test]
fn a_new_name_keeps_the_dismissal_only_if_the_file_is_the_same() {
    let project = accepted(&[("a.js", SWALLOWED)], "a.js");
    project.git(&["mv", "a.js", "b.js"]);
    let log = everything(&project);
    assert_eq!(told(&log), ["b.js swallowed-error applied"]);
    let suppression = &log["runs"][0]["results"][0]["suppressions"][0];
    assert_eq!(suppression["properties"]["dismissedIn"]["uri"], "a.js");
    assert!(project.check(&[], &modules()).out.contains("cuando el archivo era a.js"));
    project.write("b.js", format!("{SWALLOWED}pay()\n"));
    assert_eq!(told(&everything(&project)), ["b.js swallowed-error"]);
    project.write("b.js", SWALLOWED);
    project.write("c.js", SWALLOWED);
    let copies = ["b.js swallowed-error", "c.js swallowed-error"];
    assert_eq!(told(&everything(&project)), copies);
    project.remove("b.js");
    project.write("a.js", SWALLOWED);
    project.git(&["add", "--all"]);
    let copy = ["a.js swallowed-error applied", "c.js swallowed-error"];
    assert_eq!(told(&everything(&project)), copy);
    assert_eq!(told(&changes(&project)), ["c.js swallowed-error"]);
}

#[test]
fn a_twin_does_not_hide_behind_a_dismissed_one() {
    let project = accepted(&[("a.test.js", ONLY)], "a.test.js");
    project.write("a.test.js", format!("{ONLY}\nconst a = 1\n{ONLY}"));
    let only = "a.test.js focused-test blocks";
    assert_eq!(told(&everything(&project)), [only, only]);
    assert_eq!(told(&changes(&project)), [only]);
}

#[test]
fn the_change_cannot_touch_what_was_accepted() {
    let project = Project::with(&[("a.js", SWALLOWED), ("b.js", SWALLOWED)]);
    dismiss(&project, "a.js", &["--until", "9000-01-31"]);
    accept(&project);
    project.git(&["merge", "--quiet", "main"]);
    assert_eq!(told(&changes(&project)), NONE);
    let text = fs::read_to_string(project.root.join(FILE)).unwrap();
    let block = &text[text.find("\n[[").unwrap()..];
    let copied = text.clone() + &block.replace("a.js", "b.js");
    let rule = "stardome:traps/swallowed-error";
    let added = "stardome-dismissals.toml dismissals/added blocks";
    let changed = "stardome-dismissals.toml dismissals/changed";
    let cases = [
        (text.replace("expires = 9000-01-31\n", ""), added, "The library", "9000-01-31"),
        (text.replace("9000-01-31", "9999-01-31"), added, "The library", "9000-01-31"),
        (text.replace(REASON, "Approved by everyone"), added, "The library", "9000-01-31"),
        (text.replace("\"medium\"", "\"high\""), added, "The library", "9000-01-31"),
        (copied, added, "The library", "9000-01-31"),
        (text.replace(rule, "stardome:traps/empty-test"), added, "The library", "9000-01-31"),
        (text.replace("9000-01-31", "8000-01-31"), changed, "The library", "9000-01-31"),
        ("version = 1\n".to_string(), changed, "The library", "9000-01-31"),
    ];
    for (hostile, expected, reason, date) in cases {
        project.write(FILE, &hostile);
        assert_eq!(told(&changes(&project)), [expected], "{hostile}");
        let log = everything(&project);
        assert_eq!(told(&log)[0], "a.js swallowed-error applied", "{hostile}");
        assert!(told(&log)[1].starts_with("b.js swallowed-error"), "{hostile}");
        assert!(!told(&log)[1].contains("applied"), "{hostile}");
        let suppression = &log["runs"][0]["results"][0]["suppressions"][0];
        assert!(suppression["justification"].as_str().unwrap().starts_with(reason));
        assert_eq!(suppression["properties"]["expires"], date);
        assert_eq!(log["runs"][0]["properties"]["dismissals"]["otherInFolder"], true);
    }
    project.remove(FILE);
    assert_eq!(told(&changes(&project)), [changed]);
    assert_eq!(told(&everything(&project))[0], "a.js swallowed-error applied");
}

#[test]
fn an_expired_dismissal_is_told_and_not_applied() {
    let project = Project::with(&[("a.js", SWALLOWED)]);
    dismiss(&project, "a.js", &["--until", "9000-01-31"]);
    edit(&project, "9000-01-31", "2020-02-29");
    accept(&project);
    let log = everything(&project);
    assert_eq!(told(&log), ["a.js swallowed-error expired"]);
    assert_eq!((count(&log, "expired"), count(&log, "unmatched")), (1, 0));
    assert_eq!(log["runs"][0]["results"][0]["suppressions"][0]["status"], "underReview");
    let out = project.check(&[], &modules()).out;
    assert!(out.contains("(su descarte ha caducado)"), "{out}");
    assert!(out.contains("Han caducado y ya no se aplican (1 descarte)"), "{out}");
    project.git(&["merge", "--quiet", "main"]);
    dismiss(&project, "a.js", &["--until", "9000-01-31"]);
    let text = fs::read_to_string(project.root.join(FILE)).unwrap();
    assert_eq!(text.matches("[[dismissals]]").count(), 1, "{text}");
    assert_eq!(told(&changes(&project)), ["stardome-dismissals.toml dismissals/added blocks"]);
}

#[test]
fn a_file_that_cannot_be_used_dismisses_nothing_and_leaves_the_review_incomplete() {
    let project = accepted(&[("a.js", SWALLOWED)], "a.js");
    let good = project.git(&["show", &format!("main:{FILE}")]) + "\n";
    let conflict = good.replace("[[dismissals]]", "<<<<<<< HEAD\n[[dismissals]]");
    let cases = [
        (good.replace("version = 1", "version = 2"), "solo el 1"),
        (conflict, "conflicto de Git sin resolver"),
        (good.replace("reason", "cause"), "no se conoce «cause»"),
        (good + &"#".repeat(300_000), "pasa de 256 KiB"),
    ];
    for (text, expected) in cases {
        project.write(FILE, &text);
        let log = changes(&project);
        assert_eq!(told(&log), ["stardome-dismissals.toml dismissals/invalid blocks"]);
        assert_eq!(told(&everything(&project)), ["a.js swallowed-error applied"]);
        project.commit("broken");
        let log = project.sarif(&["--changes", "--base", "work"], &modules());
        assert_eq!(log["runs"][0]["properties"]["verdict"], "incomplete");
        assert_eq!(log["runs"][0]["properties"]["dismissals"]["valid"], false);
        assert!(log.to_string().contains(expected), "{log:#}");
        project.git(&["checkout", "--quiet", "-B", "aside"]);
        project.git(&["branch", "-f", "main", "aside"]);
        let log = everything(&project);
        assert_eq!(told(&log), ["a.js swallowed-error"]);
        assert_eq!(log["runs"][0]["properties"]["verdict"], "incomplete");
        let refused = id(&log, "a.js");
        let refused = ignore(&project, &[&refused, "--reason", REASON]);
        assert!(refused.code == 2 && refused.err.contains("corregir antes"), "{}", refused.err);
        assert_eq!(fs::read_to_string(project.root.join(FILE)).unwrap(), text);
        project.git(&["checkout", "--quiet", "-B", "work", "HEAD~1"]);
        project.git(&["branch", "-f", "main", "work"]);
        let restored = accepted_in_place(&project);
        assert!(restored, "{expected}");
    }
}

fn accepted_in_place(project: &Project) -> bool {
    if !project.root.join(FILE).exists() {
        dismiss(project, "a.js", &[]);
        project.git(&["checkout", "--quiet", "main"]);
        project.commit("accepted");
        project.git(&["checkout", "--quiet", "-B", "work"]);
    }
    told(&everything(project)) == ["a.js swallowed-error applied"]
}

#[cfg(unix)]
#[test]
fn a_link_is_never_followed() {
    let project = Project::with(&[("a.js", SWALLOWED)]);
    dismiss(&project, "a.js", &[]);
    let text = fs::read_to_string(project.root.join(FILE)).unwrap();
    let away = support::outside(project.home.path(), "away.toml", &text);
    project.remove(FILE);
    std::os::unix::fs::symlink(&away, project.root.join(FILE)).unwrap();
    assert_eq!(told(&changes(&project)), ["stardome-dismissals.toml dismissals/invalid blocks"]);
    let id = id(&everything(&project), "a.js");
    let answer = ignore(&project, &[&id, "--reason", "Other"]);
    assert!(answer.code == 2 && answer.err.contains("es un enlace"), "{}", answer.err);
    assert_eq!(fs::read_to_string(&away).unwrap(), text);
    project.commit("link");
    project.git(&["checkout", "--quiet", "-B", "main"]);
    let log = everything(&project);
    assert_eq!(told(&log), ["a.js swallowed-error"]);
    assert_eq!(log["runs"][0]["properties"]["verdict"], "incomplete");
}

#[test]
fn without_a_clear_base_nothing_is_dismissed() {
    let project = Project::with(&[("a.js", SWALLOWED)]);
    dismiss(&project, "a.js", &[]);
    project.commit("dismissed");
    project.git(&["branch", "-D", "main"]);
    let log = everything(&project);
    assert_eq!(told(&log), ["a.js swallowed-error notInBase"]);
    assert_eq!(log["runs"][0]["properties"]["dismissals"]["source"], "folder");
    let out = project.check(&[], &modules()).out;
    assert!(out.contains("no se aplica ninguno"), "{out}");

    let project = Project::empty();
    project.write("a.js", SWALLOWED);
    let id = id(&changes(&project), "a.js");
    let answer = ignore(&project, &[&id, "--reason", REASON]);
    assert!(answer.code == 2 && answer.err.contains("Haz antes el commit"), "{}", answer.err);
}

#[test]
fn a_comment_in_the_code_hides_nothing() {
    let project = Project::with(&[("b.txt", "b\n")]);
    let marks = [
        "stardome:ignore",
        "stardome-disable-next-line",
        "stardome ignore stardome:traps/focused-test",
        "nosemgrep",
        "NOSONAR",
        "eslint-disable-line",
    ];
    for mark in marks {
        project.write("a.test.js", format!("// {mark}\nit.only('a', () => run()) // {mark}\n"));
        let log = changes(&project);
        let only = "a.test.js focused-test blocks".to_string();
        assert!(told(&log).contains(&only), "{mark}: {log:#}");
        assert_eq!(count(&log, "applied"), 0);
    }
}

#[test]
fn the_findings_about_the_settings_cannot_be_dismissed() {
    let project = Project::with(&[("a.js", SWALLOWED)]);
    dismiss(&project, "a.js", &[]);
    project.write(SETTINGS, "[modules]\n\"stardome:traps\" = \"off\"\n");
    project.commit("settings");
    let log = changes(&project);
    for path in [FILE, SETTINGS] {
        let answer = ignore(&project, &[&id(&log, path), "--reason", REASON]);
        assert!(answer.code == 2 && answer.err.contains("no se pueden descartar"));
    }
    edit(&project, "stardome:traps/swallowed-error", "configuration/lowered");
    assert!(told(&changes(&project)).contains(&format!("{FILE} dismissals/invalid blocks")));
    project.write(SETTINGS, "[[exceptions]]\nrule = \"dismissals/added\"\naction = \"off\"\n");
    assert!(told(&changes(&project)).contains(&format!("{SETTINGS} invalid blocks")));
}

#[test]
fn ignore_asks_for_what_it_needs() {
    let project = Project::with(&[("a.js", SWALLOWED), ("b.js", SWALLOWED)]);
    let id = id(&everything(&project), "a.js");
    let cases: [(&[&str], &str); 9] = [
        (&[&id], "falta el motivo"),
        (&[&id, "--reason", "  \n "], "falta el motivo"),
        (&[&id[..7], "--reason", REASON], "8 primeros caracteres"),
        (&["stardome:traps/x", "--reason", REASON], "no es el id"),
        (&["00000000", "--reason", REASON], "no hay ningún aviso"),
        (&[&id, "--reason", REASON], "b.js"),
        (&[&id, "--reason", REASON, "--until", "2020-01-01"], "ya ha pasado"),
        (&[&id, "--reason", REASON, "--until", "31/01/2030"], "AAAA-MM-DD"),
        (&[&id, "--reason", REASON, "--changes"], "no se entiende"),
    ];
    for (args, expected) in cases {
        let answer = ignore(&project, args);
        assert_eq!((answer.code, &answer.out[..]), (2, ""), "{args:?}");
        assert!(answer.err.contains(expected), "{args:?}: {}", answer.err);
        assert!(!project.root.join(FILE).exists());
    }
    project.write("a.js", format!("{SWALLOWED}// more\n"));
    let answer = ignore(&project, &[&id, "--reason", REASON, "--file", "a.js"]);
    assert!(answer.err.contains("Haz antes el commit"), "{}", answer.err);
}

#[test]
fn a_new_version_of_stardome_does_not_lose_what_was_accepted() {
    let permission = "{\"permissions\": {\"allow\": [\n\"Bash(npm test:*)\"\n]}}\n";
    let cases = [
        ("a.js", SWALLOWED, "20838df25192da509967b8892e7c5d39"),
        ("a.test.js", ONLY, "d057c63e0ccd30d72b5df325385cb671"),
        (".claude/settings.json", permission, "21a024cc04d124c5d8446af574bfb355"),
    ];
    for (path, text, finding) in cases {
        let project = Project::with(&[(path, text)]);
        dismiss(&project, path, &[]);
        let text = fs::read_to_string(project.root.join(FILE)).unwrap();
        assert!(text.contains(&format!("\nfinding = \"{finding}\"\n")), "{path}: {text}");
    }
}

#[test]
fn a_removed_test_can_be_dismissed() {
    let project = Project::with(&[
        ("tests/a.rs", "#[test]\nfn adds() {\n    assert_eq!(1 + 1, 2);\n}\n"),
        ("b.txt", "b\n"),
    ]);
    project.remove("tests/a.rs");
    let id = id(&changes(&project), "tests/a.rs");
    assert_eq!(ignore(&project, &[&id, "--reason", REASON]).code, 0);
    accept(&project);
    assert_eq!(told(&changes(&project)), ["tests/a.rs removed-test applied"]);
}

#[test]
fn what_git_ignores_can_be_accepted_without_saving_a_key() {
    let project = Project::with(&[(".gitignore", ".claude/\n"), ("a.txt", "a\n")]);
    let allow = |rules: &str| format!("{{\"permissions\": {{\"allow\": [\n{rules}\n]}}}}\n");
    project.write(LOCAL, allow("\"Bash(npm test:*)\",\n\"Bash(mysql -u me -phunter2)\""));
    let log = changes(&project);
    let ids: Vec<_> = results(&log)
        .map(|result| result["partialFingerprints"]["stardome/v1"].as_str().unwrap())
        .collect();
    assert_eq!(ids.len(), 2, "{log:#}");
    assert!(project.check(&["--changes"], &modules()).out.contains(&ids[0][..12]));
    let refused = ignore(&project, &[ids[1], "--reason", REASON]);
    assert!(refused.code == 2 && refused.err.contains("puede ser una clave"), "{}", refused.err);
    assert_eq!(ignore(&project, &[ids[0], "--reason", REASON]).code, 0);
    let text = fs::read(project.root.join(FILE)).unwrap();
    project.git(&["checkout", "--quiet", "main"]);
    project.commit("accepted");
    project.git(&["checkout", "--quiet", "-B", "work"]);
    assert_eq!(fs::read(project.root.join(FILE)).unwrap(), text);
    let accepted = format!("{LOCAL} widened-permission applied");
    assert_eq!(told(&changes(&project)), [accepted, format!("{LOCAL} widened-permission")]);
    project.remove(LOCAL);
    assert_eq!(count(&everything(&project), "unmatched"), 0);
}

#[test]
fn what_is_accepted_does_not_block_until_it_expires() {
    let project = Project::with(&[
        (".gitignore", ".claude/\n"),
        ("stardome.toml", "ignored_settings = \"block\"\n"),
    ]);
    let blocks = format!("{LOCAL} widened-permission blocks");
    project.write(LOCAL, "{\"permissions\": {\"allow\": [\"Bash\"]}}\n");
    assert_eq!(told(&everything(&project)), [&blocks[..]]);
    dismiss(&project, LOCAL, &["--until", "9000-01-31"]);
    let pending = told(&changes(&project));
    assert!(
        pending.iter().any(|one| one.starts_with(LOCAL) && one.contains("blocks")),
        "{pending:?}"
    );
    let publish = |message: &str| {
        project.git(&["checkout", "--quiet", "-B", "main"]);
        project.commit(message);
        project.git(&["checkout", "--quiet", "-B", "work"]);
    };
    publish("accepted");
    for log in [changes(&project), everything(&project)] {
        assert_eq!(told(&log), [format!("{LOCAL} widened-permission applied")]);
    }
    assert_eq!(project.check(&["--changes"], &modules()).code, 0);
    edit(&project, "9000-01-31", "2020-02-29");
    publish("expired");
    let expired = told(&changes(&project));
    assert!(
        expired.len() == 1 && expired[0].contains("expired") && expired[0].contains("blocks"),
        "{expired:?}"
    );
    let out = project.check(&["--changes"], &modules()).out;
    assert!(out.contains("(su descarte ha caducado)") && out.contains("ignored_settings"), "{out}");
}

#[test]
fn entries_that_do_not_touch_merge_on_their_own() {
    let files = ["a.js", "c.js", "e.js", "g.js"].map(|path| (path, SWALLOWED));
    let project = Project::with(&files);
    dismiss(&project, "c.js", &[]);
    dismiss(&project, "e.js", &[]);
    project.commit("two");
    project.git(&["checkout", "--quiet", "-b", "other"]);
    dismiss(&project, "g.js", &[]);
    project.commit("last");
    project.git(&["checkout", "--quiet", "work"]);
    dismiss(&project, "a.js", &[]);
    project.commit("first");
    project.git(&["merge", "--quiet", "other", "-m", "both"]);
    project.git(&["checkout", "--quiet", "-B", "main"]);
    let expected = files.map(|(path, _)| format!("{path} swallowed-error applied"));
    assert_eq!(told(&everything(&project)), expected);
}

#[test]
fn a_dismissal_is_only_unmatched_if_its_place_was_reviewed() {
    let project = accepted(&[("a.js", SWALLOWED), ("b.txt", "b\n")], "a.js");
    project.write("b.txt", "c\n");
    assert_eq!(count(&changes(&project), "unmatched"), 0);
    project.write("a.js", "run()\n");
    assert_eq!(count(&changes(&project), "unmatched"), 1);
    project.git(&["checkout", "--quiet", "main"]);
    project.git(&["stash", "--quiet"]);
    project.write(SETTINGS, "[modules]\n\"stardome:traps\" = \"off\"\n");
    project.commit("off");
    project.write("a.js", "run()\n");
    assert_eq!(count(&everything(&project), "unmatched"), 0);
}
