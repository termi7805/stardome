mod support;

use std::env;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use serde_json::Value;
use support::Project;

fn stardome(project: &Project, data: &Path, args: &[&str]) -> (Option<i32>, String, String) {
    let mut command = Command::new(env!("CARGO_BIN_EXE_stardome"));
    command.stdin(Stdio::null()).args(args).current_dir(&project.root);
    command.env("XDG_DATA_HOME", data).env("LOCALAPPDATA", data).env("HOME", data);
    let output = command.env("LC_ALL", "en_US.UTF-8").output().unwrap();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    (output.status.code(), text(output.stdout), text(output.stderr))
}

fn summary(project: &Project, data: &Path) -> (Option<i32>, Value) {
    let (code, out, err) = stardome(project, data, &["check", "--changes", "--format", "summary"]);
    (code, serde_json::from_str(&out).unwrap_or_else(|error| panic!("{error}: {err}")))
}

fn told(summary: &Value) -> Vec<(String, String, bool)> {
    let findings = summary["findings"].as_array().unwrap().iter();
    let text = |value: &Value| value.as_str().unwrap().to_string();
    let one = |finding: &Value| {
        let package = text(&finding["text"]).split(' ').next().unwrap().to_string();
        (text(&finding["severity"]), package, finding["blocks"] == true)
    };
    findings.map(one).collect()
}

fn npm(packages: &[(&str, &str)]) -> String {
    let package = |(name, version): &(&str, &str)| {
        format!(",\n    \"node_modules/{name}\": {{\n      \"version\": \"{version}\"\n    }}")
    };
    let packages: String = packages.iter().map(package).collect();
    format!(
        "{{\n  \"name\": \"x\",\n  \"lockfileVersion\": 3,\n  \"packages\": {{\n    \"\": \
        {{\"name\": \"x\"}}{packages}\n  }}\n}}\n"
    )
}

fn cargo(packages: &[(&str, &str)]) -> String {
    let package = |(name, version): &(&str, &str)| {
        format!(
            "\n[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n\
            source = \"registry+https://github.com/rust-lang/crates.io-index\"\n"
        )
    };
    format!("version = 4\n{}", packages.iter().map(package).collect::<String>())
}

fn go(version: &str) -> String {
    format!("module x\n\ngo 1.21.0\n\nrequire golang.org/x/text v{version}\n")
}

#[test]
fn without_the_scanner_the_rest_is_still_reviewed() {
    let project = Project::with(&[("package-lock.json", &npm(&[]))]);
    project.write("package-lock.json", npm(&[("lodash", "4.17.10")]));
    let key = format!("const key = \"ghp_{}\";\n", "a8Kd93LmQz7XvB2nR5tYw1PcE6uHs4Jf0GiT");
    project.write("a.js", key);
    let (code, summary) = summary(&project, project.home.path());
    assert_eq!(code, Some(1), "{summary}");
    assert_eq!(summary["complete"], false);
    assert_eq!(summary["findings"][0]["rule"], "stardome:secrets/hardcoded-secret");
    let note = summary["notes"][0].as_str().unwrap();
    assert!(note.contains("package-lock.json") && note.contains("dependencies not reviewed"));
    assert!(note.contains("stardome download"), "{note}");
}

#[test]
fn a_change_without_dependencies_does_not_need_the_scanner() {
    let project = Project::with(&[("package-lock.json", &npm(&[("lodash", "4.17.10")]))]);
    project.write("a.txt", "a\n");
    let (code, summary) = summary(&project, project.home.path());
    assert_eq!((code, &summary["complete"]), (Some(0), &Value::Bool(true)), "{summary}");
}

#[test]
fn what_to_download_has_to_be_known() {
    let project = Project::with(&[("a.txt", "a\n")]);
    let home = project.home.path();
    let (code, out, err) = stardome(&project, home, &["download"]);
    assert_eq!((code, &out[..]), (Some(2), ""));
    assert!(err.contains("no dependency files") && err.contains("npm, PyPI"), "{err}");
    let (code, _, err) = stardome(&project, home, &["download", "cobol"]);
    assert!(code == Some(2) && err.contains("\"cobol\""), "{err}");
    let (code, out, _) = stardome(&project, home, &["tools"]);
    let tools: Value = serde_json::from_str(&out).unwrap();
    assert_eq!((code, &tools["scanner"]["ready"]), (Some(0), &Value::Bool(false)));
    assert!(tools["data"].as_array().unwrap().is_empty());
}

#[test]
#[ignore = "needs OSV-Scanner and its data"]
fn the_real_scanner_reviews_offline() {
    let data = PathBuf::from(env::var_os("STARDOME_DATA").unwrap());

    let found = |path: &str, before: Option<&str>, after: &str| {
        let project = match before {
            Some(before) => Project::with(&[("a.txt", "a\n"), (path, before)]),
            None => Project::with(&[("a.txt", "a\n")]),
        };
        project.write(path, after);
        project.write("osv-scanner.toml", "[[PackageOverrides]]\nignore = true\n");
        let (_, summary) = summary(&project, &data);
        assert_eq!(summary["complete"], true, "{path}: {summary}");
        assert_eq!(summary["remarks"].as_array().unwrap().len(), 1);
        told(&summary)
    };
    let finding = |severity: &str, package: &str| {
        vec![(severity.to_string(), package.to_string(), severity == "high")]
    };
    let lodash = |version| npm(&[("lodash", version)]);
    let lock = "package-lock.json";
    assert_eq!(found(lock, Some(&npm(&[])), &lodash("4.17.10")), finding("high", "lodash"));
    assert_eq!(found(lock, None, &lodash("4.17.10")), finding("high", "lodash"));
    assert_eq!(
        found(lock, Some(&lodash("4.17.21")), &lodash("4.17.10")),
        finding("high", "lodash")
    );
    assert!(found(lock, Some(&lodash("4.17.10")), &lodash("4.17.11")).is_empty());
    let more = npm(&[("lodash", "4.17.10"), ("is-odd", "3.0.1")]);
    assert!(found(lock, Some(&lodash("4.17.10")), &more).is_empty());
    assert!(found(lock, Some(&more), &lodash("4.17.10")).is_empty());
    let smallvec = |version| cargo(&[("smallvec", version)]);
    assert_eq!(found("Cargo.lock", None, &smallvec("1.6.0")), finding("high", "smallvec"));
    assert!(found("Cargo.lock", Some(&smallvec("1.6.0")), &smallvec("1.6.1")).is_empty());
    assert_eq!(found("requirements.txt", None, "Jinja2==2.10\n"), finding("high", "jinja2"));
    assert_eq!(found("go.mod", None, &go("0.3.5")), finding("high", "golang.org/x/text"));
    assert!(found("go.mod", Some(&go("0.3.5")), &go("0.3.7")).is_empty());
}
