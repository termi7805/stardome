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
    command.env_remove("XDG_CONFIG_HOME").env("APPDATA", data);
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

fn with_rules(rules: &str) -> Project {
    let project = Project::with(&[("package-lock.json", &npm(&[])), ("stardome.toml", rules)]);
    project.write("package-lock.json", npm(&[("lodash", "4.17.10")]));
    project
}

const ON: &str = "[modules]\n\"stardome:dependencies\" = \"warn\"\n";

#[test]
fn before_the_first_download_it_only_says_what_is_missing() {
    let project = with_rules("profile = \"strict\"\n");
    let home = project.home.path();
    let (code, told) = summary(&project, home);
    assert_eq!((code, &told["complete"]), (Some(0), &Value::Bool(true)), "{told}");
    assert!(told["notes"].as_array().unwrap().is_empty());
    let pending = &told["pending"][0];
    assert_eq!(
        (&pending["module"], &pending["kinds"][0]),
        (&"stardome:dependencies".into(), &"npm".into())
    );
    assert!(pending["size"].as_u64() > Some(200_000_000), "{pending}");
    assert!(pending["from"][0].as_str().unwrap().contains("github.com"));
    let (_, out, _) = stardome(&project, home, &["check", "--changes"]);
    assert!(out.contains("not in use") && out.contains("Dependencies not reviewed (npm)"), "{out}");
    let (_, out, _) = stardome(&project, home, &["check", "--changes", "--format", "sarif"]);
    let log = serde_json::from_str(&out).unwrap();
    support::validate(&log);
    let modules = &log["runs"][0]["properties"]["modules"];
    let own = modules.as_array().unwrap().iter().find(|one| one["name"] == "stardome:dependencies");
    assert_eq!(
        (&own.unwrap()["complete"], &own.unwrap()["pending"]["kinds"][0]),
        (&false.into(), &"npm".into())
    );
    project.write("package-lock.json", npm(&[]));
    project.write("Podfile.lock", "x");
    assert!(summary(&project, home).1["pending"].as_array().unwrap().is_empty());
}

#[test]
fn what_the_settings_say_about_dependencies_counts() {
    let project = with_rules(&ON.replace("warn", "off"));
    let (code, told) = summary(&project, project.home.path());
    assert_eq!((code, told["pending"].as_array().unwrap().len()), (Some(0), 0), "{told}");
    let excepted = "[[exceptions]]\nmodule = \"stardome:dependencies\"\naction = ";
    let project = with_rules(&format!("{excepted}\"off\"\nin = \"package-lock.json\"\n"));
    let (code, told) = summary(&project, project.home.path());
    assert_eq!((code, told["pending"].as_array().unwrap().len()), (Some(0), 0), "{told}");
    for rules in [ON, &format!("{excepted}\"warn\"\nin = \"**\"\n")] {
        let project = with_rules(rules);
        let (code, told) = summary(&project, project.home.path());
        assert_eq!((code, &told["complete"]), (Some(3), &Value::Bool(false)), "{told}");
        assert!(told["pending"].as_array().unwrap().is_empty());
    }
}

#[test]
fn after_the_first_download_what_is_missing_is_told() {
    let project = with_rules("");
    let folder = |home: &Path| match (cfg!(windows), cfg!(target_os = "macos")) {
        (false, true) => home.join("Library/Application Support/stardome"),
        _ => home.join("stardome"),
    };
    let home = project.home.path();
    let data = folder(home).join("osv/osv-scalibr/Go");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("all.zip"), "x").unwrap();
    assert_eq!(summary(&project, home).0, Some(3));
    let tools = || serde_json::from_str::<Value>(&stardome(&project, home, &["tools"]).1).unwrap();
    let told = tools();
    assert_eq!((&told["ready"], &told["needed"][0]), (&true.into(), &"npm".into()), "{told}");
    assert_eq!((&told["missing"][0], &told["missing"][1]), (&"npm".into(), &"Go".into()));
    assert_eq!((&told["data"][0]["ready"], &told["size"]), (&false.into(), &1.into()));
    assert!(told["install"].as_u64() > Some(200_000_000));
    std::fs::write(folder(home).join("mine"), "x").unwrap();
    assert_eq!(stardome(&project, home, &["download", "--remove"]).0, Some(0));
    assert!(folder(home).join("mine").exists() && !folder(home).join("osv").exists());
    assert_eq!((&tools()["ready"], summary(&project, home).0), (&false.into(), Some(0)));
    assert_eq!(stardome(&project, home, &["download", "--remove"]).0, Some(0));
    assert_eq!(stardome(&project, home, &["download", "--remove", "npm"]).0, Some(2));
}

#[test]
fn errors_are_told_to_other_programs() {
    let project = Project::with(&[("a.txt", "a\n")]);
    let home = project.home.path();
    let (code, out, err) = stardome(&project, home, &["download", "--format", "json"]);
    let event: Value = serde_json::from_str(&out).unwrap();
    assert_eq!(
        (code, &event["event"], &event["kind"]),
        (Some(2), &"error".into(), &"other".into())
    );
    assert!(err.contains(event["text"].as_str().unwrap()));
}

#[test]
fn without_the_scanner_the_rest_is_still_reviewed() {
    let project = with_rules(ON);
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

#[test]
#[ignore = "needs OSV-Scanner and its data"]
fn the_real_scanner_reviews_a_manifest_without_its_lockfile() {
    let data = PathBuf::from(env::var_os("STARDOME_DATA").unwrap());
    let found = |section: &str, wanted: &str| {
        let project = Project::with(&[("package.json", "{}\n")]);
        project.write(
            "package.json",
            format!("{{\n  \"{section}\": {{\n    \"lodash\": \"{wanted}\"\n  }}\n}}\n"),
        );
        let (_, summary) = summary(&project, &data);
        assert_eq!(summary["complete"], false, "{summary}");
        let findings = summary["findings"].as_array().unwrap();
        let texts = findings.iter().map(|finding| finding["text"].as_str().unwrap().to_string());
        assert!(findings.iter().all(|finding| finding["places"][0]["line"] == 3), "{summary}");
        let severity = told(&summary).pop().map(|one| one.0).unwrap_or_default();
        (severity, texts.collect::<String>())
    };
    let (severity, text) = found("dependencies", "4.17.10");
    assert!(severity == "high" && text.starts_with("lodash 4.17.10 has"), "{severity} {text}");
    assert_eq!(found("devDependencies", "4.17.10").0, "medium");
    let (severity, text) = found("dependencies", "^4.17.10");
    assert!(text.contains("4.17.10") && ["low", "high"].contains(&&severity[..]), "{text}");
    let (severity, text) = found("dependencies", "^3.0.0");
    assert!(severity == "high" && text.contains("any version it allows"), "{severity} {text}");
}
