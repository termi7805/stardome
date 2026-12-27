mod support;

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

use serde_json::{Value, json};
use stardome::texts::Lang;
use stardome::{Console, Limits};
use support::{Answer, Project};

const FILE: &str = "stardome.toml";
const EMPTIED: &str = "#[test]\nfn adds() {}\n";
const TESTED: &str = "#[test]\nfn adds() {\n    assert_eq!(1 + 1, 2);\n}\n";
const LOWERED: &str = "configuration/lowered";
const CHANGED: &str = "configuration/changed";

struct Person {
    project: Project,
    place: PathBuf,
}

impl Person {
    fn new(default: Option<&str>, project: Option<&str>) -> Self {
        let mut files = vec![("tests/a.rs", TESTED)];
        files.extend(project.map(|text| (FILE, text)));
        let project = Project::with(&files);
        let place = project.home.path().join("config/stardome/settings.toml");
        let person = Self { project, place };
        if let Some(text) = default {
            person.write(text);
        }
        person
    }

    fn write(&self, text: &str) {
        fs::create_dir_all(self.place.parent().unwrap()).unwrap();
        fs::write(&self.place, text).unwrap();
    }

    fn written(&self) -> String {
        fs::read_to_string(&self.place).unwrap()
    }

    fn run(&self, args: &[&str]) -> Answer {
        self.run_in(self.project.root.clone(), args)
    }

    fn run_in(&self, folder: PathBuf, args: &[&str]) -> Answer {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let lang = Lang::En;
        let mut console = Console { out: &mut out, err: &mut err, color: false, lang };
        let limits = Limits { defaults: Some(self.place.clone()), ..Limits::default() };
        let args = args.iter().map(OsString::from);
        let code = stardome::run(args, &folder, &support::own(lang), &limits, &mut console);
        Answer { code, out: String::from_utf8(out).unwrap(), err: String::from_utf8(err).unwrap() }
    }

    fn set(&self, args: &[&str]) {
        let answer = self.run(&[&["set"], args].concat());
        assert_eq!(answer.code, 0, "{args:?}: {}", answer.err);
    }

    fn settings(&self, args: &[&str]) -> Value {
        let answer = self.run(&[&["settings"], args].concat());
        assert_eq!(answer.code, 0, "{}", answer.err);
        serde_json::from_str(&answer.out).unwrap()
    }

    fn summary(&self) -> Value {
        let answer = self.run(&["check", "--changes", "--format", "summary"]);
        serde_json::from_str(&answer.out).unwrap_or_else(|_| panic!("{}", answer.err))
    }

    fn sarif(&self) -> Value {
        let answer = self.run(&["check", "--changes", "--format", "sarif"]);
        let log = serde_json::from_str(&answer.out).unwrap();
        support::validate(&log);
        log
    }
}

fn traps(settings: &Value) -> (&str, &str, &str, bool) {
    let modules = settings["modules"].as_array().unwrap();
    let traps = modules.iter().find(|one| one["name"] == "stardome:traps").unwrap();
    let text = |key: &str| traps[key].as_str().unwrap();
    (text("action"), text("from"), text("followed"), traps["own"].as_bool().unwrap())
}

fn rules(summary: &Value) -> Vec<&str> {
    let findings = summary["findings"].as_array().unwrap().iter();
    findings.map(|one| one["rule"].as_str().unwrap()).collect()
}

#[test]
fn each_setting_comes_from_the_project_then_the_default_then_the_usual() {
    let warn = "[modules]\n\"stardome:traps\" = \"warn\"\n";
    let off = "[modules]\n\"stardome:traps\" = \"off\"\n";
    let block = "[modules]\n\"stardome:traps\" = \"block\"\n";
    let cases = [
        (None, None, "block", ("recommended", "builtin"), ("block", "builtin", "block", false)),
        (Some(warn), None, "warn", ("recommended", "builtin"), ("warn", "default", "warn", false)),
        (
            Some(warn),
            Some(block),
            "block",
            ("recommended", "builtin"),
            ("block", "project", "warn", true),
        ),
        (
            Some(block),
            Some(off),
            "off",
            ("recommended", "builtin"),
            ("off", "project", "block", true),
        ),
        (
            Some("profile = \"basic\"\n"),
            None,
            "warn",
            ("basic", "default"),
            ("warn", "builtin", "warn", false),
        ),
        (
            Some("profile = \"basic\"\n"),
            Some("profile = \"strict\"\n"),
            "block",
            ("strict", "project"),
            ("block", "builtin", "block", false),
        ),
        (
            Some("profile = \"basic\"\n"),
            Some(block),
            "block",
            ("basic", "default"),
            ("block", "project", "warn", true),
        ),
    ];
    for (default, own, outcome, profile, module) in cases {
        let person = Person::new(default, own);
        let told = person.settings(&[]);
        assert_eq!(
            (told["profile"].as_str(), told["profileFrom"].as_str()),
            (Some(profile.0), Some(profile.1))
        );
        assert_eq!(traps(&told), module, "{default:?} {own:?}");
        person.project.write("tests/a.rs", EMPTIED);
        let summary = person.summary();
        let blocks = summary["findings"][0]["blocks"].as_bool();
        let expected = match outcome {
            "off" => None,
            outcome => Some(outcome != "warn"),
        };
        assert_eq!(blocks, expected, "{default:?} {own:?}");
    }
}

#[test]
fn a_project_that_changes_one_thing_follows_the_rest_also_later() {
    let person = Person::new(None, None);
    person.set(&["profile", "strict", "--default"]);
    person.set(&["stardome:traps", "warn"]);
    let told = person.settings(&[]);
    assert_eq!((&told["profile"], &told["profileFrom"]), (&json!("strict"), &json!("default")));
    assert_eq!(traps(&told), ("warn", "project", "block", true));
    assert_eq!(told["default"]["exists"], true);
    person.set(&["profile", "basic", "--default"]);
    person.set(&["ignored_settings", "block", "--default"]);
    let told = person.settings(&[]);
    assert_eq!((&told["profile"], &told["ignoredSettings"]), (&json!("basic"), &json!("block")));
    assert_eq!(traps(&told).0, "warn");
}

#[test]
fn a_project_goes_back_to_the_default_in_one_thing_or_in_all() {
    let own = "# mine\nprofile = \"basic\" # why\nignored_settings = \"block\"\n\n[modules]\n\"stardome:traps\" = \"off\"\n\"stardome:agents\" = \"warn\"\n\n[[exceptions]]\nin = \"a/**\"\naction = \"off\"\n";
    let person = Person::new(Some("profile = \"strict\"\n"), Some(own));
    let written = || fs::read_to_string(person.project.root.join(FILE)).unwrap();
    person.set(&["profile", "default"]);
    let told = person.settings(&[]);
    assert_eq!((&told["profile"], &told["profileFrom"]), (&json!("strict"), &json!("default")));
    assert_eq!(written(), own.replace("profile =", "# profile ="));
    person.set(&["profile", "recommended"]);
    assert_eq!(written(), own.replace("\"basic\" # why", "\"recommended\""));
    person.set(&["all", "default"]);
    let told = person.settings(&[]);
    assert_eq!(
        (&told["profileFrom"], &told["ignoredSettingsFrom"]),
        (&json!("default"), &json!("builtin"))
    );
    assert_eq!(traps(&told), ("block", "builtin", "block", false));
    assert_eq!(told["exceptions"].as_array().unwrap().len(), 1);
    let left = written();
    assert!(left.contains("# mine\n") && !left.contains("stardome:"), "{left}");
    assert_eq!(person.written(), "profile = \"strict\"\n");
    assert_eq!(person.run(&["set", "all", "off"]).code, 2);
}

#[test]
fn going_back_creates_nothing() {
    let person = Person::new(None, None);
    for args in [&["all", "default"][..], &["profile", "default"], &["stardome:traps", "default"]] {
        person.set(args);
        person.set(&[args, &["--default"]].concat());
    }
    assert!(!person.project.root.join(FILE).exists() && !person.place.exists());
}

#[test]
fn the_default_is_read_and_written_outside_a_project() {
    let person = Person::new(None, None);
    let folder = person.project.home.path().to_path_buf();
    let run = |args: &[&str]| person.run_in(folder.clone(), args);
    assert_eq!(run(&["settings"]).code, 2);
    let told = person.settings(&["--default"]);
    assert_eq!((&told["scope"], &told["exists"]), (&json!("default"), &json!(false)));
    assert_eq!((&told["applied"], &told["profileFrom"]), (&json!(true), &json!("builtin")));
    let answer = run(&["set", "stardome:traps", "warn", "--default"]);
    assert_eq!(answer.code, 0, "{}", answer.err);
    assert!(answer.out.contains("every project"), "{}", answer.out);
    assert_eq!(run(&["set", "profile", "strict", "--default"]).code, 0);
    let text = person.written();
    assert!(text.starts_with("# Default Stardome settings"), "{text}");
    assert!(text.contains("\nprofile = \"strict\"\n") && !text.contains("exceptions"), "{text}");
    let told: Value = serde_json::from_str(&run(&["settings", "--default"]).out).unwrap();
    assert_eq!((&told["profile"], &told["profileFrom"]), (&json!("strict"), &json!("default")));
    assert_eq!(traps(&told), ("warn", "default", "block", true));
    assert_eq!(told["dismissals"]["entries"], json!([]));
    assert_eq!(told["default"], Value::Null);
    assert_eq!(run(&["set", "all", "default", "--default"]).code, 0);
    let told: Value = serde_json::from_str(&run(&["settings", "--default"]).out).unwrap();
    assert_eq!((&told["profile"], traps(&told).3), (&json!("recommended"), false));
}

#[test]
fn a_change_below_the_default_is_reported_as_lowering() {
    let strict = Some("profile = \"strict\"\n");
    let quiet = Some("profile = \"basic\"\n[modules]\n\"stardome:traps\" = \"off\"\n");
    let cases = [
        (None, None, "profile = \"recommended\"\n", CHANGED),
        (strict, None, "profile = \"recommended\"\n", LOWERED),
        (strict, None, "[modules]\n\"stardome:traps\" = \"block\"\n", CHANGED),
        (strict, None, "[modules]\n\"stardome:traps\" = \"warn\"\n", LOWERED),
        (quiet, None, "profile = \"basic\"\n", LOWERED),
        (quiet, None, "[modules]\n\"stardome:traps\" = \"warn\"\n", LOWERED),
        (quiet, Some("profile = \"strict\"\n"), "# nothing\n", LOWERED),
        (strict, Some("profile = \"strict\"\n"), "# nothing\n", LOWERED),
        (quiet, None, "profile = \"strict\"\n", CHANGED),
    ];
    for (default, before, after, rule) in cases {
        let person = Person::new(default, before);
        person.project.write(FILE, after);
        assert_eq!(rules(&person.summary()), [rule], "{default:?} {before:?} {after}");
    }
    let person = Person::new(strict, None);
    person.set(&["stardome:traps", "block"]);
    assert_eq!(rules(&person.summary()), [CHANGED], "a new file sets only what was asked");
}

#[test]
fn asking_for_less_is_told_in_every_review() {
    let person = Person::new(
        Some("profile = \"strict\"\n[modules]\n\"stardome:agents\" = \"warn\"\n"),
        Some("[modules]\n\"stardome:traps\" = \"off\"\n"),
    );
    let summary = person.summary();
    let remarks: Vec<_> =
        summary["remarks"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    assert_eq!(
        remarks,
        [
            "Your default settings ask for less than usual: stardome:agents = warn.",
            "This project asks for less than your default settings: stardome:traps = off.",
        ]
    );
    let out = person.run(&["check"]).out;
    assert!(out.contains("Settings: strict profile, your default."), "{out}");
    assert!(remarks.iter().all(|remark| out.contains(remark)), "{out}");
    let log = person.sarif();
    let told = &log["runs"][0]["properties"]["configuration"];
    let expected = json!({"profile": "strict", "stardome:agents": "warn"});
    assert_eq!((&told["byDefault"], &told["defaultValid"]), (&expected, &json!(true)));

    for (default, own) in [
        (None, Some("[modules]\n\"stardome:traps\" = \"off\"\n")),
        (Some("profile = \"strict\"\n"), Some("ignored_settings = \"block\"\n")),
        (Some("profile = \"strict\"\n"), None),
    ] {
        assert_eq!(
            Person::new(default, own).summary()["remarks"],
            json!([]),
            "{default:?} {own:?}"
        );
    }
}

#[test]
fn a_default_with_mistakes_is_never_quiet() {
    for text in [
        "profile = \"loud\"\n",
        "[modules\n",
        "[[exceptions]]\nin = \"a/**\"\naction = \"off\"\n",
        "[modules]\n\"stardome:else\" = \"off\"\n",
    ] {
        let person = Person::new(Some(text), Some("ignored_settings = \"block\"\n"));
        let answer = person.run(&["check"]);
        assert_eq!(answer.code, 3, "{text}: {}", answer.out);
        assert!(answer.out.contains("settings.toml, line "), "{}", answer.out);
        assert!(answer.out.contains("were not used"), "{}", answer.out);
        let summary = person.summary();
        assert_eq!(
            (&summary["complete"], &summary["verdict"]),
            (&json!(false), &json!("incomplete"))
        );
        let told = person.settings(&[]);
        assert_eq!(told["mistakes"], json!([]));
        assert_eq!(told["default"]["mistakes"].as_array().unwrap().len(), 1);
        assert_eq!(
            (&told["profile"], &told["ignoredSettings"]),
            (&json!("recommended"), &json!("block"))
        );
        let answer = person.run(&["set", "profile", "strict", "--default"]);
        assert!(answer.code == 2 && answer.err.contains("settings.toml, line "), "{}", answer.err);
        assert_eq!(person.written(), text);
        person.set(&["profile", "strict"]);
        let log = person.sarif();
        assert_eq!(log["runs"][0]["properties"]["configuration"]["defaultValid"], false);
    }
    let person = Person::new(None, None);
    fs::create_dir_all(&person.place).unwrap();
    assert_eq!(person.run(&["check"]).code, 3);
}

#[test]
fn a_default_does_not_wake_the_dependencies() {
    let text = "[modules]\n\"stardome:dependencies\" = \"block\"\n";
    let lock = "{\"lockfileVersion\": 3, \"packages\": {}}\n";
    let cases = [(Some(text), None, "clean"), (None, Some(text), "incomplete")];
    for (default, own, verdict) in cases {
        let person = Person::new(default, own);
        person.project.write("package-lock.json", lock);
        let home = person.project.home.path();
        let output = std::process::Command::new(env!("CARGO_BIN_EXE_stardome"))
            .args(["check", "--changes", "--format", "summary"])
            .current_dir(&person.project.root)
            .env("HOME", home)
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("APPDATA", home.join("config"))
            .env("XDG_DATA_HOME", home.join("data"))
            .env("LOCALAPPDATA", home.join("data"))
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let summary: Value = serde_json::from_slice(&output.stdout).unwrap();
        assert_eq!(summary["verdict"], verdict, "{default:?}: {summary}");
    }
}

#[cfg(unix)]
#[test]
fn a_default_kept_as_a_link_stays_a_link() {
    let person = Person::new(None, None);
    let kept = person.project.home.path().join("dotfiles.toml");
    fs::write(&kept, "profile = \"basic\"\n").unwrap();
    fs::create_dir_all(person.place.parent().unwrap()).unwrap();
    std::os::unix::fs::symlink(&kept, &person.place).unwrap();
    assert_eq!(person.settings(&[])["profile"], "basic");
    person.set(&["profile", "strict", "--default"]);
    assert!(person.place.symlink_metadata().unwrap().is_symlink());
    assert_eq!(fs::read_to_string(&kept).unwrap(), "profile = \"strict\"\n");
    fs::remove_file(kept).unwrap();
    assert_eq!(person.run(&["check"]).code, 3, "a broken link is not the same as no default");
}
