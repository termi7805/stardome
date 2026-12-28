mod support;

use std::ffi::OsString;
use std::fs;

use serde_json::{Value, json};
use stardome::texts::Lang;
use stardome::{Console, Limits};
use support::Project;

const FILE: &str = "stardome.toml";
const DISMISSALS: &str = "stardome-dismissals.toml";

fn run(project: &Project, args: &[&str]) -> (u8, String, String) {
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let lang = Lang::En;
    let mut console = Console { out: &mut out, err: &mut err, color: false, lang };
    let args = args.iter().map(OsString::from);
    let modules = stardome::modules(lang);
    let code = stardome::run(args, &project.root, &modules, &Limits::default(), &mut console);
    (code, String::from_utf8(out).unwrap(), String::from_utf8(err).unwrap())
}

fn settings(project: &Project) -> Value {
    let (code, out, err) = run(project, &["settings"]);
    assert_eq!((code, out.lines().count()), (0, 1), "{err}");
    serde_json::from_str(&out).unwrap()
}

fn written(project: &Project) -> String {
    fs::read_to_string(project.root.join(FILE)).unwrap()
}

fn actions(settings: &Value) -> Vec<(&str, bool)> {
    let modules = settings["modules"].as_array().unwrap().iter();
    modules.map(|one| (one["action"].as_str().unwrap(), one["own"].as_bool().unwrap())).collect()
}

#[test]
fn without_a_file_the_usual_settings_are_told() {
    let project = Project::with(&[("a.txt", "a\n")]);
    let told = settings(&project);
    assert_eq!(told["modules"][0]["name"], "stardome:secrets");
    let actions = actions(&told);
    assert_eq!(actions[..6], [("block", false); 6]);
    assert_eq!((actions.len(), actions[6]), (7, ("off", false)));
    for (key, value) in [
        ("format", json!(1)),
        ("exists", json!(false)),
        ("applied", json!(true)),
        ("base", json!("main")),
        ("profile", json!("recommended")),
        ("ignoredSettings", json!("warn")),
        ("mistakes", json!([])),
    ] {
        assert_eq!(told[key], value, "{key}");
    }
    assert!(!project.root.join(FILE).exists());
}

#[test]
fn a_change_keeps_the_rest_of_the_file() {
    let before = "# mine\nprofile = \"basic\" # why\n\n[modules]\n# loud\n\"stardome:traps\" = 'block'\n\n[[exceptions]]\nin = \"a/**\"\naction = \"off\"\n";
    let project = Project::with(&[(FILE, before)]);
    assert_eq!(run(&project, &["set", "profile", "strict"]).0, 0);
    assert_eq!(written(&project), before.replace("\"basic\"", "\"strict\""));
    assert_eq!(run(&project, &["set", "stardome:traps", "warn"]).0, 0);
    let now = before.replace("\"basic\"", "\"strict\"").replace("'block'", "\"warn\"");
    assert_eq!(written(&project), now);
    let told = settings(&project);
    assert_eq!((&told["profile"], &told["applied"]), (&json!("strict"), &json!(false)));
    assert_eq!(told["exceptions"], json!([{"target": "a/**", "action": "off"}]));
    assert_eq!(
        actions(&told),
        [
            ("block", false),
            ("warn", true),
            ("block", false),
            ("block", false),
            ("block", false),
            ("block", false),
            ("off", false)
        ]
    );

    assert_eq!(run(&project, &["set", "stardome:traps", "default"]).0, 0);
    assert_eq!(actions(&settings(&project))[..6], [("block", false); 6]);
    assert_eq!(run(&project, &["set", "ignored_settings", "block"]).0, 0);
    assert_eq!(settings(&project)["ignoredSettings"], "block");
    assert_eq!(run(&project, &["set", "ignored_settings", "warn"]).0, 0);
    assert_eq!(run(&project, &["set", "profile", "basic"]).0, 0);
    assert!(written(&project).contains("# mine\nprofile = \"basic\" # why\n"));
}

#[test]
fn every_way_of_writing_it_is_kept() {
    let cases = [
        (
            "\u{feff}profile = \"basic\"\r\n",
            "\u{feff}profile = \"basic\"\r\n\r\n[modules]\r\nX = \"off\"\r\n",
        ),
        ("modules = { }\n", "modules = { X = \"off\"  }\n"),
        (
            "modules = { \"stardome:secrets\" = \"warn\" }\n",
            "modules = { \"stardome:secrets\" = \"warn\" , X = \"off\" }\n",
        ),
        ("modules.'stardome:traps' = \"warn\" # a\n", "modules.'stardome:traps' = \"off\" # a\n"),
        ("[modules]\n# one\n\n# two\n", "[modules]\nX = \"off\"\n# one\n\n# two\n"),
    ];
    for (before, after) in cases {
        let project = Project::with(&[(FILE, before)]);
        let (code, _, err) = run(&project, &["set", "stardome:traps", "off"]);
        assert_eq!(code, 0, "{before:?} {err}");
        assert_eq!(written(&project), after.replace('X', "\"stardome:traps\""), "{before:?}");
        assert_eq!(run(&project, &["set", "stardome:traps", "default"]).0, 0);
        assert!(!settings(&project)["modules"][1]["own"].as_bool().unwrap(), "{before:?}");
    }
    let notes = "[modules]\r\n# one\r\n\"stardome:traps\" = \"off\" # a\r\n# two\r\n";
    let project = Project::with(&[(FILE, notes)]);
    assert_eq!(run(&project, &["set", "stardome:traps", "default"]).0, 0);
    assert_eq!(written(&project), "[modules]\r\n# one\r\n# two\r\n");
}

#[cfg(unix)]
#[test]
fn the_permissions_of_the_file_stay() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::with(&[(FILE, "profile = \"basic\"\n")]);
    let file = project.root.join(FILE);
    fs::set_permissions(&file, fs::Permissions::from_mode(0o640)).unwrap();
    assert_eq!(run(&project, &["set", "profile", "strict"]).0, 0);
    assert_eq!(file.metadata().unwrap().permissions().mode() & 0o777, 0o640);
}

#[test]
fn the_first_change_creates_the_file() {
    let project = Project::with(&[("a.txt", "a\n")]);
    assert_eq!(run(&project, &["set", "stardome:agents", "off"]).0, 0);
    let told = settings(&project);
    assert_eq!((&told["exists"], &told["applied"]), (&json!(true), &json!(false)));
    assert_eq!(
        actions(&told),
        [
            ("block", false),
            ("block", false),
            ("off", true),
            ("block", false),
            ("block", false),
            ("block", false),
            ("off", false)
        ]
    );
    assert!(written(&project).starts_with("# Stardome settings."));
}

#[test]
fn what_is_not_understood_changes_nothing() {
    let project = Project::with(&[(FILE, "profile = \"basic\"\n")]);
    for args in [
        &["set"][..],
        &["set", "profile"],
        &["set", "all", "off"],
        &["set", "stardome:else", "off"],
        &["set", "ignored_settings", "off"],
        &["set", "profile", "basic", "more"],
    ] {
        assert_eq!(run(&project, args).0, 2, "{args:?}");
    }
    let broken = "profile = \"loud\"\n";
    project.write(FILE, broken);
    let (code, _, err) = run(&project, &["set", "profile", "strict"]);
    assert!(code == 2 && err.contains("loud"), "{err}");
    assert_eq!(written(&project), broken);
    let told = settings(&project);
    assert_eq!(told["mistakes"].as_array().unwrap().len(), 1, "{told}");
}

#[cfg(unix)]
#[test]
fn a_link_is_not_followed() {
    let project = Project::with(&[("a.txt", "a\n")]);
    let outside = project.home.path().join("outside.toml");
    fs::write(&outside, "profile = \"basic\"\n").unwrap();
    std::os::unix::fs::symlink(&outside, project.root.join(FILE)).unwrap();
    assert_eq!(run(&project, &["set", "profile", "strict"]).0, 2);
    assert_eq!(fs::read_to_string(outside).unwrap(), "profile = \"basic\"\n");
}

#[test]
fn a_dismissal_is_listed_and_removed() {
    let entry = |file: &str, finding: &str, expires: &str| {
        format!(
            "\n[[dismissals]]\nfile = \"{file}\"\nrule = \"stardome:traps/focused-test\"\nseverity = \"high\"\nreason = \"why\"\n{expires}finding = \"{finding}\"\ncontent = \"{finding}\"\n"
        )
    };
    let (one, two) = ("d057c63e0ccd30d72b5df325385cb671", "a057c63e0ccd30d72b5df325385cb671");
    let base = format!("version = 1\n{}", entry("a.js", one, "expires = 2020-01-01\n"));
    let project = Project::with(&[(DISMISSALS, &base)]);
    let now = format!("{base}{}{}", entry("b.js", two, ""), entry("c.js", two, ""));
    project.write(DISMISSALS, now);
    let told = || settings(&project)["dismissals"]["entries"].clone();
    let shown = |entries: &Value| -> Vec<_> {
        let entries = entries.as_array().unwrap().iter();
        entries.map(|one| (one["path"].clone(), one["expired"].clone())).collect()
    };
    let all = told();
    let expected = [("a.js", true), ("b.js", false), ("c.js", false)];
    assert_eq!(shown(&all), expected.map(|(path, over)| (json!(path), json!(over))));
    assert_eq!(
        (&all[0]["name"], &all[0]["expires"]),
        (&json!("Test runs alone"), &json!("2020-01-01"))
    );
    assert_eq!((&all[0]["applied"], &all[1]["applied"]), (&json!(false), &json!(false)));

    assert_eq!(run(&project, &["restore", &two[..8]]).0, 2, "it is in two files");
    assert_eq!(shown(&told()).len(), 3);
    assert_eq!(run(&project, &["restore", two, "--file", "c.js"]).0, 0);
    assert_eq!(run(&project, &["restore", &one[..8]]).0, 0);
    assert_eq!(shown(&told()), [(json!("b.js"), json!(false))]);
    assert_eq!(run(&project, &["restore", one]).0, 2, "it is gone");
    project.git(&["checkout", "--quiet", "main"]);
    project.commit("accept");
    assert_eq!(told()[0]["applied"], true);
}
