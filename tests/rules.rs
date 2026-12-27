mod support;

use std::ffi::OsString;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::Value;
use stardome::texts::Lang;
use stardome::{Console, Limits};
use support::{Answer, Project, own, validate};

const FILE: &str = "stardome.toml";
const NO_HTTP: &str = "\
[[rules]]
id = \"no-http\"
text = \"http://\"
in = \"src/**\"
severity = \"high\"
message = \"Use https for connections\"
fix = \"Write https:// instead\"
bad = \"get('http://a.example')\"
good = [\"get('https://a.example')\", \"http\"]
";
const LOGIN: &str = "\
[[rules]]
id = \"keep-login\"
pattern = '^@require_\\w+\\(.*\\)$'
when = \"removed\"
severity = \"high\"
message = \"Every view asks for a login\"
";
const LICENSE: &str = "\
[[rules]]
id = \"license\"
text = \"SPDX-License-Identifier\"
when = \"missing\"
in = [\"src/**/*.js\", \"lib\"]
message = \"Every file says its license\"
";

fn run(args: &[&str], folder: &Path, lang: Lang, limits: &Limits) -> Answer {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut console = Console { out: &mut out, err: &mut err, color: false, lang };
    let args = args.iter().map(OsString::from);
    let code = stardome::run(args, folder, &own(lang), limits, &mut console);
    Answer { code, out: String::from_utf8(out).unwrap(), err: String::from_utf8(err).unwrap() }
}

fn order(project: &Project, args: &[&str]) -> Answer {
    run(args, &project.root, Lang::En, &Limits::default())
}

fn log(project: &Project, args: &[&str]) -> Value {
    let args = [&["check"], args, &["--format", "sarif"]].concat();
    let log = serde_json::from_str(&order(project, &args).out).unwrap();
    validate(&log);
    log
}

fn told(project: &Project, args: &[&str]) -> Vec<String> {
    let log = log(project, args);
    let results = log["runs"][0]["results"].as_array().unwrap().iter();
    let new = results.filter(|one| {
        let is_known = one["baselineState"] == "unchanged";
        let is_dismissed = one["suppressions"][0]["status"] == "accepted";
        !is_known && !is_dismissed
    });
    let shown = new.map(|one| {
        let place = &one["locations"][0]["physicalLocation"];
        let line = place["region"]["startLine"].as_u64().unwrap_or(0);
        let rule = one["ruleId"].as_str().unwrap().trim_start_matches("rules/");
        let blocks = if one["properties"]["blocks"] == true { " blocks" } else { "" };
        format!("{}:{line} {rule}{blocks}", place["artifactLocation"]["uri"].as_str().unwrap())
    });
    shown.collect()
}

fn changes(project: &Project) -> Vec<String> {
    told(project, &["--changes"])
}

#[test]
fn a_text_is_reported_only_when_it_is_new_and_in_its_place() {
    let project = Project::with(&[
        (FILE, NO_HTTP),
        ("src/a.js", "get('http://old.example')\nlast()\n"),
        ("docs/a.md", "x\n"),
    ]);
    project.write("docs/a.md", "http://docs.example\n");
    project.write("src/a.js", "first()\nget('http://old.example')\nlast()\n");
    assert!(changes(&project).is_empty());
    project.write("src/a.js", "get('http://old.example', 3)\nlast()\n");
    assert!(changes(&project).is_empty());
    project.write("src/a.js", "get('http://old.example', 'http://new.example')\nlast()\n");
    assert_eq!(changes(&project), ["src/a.js:1 no-http blocks"]);
    project.write("src/a.js", "get('http://old.example')\nget('http://new.example')\nlast()\n");
    assert_eq!(changes(&project), ["src/a.js:2 no-http blocks"]);
    assert_eq!(told(&project, &[]).len(), 2);
    let answer = order(&project, &["check", "--changes"]);
    assert_eq!(answer.code, 1);
    assert!(answer.out.contains("Rule of this project: Use https for connections"));
    assert!(answer.out.contains("Write https:// instead"));
}

#[test]
fn what_a_rule_protects_is_reported_when_it_goes_away() {
    let view = "@require_login()\ndef view():\n    pass\n";
    let other = "@require_role('admin')\ndef other():\n    pass\n";
    let project = Project::with(&[
        (FILE, LOGIN),
        ("a.py", &format!("{view}\n\n{other}")),
        ("b.py", view),
        ("c.py", "x = 1\n"),
    ]);
    project.write("a.py", format!("{other}\n\n{view}"));
    assert!(changes(&project).is_empty());
    project.write("a.py", format!("{view}\n\n@require_role('owner')\ndef other():\n    pass\n"));
    assert!(changes(&project).is_empty());
    project.write("a.py", view);
    project.write("c.py", format!("x = 1\n{other}"));
    assert!(changes(&project).is_empty());
    project.write("c.py", "x = 1\n");
    assert_eq!(changes(&project), ["a.py:6 keep-login blocks"]);
    project.write("a.py", format!("{view}\n\n{other}"));
    project.remove("b.py");
    assert_eq!(changes(&project), ["b.py:1 keep-login blocks"]);
    let answer = order(&project, &["check", "--changes", "--format", "summary"]);
    let summary: Value = serde_json::from_str(&answer.out).unwrap();
    assert_eq!(summary["findings"][0]["places"][0]["removed"], true);
    assert!(told(&project, &[]).is_empty());
}

#[test]
fn a_file_that_lacks_something_is_reported_once() {
    let project = Project::with(&[
        (FILE, LICENSE),
        ("src/old.js", "old()\nmore()\n"),
        ("src/good.js", "// SPDX-License-Identifier: MIT\ngood()\n"),
    ]);
    project.write("src/old.js", "old()\nless()\n");
    project.write("src/deep/new.js", "// SPDX-License-Identifier: MIT\n");
    project.write("src/new.css", "a {}\n");
    project.write("lib/picture.bin", b"\0\0\0");
    assert!(changes(&project).is_empty());
    project.write("src/good.js", "good()\n");
    project.write("src/deep/new.js", "new()\n");
    project.write("lib/any.txt", "text\n");
    let expected = ["lib/any.txt:1 license", "src/deep/new.js:1 license", "src/good.js:1 license"];
    assert_eq!(changes(&project), expected);
    assert_eq!(told(&project, &[]).len(), 4);
}

#[test]
fn only_the_rules_of_the_base_branch_count() {
    let project = Project::with(&[(FILE, NO_HTTP), ("src/a.js", "a()\n")]);
    project.write("src/a.js", "get('http://a.example')\n");
    let mine = "src/a.js:1 no-http blocks";
    let lowered =
        |line| vec![mine.to_string(), format!("{FILE}:{line} configuration/lowered blocks")];
    let changed = |line| vec![mine.to_string(), format!("{FILE}:{line} configuration/changed")];
    let cases = [
        ("", lowered(0)),
        (&NO_HTTP.replace("http://\"", "http://never\""), lowered(3)),
        (&NO_HTTP.replace("src/**", "src/other/**"), lowered(4)),
        (&NO_HTTP.replace("\"high\"", "\"low\""), lowered(5)),
        (&NO_HTTP.replace("no-http", "not-http"), lowered(2)),
        (&format!("{NO_HTTP}when = \"removed\"\n"), lowered(10)),
        (&format!("{NO_HTTP}\n[modules]\nrules = \"warn\"\n"), lowered(10)),
        (&NO_HTTP.replace("in = \"src/**\"\n", ""), changed(0)),
        (&NO_HTTP.replace("\"src/**\"", "[\"src/**\", \"lib\"]"), changed(4)),
        (&format!("{NO_HTTP}\n{LOGIN}"), changed(10)),
    ];
    for (text, expected) in cases {
        project.write(FILE, text);
        assert_eq!(changes(&project), expected, "{text}");
    }
    project.write(FILE, "");
    let answer = order(&project, &["check", "--changes"]);
    assert!(answer.out.contains("your own rule rules/no-http is gone"), "{}", answer.out);
}

#[test]
fn a_rule_with_a_mistake_never_looks_like_no_findings() {
    let rule = |more: &str| format!("[[rules]]\nid = \"a\"\nmessage = \"m\"\n{more}");
    let cases = [
        (rule("pattern = \"(\""), "line 4", "unclosed group"),
        (rule("pattern = '(?=a)'"), "line 4", "look-around"),
        (rule("pattern = '(a)\\1'"), "line 4", "backreferences"),
        (rule("pattern = '((a{100}){100}){100}'"), "line 4", "too large"),
        (rule("pattern = 'a*'"), "line 4", "empty text"),
        (rule("text = \"\""), "line 4", "empty text"),
        (rule("text = 3"), "line 4", "must be a text in quotes"),
        (rule("text = \"a\"\npattern = \"a\""), "line 2", "keep only one"),
        (rule(""), "line 2", "needs \"text\" or \"pattern\""),
        (rule("text = \"a\"\nwhen = \"new\""), "line 5", "\"added\", \"removed\" or"),
        (rule("text = \"a\"\nseverity = \"urgent\""), "line 5", "there is no \"urgent\""),
        (rule("text = \"a\"\nin = \"../a\""), "line 5", "not valid as a folder"),
        (rule("text = \"a\"\nin = [1]"), "line 5", "a list of them"),
        (rule("text = \"a\"\nfind = \"b\""), "line 5", "\"find\" is not known"),
        (rule(&format!("text = \"{}\"", "a".repeat(1001))), "line 4", "longer than 1000"),
        (
            rule("text = \"a\"\n[[rules]]\nid = \"a\"\ntext = \"b\"\nmessage = \"m\""),
            "line 6",
            "another rule",
        ),
        ("[[rules]]\nid = \"No http\"\ntext = \"a\"\nmessage = \"m\"".into(), "line 2", "as an id"),
        ("[[rules]]\ntext = \"a\"\nmessage = \"m\"".into(), "line 2", "\"id\" is missing"),
        ("[[rules]]\nid = \"a\"\ntext = \"a\"".into(), "line 2", "\"message\" is missing"),
        ("[rules]\nid = \"a\"".into(), "line 1", "under its own [[rules]]"),
        ("[[rules]]\nid = \"a\"\n".repeat(101), "line 1", "more than 100 rules"),
        (
            format!(
                "{}\n[[exceptions]]\nrule = \"rules/b\"\naction = \"off\"",
                rule("text = \"a\"")
            ),
            "line 6",
            "no \"rules/b\" rule",
        ),
    ];
    for (text, line, expected) in cases {
        let project = Project::with(&[(FILE, &text), ("a.txt", "a\n")]);
        let answer = order(&project, &["test"]);
        assert_eq!((answer.code, &answer.out[..]), (2, ""), "{text}");
        assert!(answer.err.contains(line) && answer.err.contains(expected), "{}", answer.err);
        project.write("a.txt", "b\n");
        let answer = order(&project, &["check", "--changes"]);
        assert_eq!(answer.code, 3, "{text}\n{}", answer.out);
        assert!(answer.out.contains(line) && answer.out.contains(expected), "{}", answer.out);
    }
}

#[test]
fn an_expression_goes_line_by_line_and_knows_letters() {
    let text = "[[rules]]\nid = \"todo\"\npattern = '^\\w+: pending$'\nmessage = \"m\"\n";
    let project = Project::with(&[(FILE, text), ("a.txt", "x\n")]);
    project.write("a.txt", "x\r\nseñal: pending\r\nseñal: pending later\r\n");
    assert_eq!(changes(&project), ["a.txt:2 todo"]);
}

#[test]
fn examples_say_whether_each_rule_works() {
    let project = Project::empty();
    let answer = order(&project, &["test"]);
    assert_eq!(answer.code, 0);
    assert!(answer.out.contains("There are no rules"), "{}", answer.out);
    let examples = "bad = \"a()\"\ngood = \"// SPDX-License-Identifier: MIT\"\n";
    project.write(FILE, format!("{NO_HTTP}\n{LOGIN}\n{LICENSE}{examples}"));
    let answer = order(&project, &["test"]);
    assert_eq!(answer.code, 0, "{}{}", answer.out, answer.err);
    let expected = "\
rules/no-http: right (examples: 3)
rules/keep-login: no examples
rules/license: right (examples: 2)

Right: 2. Failing: 0. Without examples: 1.
";
    assert_eq!(answer.out, expected);
    project.write(FILE, NO_HTTP.replace("text = \"http://\"", "text = \"https://\""));
    let answer = order(&project, &["test"]);
    assert_eq!(answer.code, 1);
    let expected = "\
rules/no-http: fails
  it does not report example 1 of \"bad\": get('http://a.example')
  it reports example 1 of \"good\": get('https://a.example')

Right: 0. Failing: 1. Without examples: 0.
";
    assert_eq!(answer.out, expected);
}

#[test]
fn its_findings_are_like_the_rest() {
    let project = Project::with(&[(FILE, NO_HTTP), ("src/a.js", "a()\n")]);
    project.write("src/a.js", "get('http://a.example')\n");
    project.commit("change");
    let answer = order(&project, &["check", "--changes", "--format", "summary"]);
    let summary: Value = serde_json::from_str(&answer.out).unwrap();
    let finding = &summary["findings"][0];
    assert_eq!(finding["rule"], "rules/no-http");
    assert_eq!(finding["name"], "No http");
    assert_eq!((&finding["severity"], &finding["blocks"]), (&"high".into(), &true.into()));
    assert_eq!(finding["places"][0]["column"], 6);

    let answer = order(&project, &["explain", "rules/no-http"]);
    assert_eq!(answer.code, 0);
    for part in ["Rule of this project", "the text http:// appears", "src/**", "high"] {
        assert!(answer.out.contains(part), "{}", answer.out);
    }
    assert!(order(&project, &["explain", "rules/x"]).err.contains("rules/no-http"));

    let settings: Value = serde_json::from_str(&order(&project, &["settings"]).out).unwrap();
    let modules = settings["modules"].as_array().unwrap();
    let own = modules.iter().find(|one| one["name"] == "rules").unwrap();
    assert_eq!((&own["title"], &own["action"]), (&"Project rules".into(), &"block".into()));

    let id = finding["places"][0]["id"].as_str().unwrap();
    let answer = order(&project, &["ignore", id, "--reason", "It is a local address"]);
    assert_eq!(answer.code, 0, "{}", answer.err);
    let accept = || {
        project.git(&["branch", "keep"]);
        project.git(&["checkout", "--quiet", "main"]);
        project.git(&["checkout", "--quiet", "keep", "--", "stardome-dismissals.toml", FILE]);
        project.commit("accepted");
        project.git(&["checkout", "--quiet", "work"]);
        project.git(&["branch", "--quiet", "-D", "keep"]);
    };
    project.commit("dismissed");
    assert!(changes(&project).contains(&"src/a.js:1 no-http blocks".to_string()));
    accept();
    assert!(!changes(&project).iter().any(|one| one.contains("no-http")));
    project.write(FILE, NO_HTTP.replace("http://\"\n", "http:\"\n"));
    project.commit("another rule");
    accept();
    assert_eq!(changes(&project)[0], "src/a.js:1 no-http blocks");
}

#[test]
fn levels_and_exceptions_apply_to_them() {
    let exception = |more: &str| format!("\n[[exceptions]]\n{more}\n");
    let cases = [
        ("\n[modules]\nrules = \"warn\"\n".to_string(), vec!["src/a.js:1 no-http"]),
        ("\n[modules]\nrules = \"off\"\n".to_string(), vec![]),
        (exception("rule = \"rules/no-http\"\nin = \"src/a.js\"\naction = \"off\""), vec![]),
        (exception("rule = \"rules/no-http\"\naction = \"warn\""), vec!["src/a.js:1 no-http"]),
        (exception("module = \"rules\"\nin = \"src\"\naction = \"off\""), vec![]),
        (
            format!(
                "\n[modules]\nrules = \"off\"\n{}",
                exception("rule = \"rules/no-http\"\naction = \"block\"")
            ),
            vec!["src/a.js:1 no-http blocks"],
        ),
    ];
    for (more, expected) in cases {
        let project = Project::with(&[(FILE, &format!("{NO_HTTP}{more}")), ("src/a.js", "a()\n")]);
        project.write("src/a.js", "get('http://a.example')\n");
        assert_eq!(changes(&project), expected, "{more}");
    }
    let project = Project::with(&[(FILE, NO_HTTP)]);
    assert_eq!(order(&project, &["set", "rules", "warn"]).code, 0);
    assert!(std::fs::read_to_string(project.root.join(FILE)).unwrap().contains("rules = \"warn\""));
}

#[test]
fn the_default_settings_cannot_have_rules() {
    let project = Project::with(&[("a.txt", "a\n")]);
    let place = support::outside(project.home.path(), "settings.toml", NO_HTTP);
    let limits = Limits { defaults: Some(place), ..Limits::default() };
    let answer = run(&["check", "--changes"], &project.root, Lang::En, &limits);
    assert_eq!(answer.code, 3);
    assert!(answer.out.contains("your own rules go in the stardome.toml"), "{}", answer.out);
}

#[test]
fn a_hostile_rule_cannot_block_the_review_or_the_terminal() {
    let slow =
        "[[rules]]\nid = \"slow\"\npattern = '(a|a?)+[^z]*z|(\\w+\\s?)+\\bz|a'\nmessage = \"m\"\n";
    let project = Project::with(&[(FILE, slow), ("a.txt", "x\n")]);
    project.write("a.txt", "añ".repeat(2 << 20));
    let limits = Limits { module: Duration::from_secs(1), ..Limits::default() };
    let start = Instant::now();
    let answer = run(&["check", "--changes"], &project.root, Lang::En, &limits);
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
    assert_eq!(answer.code, 3, "{}", answer.out);

    let deceit =
        "[[rules]]\nid = \"x\"\ntext = \"a\"\nmessage = \"\\u001b[2Jfine\\u202e\\nno findings\"\n";
    let project = Project::with(&[(FILE, deceit), ("a.txt", "x\n")]);
    project.write("a.txt", "a\n");
    for format in ["text", "sarif", "summary"] {
        let answer = order(&project, &["check", "--changes", "--format", format]);
        assert!(!answer.out.contains(['\u{1b}', '\u{202e}']), "{}", answer.out);
        assert!(!answer.out.contains("\nno findings"), "{}", answer.out);
    }
}

#[test]
fn too_many_matches_make_the_review_incomplete() {
    let text = "[[rules]]\nid = \"x\"\ntext = \"a\"\nmessage = \"m\"\n";
    let project = Project::with(&[(FILE, text), ("a.txt", "x\n")]);
    project.write("a.txt", "a\n".repeat(1001));
    let answer = order(&project, &["check", "--changes"]);
    assert_eq!(answer.code, 3);
    assert!(answer.out.contains("rules/x matches more than 1000 times"), "{}", answer.out);
}
