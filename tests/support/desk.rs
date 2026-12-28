use std::ffi::OsString;

use serde_json::Value;
use stardome::texts::Lang;
use stardome::{Console, Limits};
use tempfile::TempDir;

use super::{Answer, Project, own, validate};

pub const FILE: &str = "stardome.toml";
pub const REVIEW: &str = "[modules.\"company:review\"]\ncommand = \"python3 security/review.py\"\n";
pub const START: &str = r#"
import json, os, sys
change = json.load(sys.stdin)
def tell(results, **more):
    run = {"tool": {"driver": {"name": "x"}}, "results": results, **more}
    print(json.dumps({"version": "2.1.0", "runs": [run]}))
def result(path, text, rule="no-eval", level="error", **more):
    place = {"artifactLocation": {"uri": path}, **more}
    return {"ruleId": rule, "level": level, "message": {"text": text},
            "locations": [{"physicalLocation": place}]}
"#;

pub struct Desk {
    pub project: Project,
    pub data: TempDir,
    pub limits: Limits,
}

impl Desk {
    pub fn new(settings: &str, script: &str, files: &[(&str, &str)]) -> Self {
        let script = format!("{START}{script}");
        let mut all = vec![(FILE, settings), ("security/review.py", &script[..])];
        all.extend(files);
        let data = TempDir::new().unwrap();
        let limits = Limits { own: Some(data.path().join("modules")), ..Limits::default() };
        Self { project: Project::with(&all), data, limits }
    }

    pub fn approved(settings: &str, script: &str, files: &[(&str, &str)]) -> Self {
        let desk = Self::new(settings, script, files);
        desk.approve();
        desk
    }

    pub fn run(&self, args: &[&str]) -> Answer {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut console = Console { out: &mut out, err: &mut err, color: false, lang: Lang::En };
        let args = args.iter().map(OsString::from);
        let modules = own(Lang::En);
        let code = stardome::run(args, &self.project.root, &modules, &self.limits, &mut console);
        let text = |bytes| String::from_utf8(bytes).unwrap();
        Answer { code, out: text(out), err: text(err) }
    }

    pub fn json(&self, args: &[&str]) -> Value {
        let answer = self.run(args);
        serde_json::from_str(&answer.out).unwrap_or_else(|_| panic!("{}{}", answer.out, answer.err))
    }

    pub fn offer(&self, name: &str) -> Value {
        self.json(&["approve", name, "--format", "json"])
    }

    pub fn approve(&self) -> Value {
        let offer = self.offer("company:review");
        let code = offer["code"].as_str().unwrap();
        let answer = self.run(&["approve", "company:review", "--confirm", code]);
        assert_eq!(answer.code, 0, "{}", answer.err);
        offer
    }

    pub fn summary(&self) -> Value {
        self.json(&["check", "--changes", "--format", "summary"])
    }

    pub fn told(&self) -> Vec<String> {
        let args = ["check", "--changes", "--format", "sarif"];
        let log = self.json(&args);
        validate(&log);
        let results = log["runs"][0]["results"].as_array().unwrap().iter();
        let ours = results.filter(|one| one["properties"]["module"] == "company:review");
        let shown = ours.filter(|one| one["baselineState"] == "new").map(|one| {
            let place = &one["locations"][0]["physicalLocation"];
            let line = place["region"]["startLine"].as_u64().unwrap_or(0);
            let blocks = if one["properties"]["blocks"] == true { " blocks" } else { "" };
            let uri = place["artifactLocation"]["uri"].as_str().unwrap();
            format!("{uri}:{line} {}{blocks}", one["ruleId"].as_str().unwrap())
        });
        shown.collect()
    }

    pub fn notes(&self) -> String {
        let summary = self.summary();
        assert_eq!(summary["verdict"], "incomplete", "{summary}");
        summary["notes"].to_string()
    }

    pub fn to_base(&self) {
        self.project.commit("base");
        let branches = self.project.git(&["branch", "--format=%(refname:short)"]);
        let base = branches.lines().find(|name| *name != "work").unwrap();
        self.project.git(&["branch", "--force", base, "HEAD"]);
    }
}
