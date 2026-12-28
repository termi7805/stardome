mod support;

use std::sync::Arc;

use serde_json::{Value, json};
use stardome::texts::Lang;
use stardome::{Limits, Module, Severity};
use support::{Project, Secrets};

fn summary(project: &Project, modules: &[Arc<dyn Module>]) -> (u8, Value) {
    let args = ["--changes", "--format", "summary"];
    let answer = project.check_with(&args, modules, &Limits::default(), Lang::En);
    assert_eq!(answer.out.lines().count(), 1, "{}{}", answer.out, answer.err);
    (answer.code, serde_json::from_str(&answer.out).unwrap())
}

#[test]
fn the_format_is_stable() {
    let project = Project::with(&[("a.txt", "a\nSECRET\n")]);
    project.write("a.txt", "a\nSECRET\nb\nSECRET\n");
    project.write("b.txt", "SECRET\n");
    let (code, mut shown) = summary(&project, &[Arc::new(Secrets(Severity::Medium))]);
    let mut ids = Vec::new();
    for place in shown["findings"][0]["places"].as_array_mut().unwrap() {
        ids.push(place["id"].take().as_str().unwrap().to_string());
    }
    assert!(ids.iter().all(|id| id.len() == 12) && ids[0] != ids[1], "{ids:?}");
    let expected = json!({
        "format": 1,
        "version": env!("CARGO_PKG_VERSION"),
        "verdict": "warnings",
        "complete": true,
        "base": project.git(&["rev-parse", "main"]),
        "title": "2 findings (2 medium). Not blocking.",
        "findings": [{
            "rule": "company:secrets/secret",
            "name": null,
            "severity": "medium",
            "blocks": false,
            "text": "Explanation of company:secrets/secret",
            "fix": "Fix of company:secrets/secret",
            "places": [
                {"id": null, "path": "a.txt", "line": 4, "column": 1, "endLine": 4, "endColumn": 7,
                 "removed": false},
                {"id": null, "path": "b.txt", "line": 1, "column": 1, "endLine": 1, "endColumn": 7,
                 "removed": false},
            ],
            "morePlaces": 0,
        }],
        "moreFindings": 0,
        "notes": [],
        "moreNotes": 0,
        "remarks": [],
        "approvals": [],
        "pending": [],
    });
    assert_eq!((code, shown), (0, expected));
}

#[test]
fn the_places_have_a_limit() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.txt", "SECRET\n".repeat(50));
    let (code, shown) = summary(&project, &[Arc::new(Secrets(Severity::High))]);
    assert_eq!((code, &shown["verdict"]), (1, &json!("blocking")));
    let finding = &shown["findings"][0];
    assert_eq!(finding["places"].as_array().unwrap().len(), 50);
    assert_eq!((&finding["morePlaces"], &finding["blocks"]), (&json!(0), &json!(true)));
    project.write("a.txt", "SECRET\n".repeat(2030));
    let (_, shown) = summary(&project, &[Arc::new(Secrets(Severity::High))]);
    let finding = &shown["findings"][0];
    assert_eq!(finding["places"].as_array().unwrap().len(), 2000);
    assert_eq!(finding["morePlaces"], json!(30));
}

#[test]
fn what_is_missing_is_told() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.txt", "b\n");
    let limits = Limits { file: 1, ..Limits::default() };
    let args = ["--changes", "--format", "summary"];
    let modules: [Arc<dyn Module>; 1] = [Arc::new(Secrets(Severity::High))];
    let answer = project.check_with(&args, &modules, &limits, Lang::En);
    let shown: Value = serde_json::from_str(&answer.out).unwrap();
    assert_eq!((answer.code, &shown["complete"]), (3, &json!(false)));
    assert!(shown["notes"][0].as_str().unwrap().starts_with("a.txt: "), "{shown}");
}

#[test]
fn info_tells_the_format_and_the_modules() {
    let project = Project::empty();
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut console =
        stardome::Console { out: &mut out, err: &mut err, color: false, lang: Lang::En };
    let modules = stardome::modules(Lang::En);
    let args = ["info".into()];
    let code = stardome::run(args, &project.root, &modules, &Limits::default(), &mut console);
    let info: Value = serde_json::from_slice(&out).unwrap();
    let modules = [
        "stardome:secrets",
        "stardome:traps",
        "stardome:agents",
        "stardome:dependencies",
        "stardome:defenses",
        "stardome:environment",
        "stardome:packages",
    ];
    let version = env!("CARGO_PKG_VERSION");
    assert_eq!(code, 0);
    assert_eq!(
        info,
        json!({"version": version, "summaryFormat": 1,
        "defaultSettings": true, "ownRules": true, "ownModules": true,
        "ownEditing": 1, "moduleFormat": 1, "earlierResult": true, "historyFormat": 1,
        "modules": modules})
    );
}
