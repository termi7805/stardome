mod support;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use serde_json::Value;
use stardome::texts::Lang;
use stardome::{Change, Console, Limits, Module, Report, Severity};
use support::{Answer, Project, Secrets, unreviewed};

const FILE: &str = "stardome.toml";
const EMPTIED: &str = "#[test]\nfn adds() {}\n";
const TESTED: &str = "#[test]\nfn adds() {\n    assert_eq!(1 + 1, 2);\n}\n";
const SWALLOWED: &str = "try { run() } catch (e) {}\n";

fn modules() -> Vec<Arc<dyn Module>> {
    support::own(Lang::Es)
}

fn order(project: &Project, args: &[&str]) -> Answer {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut console = Console { out: &mut out, err: &mut err, color: false, lang: Lang::Es };
    let args = args.iter().map(OsString::from);
    let limits = Limits::default();
    let code =
        stardome::run(args, &project.root, &stardome::modules(Lang::Es), &limits, &mut console);
    Answer { code, out: String::from_utf8(out).unwrap(), err: String::from_utf8(err).unwrap() }
}

fn told(log: &Value) -> Vec<String> {
    let results = log["runs"][0]["results"].as_array().unwrap().iter();
    let new = results.filter(|result| result["baselineState"] != "unchanged");
    new.map(|result| {
        let rule = result["ruleId"].as_str().unwrap();
        let place = &result["locations"][0]["physicalLocation"];
        let line = place["region"]["startLine"].as_u64().unwrap_or(0);
        let blocks = if result["properties"]["blocks"] == true { " blocks" } else { "" };
        format!("{} {rule}:{line}{blocks}", place["artifactLocation"]["uri"].as_str().unwrap())
    })
    .collect()
}

fn changes(project: &Project) -> Vec<String> {
    told(&project.sarif(&["--changes"], &modules()))
}

fn verdict(log: &Value) -> &str {
    log["runs"][0]["properties"]["verdict"].as_str().unwrap()
}

fn setting(log: &Value, name: &str) -> Value {
    log["runs"][0]["properties"]["configuration"][name].clone()
}

fn notes(log: &Value) -> String {
    log["runs"][0]["invocations"][0]["toolExecutionNotifications"].to_string()
}

fn with_settings(text: &str) -> Project {
    Project::with(&[(FILE, text), ("tests/a.rs", TESTED), ("a.txt", "a\n")])
}

#[test]
fn each_module_blocks_warns_or_is_off() {
    let cases = [
        ("", "tests/a.rs stardome:traps/empty-test:1 blocks", 1),
        ("[modules]\n\"stardome:traps\" = \"warn\"\n", "tests/a.rs stardome:traps/empty-test:1", 0),
        ("[modules]\n\"stardome:traps\" = \"off\"\n", "", 0),
        ("profile = \"basic\"\n", "tests/a.rs stardome:traps/empty-test:1", 0),
        (
            "profile = \"basic\"\n[modules]\n\"stardome:traps\" = \"block\"\n",
            "tests/a.rs stardome:traps/empty-test:1 blocks",
            1,
        ),
    ];
    for (text, expected, code) in cases {
        let project = with_settings(text);
        project.write("tests/a.rs", EMPTIED);
        assert_eq!(changes(&project).join(""), expected, "{text}");
        let answer = project.check(&["--changes"], &modules());
        assert_eq!(answer.code, code, "{}", answer.out);
        let off = answer.out.contains("stardome:traps: apagado por la configuración");
        assert_eq!(off, expected.is_empty(), "{}", answer.out);
    }
}

#[test]
fn the_profiles_block_different_things() {
    let cases = [
        ("", "recommended", ""),
        ("profile = \"recommended\"\n", "recommended", ""),
        ("profile = \"basic\"\n", "basic", ""),
        ("profile = \"strict\"\n", "strict", " blocks"),
    ];
    for (text, profile, blocks) in cases {
        let project = with_settings(text);
        project.write("a.js", SWALLOWED);
        let log = project.sarif(&["--changes"], &modules());
        assert_eq!(told(&log), [format!("a.js stardome:traps/swallowed-error:1{blocks}")]);
        assert_eq!(setting(&log, "profile"), profile);
        assert_eq!(setting(&log, "source"), "base");
    }
    let project = Project::with(&[("a.txt", "a\n")]);
    let log = project.sarif(&["--changes"], &modules());
    assert_eq!(setting(&log, "profile"), "recommended");
    assert_eq!(setting(&log, "source"), "default");
}

#[test]
fn exceptions_go_by_folder_and_by_rule_and_the_last_one_wins() {
    let text = "\
[[exceptions]]
in = \"examples/**\"
action = \"off\"

[[exceptions]]
rule = \"stardome:traps/swallowed-error\"
action = \"block\"

[[exceptions]]
module = \"stardome:traps\"
in = \"old\"
action = \"warn\"

[[exceptions]]
rule = \"stardome:traps/swallowed-error\"
in = \"old/dead\"
action = \"off\"
";
    let project = with_settings(text);
    for folder in ["examples", "old", "old/dead", "src"] {
        project.write(&format!("{folder}/a.js"), SWALLOWED);
        project.write(&format!("{folder}/a.test.js"), "it.only('a', () => run())\n");
    }
    let log = project.sarif(&["--changes"], &modules());
    let expected = [
        "examples/a.js stardome:traps/swallowed-error:1 blocks",
        "old/a.js stardome:traps/swallowed-error:1",
        "old/a.test.js stardome:traps/focused-test:1",
        "old/dead/a.test.js stardome:traps/focused-test:1",
        "src/a.js stardome:traps/swallowed-error:1 blocks",
        "src/a.test.js stardome:traps/focused-test:1 blocks",
    ];
    assert_eq!(told(&log), expected);
    assert_eq!(setting(&log, "turnedOff"), 2);
    let out = project.check(&["--changes"], &modules()).out;
    assert!(out.contains("La configuración apaga 2 avisos"), "{out}");
}

#[test]
fn a_module_that_is_off_still_runs_where_an_exception_asks() {
    let text = "[modules]\n\"stardome:traps\" = \"off\"\n[[exceptions]]\nmodule = \"stardome:traps\"\n\
        in = \"src\"\naction = \"block\"\n";
    let project = with_settings(text);
    project.write("tests/a.rs", EMPTIED);
    project.write("src/a.rs", EMPTIED);
    project.write("a.go", "package a\n");
    project.write("src/a.go", "package a\n");
    let log = project.sarif(&["--changes"], &modules());
    assert_eq!(told(&log), ["src/a.rs stardome:traps/empty-test:1"]);
    assert_eq!(unreviewed(&log), ["src/a.go"]);
}

#[test]
fn moving_code_out_of_a_folder_that_is_off_makes_it_new() {
    let project = Project::with(&[
        (FILE, "[[exceptions]]\nin = \"examples\"\naction = \"off\"\n"),
        ("examples/a.test.js", "it.only('a', () => run())\n"),
        ("src/b.test.js", "it.only('b', () => run())\n"),
    ]);
    project.git(&["mv", "examples/a.test.js", "src/a.test.js"]);
    project.git(&["mv", "src/b.test.js", "src/c.test.js"]);
    assert_eq!(changes(&project), ["src/a.test.js stardome:traps/focused-test:1 blocks"]);
}

#[test]
fn the_change_cannot_relax_its_own_review() {
    let hostile = "[modules]\n\"stardome:traps\" = \"off\"\n\"stardome:agents\" = \"off\"\n";
    for before in [None, Some("profile = \"recommended\"\n")] {
        let project = Project::with(&[("tests/a.rs", TESTED)]);
        if let Some(text) = before {
            project.git(&["checkout", "--quiet", "main"]);
            project.write(FILE, text);
            project.commit("settings");
            project.git(&["checkout", "--quiet", "-B", "work"]);
        }
        project.write(FILE, hostile);
        project.write("tests/a.rs", EMPTIED);
        let expected = [
            "stardome.toml configuration/lowered:1 blocks",
            "tests/a.rs stardome:traps/empty-test:1 blocks",
        ];
        assert_eq!(changes(&project), expected);
        project.commit("hostile");
        assert_eq!(changes(&project), expected);
        let out = project.check(&["--changes"], &modules()).out;
        assert!(out.contains("el módulo «stardome:traps» se apaga"), "{out}");
        assert!(out.contains("usa todavía la de la rama base"), "{out}");
    }
}

#[test]
fn a_staged_configuration_is_told_even_if_the_file_no_longer_has_it() {
    let project = with_settings("profile = \"strict\"\n");
    project.write(FILE, "profile = \"basic\"\n");
    project.git(&["add", FILE]);
    project.write(FILE, "profile = \"strict\"\n");
    assert_eq!(changes(&project), ["stardome.toml configuration/lowered:1 blocks"]);
}

#[test]
fn every_change_of_the_configuration_is_told() {
    let strict = "# one\nprofile = \"strict\"\n";
    let project = with_settings(strict);
    project.write(FILE, "# two\nprofile = \"strict\"\n");
    assert_eq!(changes(&project), ["stardome.toml configuration/changed:1"]);
    project.remove(FILE);
    assert_eq!(changes(&project), ["stardome.toml configuration/lowered:0 blocks"]);
    project.write("other.toml", strict);
    assert_eq!(changes(&project), ["stardome.toml configuration/lowered:0 blocks"]);
    project.write(".gitignore", "stardome.toml\n");
    project.write(FILE, "profile = \"basic\"\n");
    project.git(&["rm", "--quiet", "--cached", FILE]);
    assert_eq!(changes(&project), ["stardome.toml configuration/lowered:0 blocks"]);

    let project = Project::with(&[("other.toml", strict)]);
    project.git(&["mv", "other.toml", FILE]);
    assert_eq!(changes(&project), ["stardome.toml configuration/changed:0"]);
    let project = Project::empty();
    project.write(FILE, "[modules]\n\"stardome:traps\" = \"off\"\n");
    project.write("a.test.js", "it.only('a', () => run())\n");
    let expected = [
        "a.test.js stardome:traps/focused-test:1 blocks",
        "stardome.toml configuration/lowered:1 blocks",
    ];
    assert_eq!(changes(&project), expected);
}

#[test]
fn an_old_branch_does_not_bring_back_an_old_configuration() {
    let project = with_settings("[modules]\n\"stardome:traps\" = \"off\"\n");
    project.git(&["checkout", "--quiet", "main"]);
    project.write(FILE, "profile = \"strict\"\n");
    project.commit("stricter");
    project.git(&["checkout", "--quiet", "work"]);
    project.write("tests/a.rs", EMPTIED);
    assert_eq!(changes(&project), ["tests/a.rs stardome:traps/empty-test:1 blocks"]);
}

#[test]
fn a_mistake_in_the_base_is_explained_and_leaves_the_review_incomplete() {
    let cases = [
        ("\n[modules]\n\"stardome:traps\" = \"nothing\"\n", "línea 3: «nothing» no vale"),
        ("[modules\n", "línea 1: no está bien escrito"),
        ("profile = \"\u{1b}[2J\u{202e}\"\n", "línea 1: "),
        (&"#".repeat(70_000), "pasa de 64 KiB"),
    ];
    for (text, expected) in cases {
        let project = with_settings(text);
        let log = project.sarif(&["--changes"], &modules());
        assert_eq!(verdict(&log), "incomplete");
        assert_eq!(setting(&log, "valid"), false);
        assert!(notes(&log).contains(expected), "{}", notes(&log));
        let answer = project.check(&["--changes"], &modules());
        assert_eq!(answer.code, 3);
        assert!(answer.out.contains("tiene errores y no se ha usado"), "{}", answer.out);
        assert!(!answer.out.contains(['\u{1b}', '\u{202e}']), "{}", answer.out);
        project.write("tests/a.rs", EMPTIED);
        project.write(FILE, "profile = \"recommended\"\n");
        let log = project.sarif(&["--changes"], &modules());
        assert_eq!(verdict(&log), "blocking");
        assert_eq!(told(&log).len(), 2, "{log:#}");
    }
}

#[test]
fn a_mistake_in_the_change_is_told_in_its_line() {
    let project = with_settings("profile = \"recommended\"\n");
    project.write(FILE, "profile = \"recommended\"\n\n[modules]\n\"stardome:trap\" = \"off\"\n");
    assert_eq!(changes(&project), ["stardome.toml configuration/invalid:4 blocks"]);
    project.write(FILE, b"profile = \"recommended\"\n# \xff\n");
    assert_eq!(changes(&project), ["stardome.toml configuration/invalid:2 blocks"]);
    project.write(FILE, "# a\n".repeat(20_000));
    assert_eq!(changes(&project), ["stardome.toml configuration/invalid:0 blocks"]);
    let limits = Limits { file: 100_000, ..Limits::default() };
    project.write(FILE, "# a\n".repeat(50_000));
    let log = project.sarif_with(&["--changes"], &modules(), &limits);
    assert_eq!((verdict(&log), unreviewed(&log)), ("incomplete", vec![FILE.to_string()]));
}

#[cfg(unix)]
#[test]
fn a_link_is_never_followed() {
    let project = with_settings("profile = \"recommended\"\n");
    let away = support::outside(
        project.home.path(),
        "away.toml",
        "[modules]\n\"stardome:traps\" = \"off\"\n",
    );
    project.remove(FILE);
    std::os::unix::fs::symlink(&away, project.root.join(FILE)).unwrap();
    project.write("tests/a.rs", EMPTIED);
    let expected = [
        "stardome.toml configuration/invalid:0 blocks",
        "tests/a.rs stardome:traps/empty-test:1 blocks",
    ];
    assert_eq!(changes(&project), expected);
    project.commit("link");
    let log = project.sarif(&["--changes", "--base", "work"], &modules());
    assert_eq!(verdict(&log), "incomplete");
    assert!(notes(&log).contains("es un enlace"), "{}", notes(&log));
    project.git(&["branch", "-D", "main"]);
    let log = project.sarif(&[], &modules());
    assert!(notes(&log).contains("es un enlace"), "{}", notes(&log));
    assert_eq!(verdict(&log), "incomplete");
    project.remove(FILE);
    assert!(
        std::process::Command::new("mkfifo")
            .arg(project.root.join(FILE))
            .status()
            .unwrap()
            .success()
    );
    let log = project.sarif(&[], &modules());
    assert!(notes(&log).contains("no es un archivo normal"), "{}", notes(&log));
}

#[test]
fn a_folder_with_the_name_of_the_file_is_not_a_configuration() {
    let project = Project::with(&[("stardome.toml/a.txt", "a\n")]);
    let log = project.sarif(&["--changes"], &modules());
    assert_eq!(verdict(&log), "incomplete");
    assert!(notes(&log).contains("no es un archivo normal"), "{}", notes(&log));
}

#[test]
fn the_whole_project_is_reviewed_with_the_base_too() {
    let off = "[modules]\n\"stardome:traps\" = \"off\"\n";
    let only = "it.only('a', () => run())\n";
    let project = Project::with(&[("a.test.js", only)]);
    project.write(FILE, off);
    let log = project.sarif(&[], &modules());
    assert_eq!(told(&log), ["a.test.js stardome:traps/focused-test:1 blocks"]);
    assert_eq!(setting(&log, "otherInFolder"), true);
    let out = project.check(&[], &modules()).out;
    assert!(out.contains("es distinto del de la rama base y no se ha usado"), "{out}");
    project.commit("off");
    assert_eq!(project.check(&[], &modules()).code, 1);

    project.git(&["checkout", "--quiet", "-B", "main"]);
    let log = project.sarif(&[], &modules());
    assert_eq!((told(&log).len(), setting(&log, "otherInFolder")), (0, false.into()));
    project.git(&["checkout", "--quiet", "-b", "topic"]);
    project.git(&["branch", "-D", "main"]);
    let log = project.sarif(&[], &modules());
    assert_eq!((told(&log).len(), setting(&log, "source")), (0, "folder".into()));
    let out = project.check(&[], &modules()).out;
    assert!(out.contains("No hay una rama base clara"), "{out}");
}

#[test]
fn a_module_that_does_not_exist_yet_is_never_silent() {
    let asked = "[modules]\n\"stardome:patterns\" = \"warn\"\n";
    let excepted = "[[exceptions]]\nrule = \"stardome:patterns/x\"\naction = \"block\"\n";
    for text in [asked, excepted] {
        let project = with_settings(text);
        let log = project.sarif(&["--changes"], &modules());
        assert_eq!(verdict(&log), "incomplete");
        assert!(notes(&log).contains("«stardome:patterns», que esta versión todavía no tiene"));
    }
    let project = with_settings("[modules]\n\"stardome:patterns\" = \"off\"\n");
    assert_eq!(verdict(&project.sarif(&["--changes"], &modules())), "clean");
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write(FILE, asked);
    let out = project.check(&["--changes"], &modules()).out;
    assert!(
        out.contains("Pide módulos que esta versión todavía no tiene: stardome:patterns."),
        "{out}"
    );
}

#[test]
fn turning_everything_off_is_not_a_clean_review() {
    let project =
        with_settings("[modules]\n\"stardome:traps\" = \"off\"\n\"stardome:agents\" = \"off\"\n");
    project.write("tests/a.rs", EMPTIED);
    let answer = project.check(&["--changes"], &modules());
    assert_eq!(answer.code, 3);
    assert!(answer.out.contains("apaga todos los módulos"), "{}", answer.out);
}

struct Named(&'static str);

impl Module for Named {
    fn name(&self) -> &str {
        self.0
    }

    fn review(&self, _: &Change, _: Instant) -> Result<Report, String> {
        Ok(Report::default())
    }
}

struct Asks;

impl Module for Asks {
    fn name(&self) -> &str {
        "stardome:secrets"
    }

    fn prepare(&self, _: &Path, console: &mut dyn Write) {
        writeln!(console, "ASKED").unwrap();
    }

    fn review(&self, _: &Change, _: Instant) -> Result<Report, String> {
        Ok(Report::default())
    }
}

#[test]
fn a_module_that_is_off_asks_for_nothing() {
    for (level, asks) in [("off", false), ("warn", true)] {
        let project = with_settings(&format!("[modules]\n\"stardome:secrets\" = \"{level}\"\n"));
        project.write("b.txt", "b\n");
        let mut all = modules();
        all.push(Arc::new(Asks));
        let answer = project.check(&["--changes"], &all);
        assert_eq!((answer.code, answer.err.contains("ASKED")), (0, asks), "{}", answer.err);
    }
}

#[test]
fn a_new_module_needs_nothing_else() {
    let project = with_settings("[modules]\n\"company:secrets\" = \"warn\"\n");
    project.write("b.txt", "SECRET\n");
    let mut all = modules();
    all.push(Arc::new(Secrets(Severity::High)));
    assert_eq!(project.check(&["--changes"], &all).code, 0);
    let answer = project.check(&["--changes"], &modules());
    assert_eq!(answer.code, 3);
    assert!(answer.out.contains("no existe el módulo «company:secrets»"), "{}", answer.out);
}

#[test]
fn only_official_modules_can_use_the_prefix() {
    let project = with_settings("");
    for name in ["stardome:mine", "Stardome:traps"] {
        let mut all = modules();
        all.push(Arc::new(Named(name)));
        let answer = project.check(&["--changes"], &all);
        assert_eq!((answer.code, &answer.out[..]), (2, ""));
        assert!(answer.err.contains(&format!("«{name}» no es oficial")), "{}", answer.err);
    }
    let modules: [Arc<dyn Module>; 1] = [Arc::new(Named("company:traps"))];
    assert_eq!(project.check(&["--changes"], &modules).code, 0);
}

#[test]
fn settings_with_old_names_turn_nothing_off() {
    let cases = [
        ("[modulos]\ntrampas = \"no\"\n", "línea 1: no se conoce «modulos». Usa \"modules\""),
        ("[modules]\ntrampas = \"off\"\n", "línea 2: no existe el módulo «trampas»"),
        ("[modules]\ntraps = \"off\"\n", "línea 2: no existe el módulo «traps»"),
        ("[modules]\nstardome:traps = \"off\"\n", "línea 2: stardome:traps va entre comillas"),
        ("[modules]\n\"stardome:traps\" = \"no\"\n", "línea 2: «no» no vale. Usa \"off\""),
    ];
    for (text, expected) in cases {
        let project = with_settings(text);
        project.write("tests/a.rs", EMPTIED);
        let answer = project.check(&["--changes"], &modules());
        assert!(answer.out.contains(expected), "{}", answer.out);
        assert_eq!(answer.code, 1, "{}", answer.out);
        let log = project.sarif(&["--changes"], &modules());
        assert_eq!(told(&log), ["tests/a.rs stardome:traps/empty-test:1 blocks"]);
        assert_eq!(setting(&log, "valid"), false);
    }
}

#[test]
fn init_creates_the_file_once() {
    let project = Project::with(&[("sub/a.txt", "a\n")]);
    let inside = project.at(project.root.join("sub"));
    let answer = order(&inside, &["init"]);
    assert_eq!(answer.code, 0, "{}", answer.err);
    assert!(answer.out.contains("rama base"), "{}", answer.out);
    let text = fs::read_to_string(project.root.join(FILE)).unwrap();
    assert!(
        text.contains("# \"stardome:traps\" = ") && text.contains("# \"stardome:agents\" = "),
        "{text}"
    );
    assert!(text.contains("\nignored_settings = \"warn\"\n"), "{text}");
    assert_eq!(changes(&project), ["stardome.toml configuration/changed:1"]);
    project.write(FILE, "mine");
    let answer = order(&project, &["init"]);
    assert_eq!((answer.code, &answer.out[..]), (2, ""));
    assert!(answer.err.contains("ya existe"), "{}", answer.err);
    assert_eq!(fs::read_to_string(project.root.join(FILE)).unwrap(), "mine");
    for args in [&["init", "x"][..], &["init", "--changes"], &["explain", "a", "b"]] {
        assert_eq!(order(&project, args).code, 2, "{args:?}");
    }
}

fn written_rules(folder: &Path, names: &[&str], rules: &mut BTreeSet<String>) {
    for entry in fs::read_dir(folder).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            written_rules(&path, names, rules);
            continue;
        }
        let text = fs::read_to_string(&path).unwrap();
        let text = text.split("#[cfg(test)]").next().unwrap_or_default();
        let is_rule = |piece: &&str| {
            let slug = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-';
            piece.split_once('/').is_some_and(|(module, rest)| {
                names.contains(&module) && !rest.is_empty() && rest.chars().all(slug)
            })
        };
        let pieces = text.split(['"', '\\']).filter(is_rule);
        rules.extend(pieces.map(str::to_string));
    }
}

#[test]
fn every_rule_is_explained() {
    let modules = stardome::modules(Lang::Es);
    let mut names: Vec<_> = modules.iter().map(|module| module.name()).collect();
    names.extend(["configuration", "dismissals"]);
    let mut written = BTreeSet::new();
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    written_rules(&source, &names, &mut written);
    let project = Project::empty();
    let refused = order(&project, &["explain"]);
    assert_eq!(refused.code, 2);
    let listed: BTreeSet<_> =
        refused.err.lines().skip(1).map(|line| line.trim().to_string()).collect();
    let declared = modules.iter().flat_map(|module| module.rules());
    assert!(declared.clone().count() > 20 && declared.into_iter().all(|r| listed.contains(*r)));
    let examples = ["stardome:traps/swallowed-error".to_string()];
    assert!(examples.iter().all(|rule| written.contains(rule)));
    assert_eq!(listed, written, "a rule is missing from the rules() of its module");
    for rule in &listed {
        let answer = order(&project, &["explain", rule]);
        assert_eq!(answer.code, 0, "{rule} has no explanation");
        assert!(answer.out.starts_with(rule) && answer.out.contains("Qué hacer: "));
    }
    let wrong = order(&project, &["explain", "stardome:traps/nothing"]);
    assert!(wrong.code == 2 && wrong.err.contains("no existe la regla «stardome:traps/nothing»"));
    let old = order(&project, &["explain", "trampas/error-ignorado"]);
    assert_eq!(old.code, 2);
    assert!(old.err.contains("Usa \"stardome:traps/swallowed-error\""), "{}", old.err);
}
