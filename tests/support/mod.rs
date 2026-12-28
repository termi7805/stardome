#![allow(dead_code)]

pub mod desk;

use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use serde_json::Value;
use stardome::texts::Lang;
use stardome::{
    Change, Console, Finding, Limits, Location, Module, Report, Severity, Side, Version,
};
use tempfile::TempDir;

pub struct Project {
    pub home: TempDir,
    pub root: PathBuf,
}

pub struct Answer {
    pub code: u8,
    pub out: String,
    pub err: String,
}

impl Project {
    pub fn empty() -> Self {
        let home = TempDir::new().unwrap();
        let root = home.path().join("project");
        fs::create_dir(&root).unwrap();
        let project = Self { home, root };
        project.git(&["init", "--quiet"]);
        project
    }

    pub fn with(files: &[(&str, &str)]) -> Self {
        let project = Self::empty();
        for (path, text) in files {
            project.write(path, text);
        }
        project.commit("start");
        project.git(&["checkout", "--quiet", "-b", "work"]);
        project
    }

    pub fn at(&self, root: PathBuf) -> Self {
        Self { home: TempDir::new().unwrap(), root }
    }

    pub fn write(&self, path: &str, text: impl AsRef<[u8]>) {
        let path = self.root.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    pub fn remove(&self, path: &str) {
        fs::remove_file(self.root.join(path)).unwrap();
    }

    pub fn command(&self, args: &[&str]) -> Command {
        let mut command = Command::new("git");
        command.args(args).current_dir(&self.root).env("HOME", self.home.path());
        command
    }

    pub fn git(&self, args: &[&str]) -> String {
        let output = self.command(args).output().unwrap();
        let error = String::from_utf8_lossy(&output.stderr);
        assert!(output.status.success(), "git {args:?}: {error}");
        String::from_utf8_lossy(&output.stdout).trim().to_string()
    }

    pub fn commit(&self, message: &str) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--allow-empty", "-m", message]);
    }

    pub fn check(&self, args: &[&str], modules: &[Arc<dyn Module>]) -> Answer {
        self.check_with(args, modules, &Limits::default(), Lang::Es)
    }

    pub fn check_with(
        &self,
        args: &[&str],
        modules: &[Arc<dyn Module>],
        limits: &Limits,
        lang: Lang,
    ) -> Answer {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut console = Console { out: &mut out, err: &mut err, color: false, lang };
        let args = ["check"].iter().chain(args).map(OsString::from);
        let code = stardome::run(args, &self.root, modules, limits, &mut console);
        Answer { code, out: String::from_utf8(out).unwrap(), err: String::from_utf8(err).unwrap() }
    }

    pub fn sarif(&self, args: &[&str], modules: &[Arc<dyn Module>]) -> Value {
        self.sarif_with(args, modules, &Limits::default())
    }

    pub fn sarif_with(&self, args: &[&str], modules: &[Arc<dyn Module>], limits: &Limits) -> Value {
        let args = [args, &["--format", "sarif"]].concat();
        let answer = self.check_with(&args, modules, limits, Lang::Es);
        let log = serde_json::from_str(&answer.out)
            .unwrap_or_else(|error| panic!("{error}: {}{}", answer.out, answer.err));
        validate(&log);
        log
    }

    pub fn found(&self, args: &[&str], modules: &[Arc<dyn Module>]) -> Vec<(String, String, u64)> {
        results(&self.sarif(args, modules))
    }

    pub fn state(&self) -> BTreeMap<PathBuf, (SystemTime, Vec<u8>)> {
        let mut state = BTreeMap::new();
        let mut folders = vec![self.root.clone()];
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                let data = path.symlink_metadata().unwrap();
                let content = if data.is_file() { fs::read(&path).unwrap() } else { Vec::new() };
                if data.is_dir() {
                    folders.push(path.clone());
                }
                state.insert(path, (data.modified().unwrap(), content));
            }
        }
        state
    }
}

pub fn results(log: &Value) -> Vec<(String, String, u64)> {
    let results = log["runs"][0]["results"].as_array().unwrap();
    let shown = results.iter().map(|result| {
        let place = &result["locations"][0]["physicalLocation"];
        let text = |value: &Value| value.as_str().unwrap_or("-").to_string();
        (
            text(&result["baselineState"]),
            text(&place["artifactLocation"]["uri"]),
            place["region"]["startLine"].as_u64().unwrap_or(0),
        )
    });
    shown.collect()
}

pub fn unreviewed(log: &Value) -> Vec<String> {
    let list = &log["runs"][0]["invocations"][0]["toolExecutionNotifications"];
    let name = |item: &Value| {
        let place = &item["locations"][0]["physicalLocation"]["artifactLocation"]["uri"];
        place.as_str().map(str::to_string)
    };
    list.as_array().unwrap().iter().filter_map(name).collect()
}

pub fn validate(log: &Value) {
    let schema = include_str!("../sarif/sarif-schema-2.1.0.json");
    let schema: Value = serde_json::from_str(schema).unwrap();
    let validator = jsonschema::draft4::new(&schema).unwrap();
    let errors: Vec<_> =
        validator.iter_errors(log).map(|e| format!("{}: {e}", e.instance_path())).collect();
    assert!(errors.is_empty(), "{errors:#?}\n{log:#}");
}

pub fn finding(rule: &str, severity: Severity, side: Side, version: &Version) -> Finding {
    Finding {
        rule: rule.to_string(),
        severity,
        location: Location { path: version.path.clone(), side, range: None },
        explanation: format!("Explanation of {rule}"),
        fix: format!("Fix of {rule}"),
        shown: None,
        was: None,
        same: None,
        context: None,
        detail: String::new(),
    }
}

pub struct Secrets(pub Severity);

impl Module for Secrets {
    fn name(&self) -> &str {
        "company:secrets"
    }

    fn review(&self, change: &Change, _: Instant) -> Result<Report, String> {
        let mut report = Report::default();
        for version in change.files.iter().filter_map(|file| file.after.as_ref()) {
            for (number, line) in version.lines() {
                let hits = line.windows(6).enumerate().filter(|(_, word)| *word == b"SECRET");
                for (at, _) in hits {
                    let start = version.line_range(number).unwrap().start + at;
                    let mut finding =
                        finding("company:secrets/secret", self.0, Side::After, version);
                    finding.location.range = Some(start..start + 6);
                    report.findings.push(finding);
                }
            }
        }
        Ok(report)
    }
}

pub struct Ignored;

impl Module for Ignored {
    fn name(&self) -> &str {
        "company:disabled"
    }

    fn review(&self, change: &Change, _: Instant) -> Result<Report, String> {
        let mut report = Report::default();
        for version in change.files.iter().filter_map(|file| file.after.as_ref()) {
            for (number, _) in version.lines().filter(|(_, line)| line.trim_ascii() == b"#[ignore]")
            {
                let mut finding =
                    finding("company:disabled/test", Severity::Medium, Side::After, version);
                let start = version.line_range(number).unwrap().start;
                let end = version.line_range(number + 1).unwrap().end;
                finding.location.range = Some(start..end);
                report.findings.push(finding);
            }
        }
        Ok(report)
    }
}

pub struct RemovedTests;

impl Module for RemovedTests {
    fn name(&self) -> &str {
        "company:removed"
    }

    fn review(&self, change: &Change, _: Instant) -> Result<Report, String> {
        let is_test = |line: &[u8]| line.starts_with(b"fn test_");
        let mut report = Report::default();
        let after: Vec<_> = change.files.iter().filter_map(|file| file.after.as_ref()).collect();
        for file in &change.files {
            let Some(before) = &file.before else { continue };
            for (number, line) in before.lines().filter(|(_, line)| is_test(line)) {
                let removed = file.hunks.iter().any(|hunk| hunk.removed.contains(&number));
                let elsewhere = after.iter().any(|v| v.lines().any(|(_, other)| other == line));
                if removed && !elsewhere {
                    let mut finding =
                        finding("company:removed/test", Severity::Medium, Side::Before, before);
                    finding.location.range = before.line_range(number);
                    report.findings.push(finding);
                }
            }
        }
        Ok(report)
    }
}

pub struct Broken(pub fn() -> Result<Report, String>);

impl Module for Broken {
    fn name(&self) -> &str {
        "company:broken"
    }

    fn review(&self, _: &Change, _: Instant) -> Result<Report, String> {
        (self.0)()
    }
}

pub fn secrets() -> Vec<Arc<dyn Module>> {
    vec![Arc::new(Secrets(Severity::High))]
}

pub fn own(lang: Lang) -> Vec<Arc<dyn Module>> {
    let mut modules = stardome::modules(lang);
    let left_out = [
        "stardome:secrets",
        "stardome:dependencies",
        "stardome:defenses",
        "stardome:environment",
        "stardome:packages",
    ];
    modules.retain(|module| !left_out.contains(&module.name()));
    modules
}

pub fn quick() -> Limits {
    Limits { module: Duration::from_millis(300), ..Limits::default() }
}

pub fn outside(folder: &Path, name: &str, text: &str) -> PathBuf {
    let path = folder.join(name);
    fs::write(&path, text).unwrap();
    path
}
