#[cfg(unix)]
use std::fs;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};
#[cfg(unix)]
use tempfile::TempDir;

use super::*;
use crate::content::Content;
use crate::programs;

fn version(path: &str, text: &str) -> Option<Arc<Version>> {
    let content = Arc::new(Content::new(text.as_bytes().to_vec()));
    Some(Arc::new(Version { path: RepoPath::new(path), symlink: false, content }))
}

fn change(files: &[(&str, Option<&str>, Option<&str>)]) -> Change {
    let side = |path: &str, text: &Option<&str>| text.and_then(|text| version(path, text));
    let file = |(path, before, after): &(&str, Option<&str>, Option<&str>)| {
        File::new(side(path, before), side(path, after))
    };
    Change::new(files.iter().map(file).collect())
}

fn deadline() -> Instant {
    Instant::now() + Duration::from_secs(20)
}

#[cfg(unix)]
fn cargo(packages: &[(&str, &str)]) -> String {
    let package = |(name, version): &(&str, &str)| {
        format!("[[package]]\nname = \"{name}\"\nversion = \"{version}\"\n\n")
    };
    format!("version = 4\n\n{}", packages.iter().map(package).collect::<String>())
}

#[cfg(unix)]
fn flawed(name: &str, version: &str, flaws: &[(&str, &str, Option<&str>)]) -> Value {
    let record = |(id, _, fixed): &(&str, &str, Option<&str>)| {
        let mut events = vec![json!({"introduced": "0"})];
        events.extend(fixed.map(|fixed| json!({"fixed": fixed})));
        json!({"id": id, "affected": [{
            "package": {"ecosystem": "crates.io", "name": name},
            "ranges": [{"type": "SEMVER", "events": events}],
        }]})
    };
    json!({
        "package": {"name": name, "version": version, "ecosystem": "crates.io"},
        "vulnerabilities": flaws.iter().map(record).collect::<Vec<_>>(),
        "groups": flaws.iter().map(|(id, score, _)| {
            json!({"ids": [id], "aliases": [id], "max_severity": score})
        }).collect::<Vec<_>>(),
    })
}

#[cfg(unix)]
fn answer(sources: &[(usize, Vec<Value>)]) -> Value {
    let source = |(number, packages): &(usize, Vec<Value>)| {
        let path = format!("HOME/{number}/Cargo.lock");
        json!({"source": {"path": path, "type": "lockfile"}, "packages": packages})
    };
    json!({"results": sources.iter().map(source).collect::<Vec<_>>()})
}

#[cfg(unix)]
fn with_script(home: &Path, script: &str) -> Dependencies {
    use std::os::unix::fs::PermissionsExt;
    let place = home.join(format!("osv-scanner-{}", toolbox::VERSION));
    fs::write(&place, script).unwrap();
    fs::set_permissions(&place, fs::Permissions::from_mode(0o700)).unwrap();
    let sum = Box::leak(toolbox::sum(&place).unwrap().into_boxed_str());
    let release = toolbox::Release { file: "", size: script.len() as u64, sum };
    let toolbox = Toolbox { release: Some(release), folder: Some(home.to_path_buf()) };
    Dependencies { lang: Lang::En, toolbox }
}

#[cfg(unix)]
fn with_answer(home: &Path, answer: &Value, days: u64) -> Dependencies {
    let place = home.join("osv/osv-scalibr/crates.io");
    fs::create_dir_all(&place).unwrap();
    fs::write(place.join("all.zip"), "data").unwrap();
    let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
    let sum = toolbox::sum(&place.join("all.zip")).unwrap();
    let record = json!({"size": 4, "sha256": sum, "tag": "", "checked": now - days * 86400});
    fs::write(place.join("stardome.json"), record.to_string()).unwrap();
    let script = format!(
        "#!/bin/sh\nfor last; do :; done\nsed \"s|HOME|$last|g\" <<'END'\n{answer}\nEND\nexit 1\n"
    );
    with_script(home, &script)
}

#[cfg(unix)]
fn told(module: &Dependencies, change: &Change) -> Report {
    let mut reports = module.review_together(&[change, &change.starting_point()], deadline());
    let reports = reports.as_mut().unwrap();
    assert!(reports[1].findings.is_empty() && reports[1].unreviewed.is_empty());
    std::mem::take(&mut reports[0])
}

#[cfg(unix)]
fn compared(before: Value, after: Value) -> Report {
    let home = TempDir::new().unwrap();
    let module = with_answer(home.path(), &answer(&[(0, vec![after]), (1, vec![before])]), 0);
    let (old, new) = (cargo(&[("a", "1.0.0")]), cargo(&[("a", "1.1.0")]));
    told(&module, &change(&[("x/Cargo.lock", Some(&old), Some(&new))]))
}

#[cfg(unix)]
#[test]
fn only_what_gets_worse_is_told() {
    let one = ("CVE-1", "9.0", Some("2.0.0"));
    let two = ("CVE-2", "7.5", Some("1.2.0"));
    let old = |flaws: &[_]| flawed("a", "1.0.0", flaws);
    let new = |flaws: &[_]| flawed("a", "1.1.0", flaws);
    for (before, after) in
        [(&[one, two][..], &[one, two][..]), (&[one, two], &[two]), (&[one], &[])]
    {
        let report = compared(old(before), new(after));
        assert!(report.findings.is_empty() && report.unreviewed.is_empty(), "{report:?}");
        assert!(
            report.remarks[0].contains("crates.io, from ") && report.remarks[0].contains("today")
        );
    }
    let report = compared(old(&[one]), new(&[one, two]));
    let [finding] = &report.findings[..] else { panic!("{report:?}") };
    assert_eq!((finding.severity, &finding.detail[..]), (Severity::High, "CVE-2"));
    assert!(finding.explanation.contains("a 1.1.0 brings 1 known vulnerability that was not"));
    assert!(finding.fix.contains("1.2.0"), "{}", finding.fix);
    let text = cargo(&[("a", "1.1.0")]);
    let range = finding.location.range.clone().unwrap();
    assert_eq!(&text[range], "a\"\nversion = \"1.1.0");
    let report = compared(old(&[one]), new(&[two]));
    assert_eq!(report.findings[0].severity, Severity::Medium, "it is better than before");
}

#[cfg(unix)]
#[test]
fn a_new_package_with_flaws_is_told() {
    let home = TempDir::new().unwrap();
    let bad = flawed("bad", "1.0.0", &[("MAL-1", "", None), ("CVE-3", "9.9", None)]);
    let flaws =
        [("CVE-1", "", Some("1.5.0")), ("CVE-2", "3.0", Some("0.9.0")), ("CVE-3", "5.0", None)];
    let module = with_answer(
        home.path(),
        &answer(&[(0, vec![flawed("a", "1.0.0", &flaws), bad, flawed("ok", "1.0.0", &[])])]),
        0,
    );
    let text = cargo(&[("a", "1.0.0"), ("bad", "1.0.0"), ("ok", "1.0.0")]);
    let report = told(&module, &change(&[("Cargo.lock", None, Some(&text))]));
    let rules: Vec<_> = report.findings.iter().map(|one| (&one.rule[..], one.severity)).collect();
    assert_eq!(rules, [(RULES[1], Severity::High), (RULES[0], Severity::Medium)]);
    assert!(report.findings[0].explanation.contains("(MAL-1)"));
    assert!(report.findings[1].fix.contains("1.5.0 or later: it fixes 1 of 3"));
}

#[cfg(unix)]
#[test]
fn moving_to_another_lockfile_is_not_new() {
    let home = TempDir::new().unwrap();
    let flaw = [("CVE-1", "9.0", None)];
    let packages = || vec![flawed("a", "1.0.0", &flaw)];
    let module = with_answer(home.path(), &answer(&[(0, packages()), (1, packages())]), 0);
    let text = cargo(&[("a", "1.0.0")]);
    let moved = change(&[("Cargo.lock", None, Some(&text)), ("x/Cargo.lock", Some(&text), None)]);
    assert!(told(&module, &moved).findings.is_empty());
}

#[cfg(unix)]
#[test]
fn old_or_missing_data_is_told() {
    let home = TempDir::new().unwrap();
    let text = cargo(&[("a", "1.0.0")]);
    let new = change(&[("Cargo.lock", None, Some(&text))]);
    let packages = answer(&[(0, vec![flawed("a", "1.0.0", &[])])]);
    let report = told(&with_answer(home.path(), &packages, OLD), &new);
    assert!(report.unreviewed.is_empty() && report.remarks[0].contains("30 days old"));
    let module = with_answer(home.path(), &packages, OLD + 1);
    let report = told(&module, &new);
    assert!(report.unreviewed[0].1.contains("31 days old"), "{report:?}");
    fs::write(home.path().join("osv/osv-scalibr/crates.io/all.zip"), "else").unwrap();
    let report = told(&module, &new);
    assert!(report.unreviewed[0].1.contains("is damaged") && report.remarks.is_empty());
    fs::remove_dir_all(home.path().join("osv")).unwrap();
    let report = told(&module, &new);
    assert!(report.unreviewed[0].1.contains("stardome download crates.io"), "{report:?}");
}

#[cfg(unix)]
#[test]
fn a_scanner_that_fails_is_never_a_clean_result() {
    let text = cargo(&[("a", "1.0.0")]);
    let new = change(&[("Cargo.lock", None, Some(&text)), ("deno.lock", None, Some("{}"))]);
    let empty = "echo '{\"results\": []}'";
    let scripts = [
        ("exit 0", "is not understood"),
        ("echo nonsense", "is not understood"),
        ("echo '{}'", "is not understood"),
        ("echo what >&2; echo '{\"results\": []}'", "is not understood"),
        ("kill -9 $$", "is not understood"),
        (&format!("{empty}; exit 127"), "is not understood"),
        ("sleep 30", "did not finish in time"),
        (
            "for last; do :; done; echo \"Error running x: $last/0/Cargo.lock: bad\" >&2; exit 128",
            "does not understand the file",
        ),
    ];
    for (script, expected) in scripts {
        let home = TempDir::new().unwrap();
        let module = with_script(home.path(), &format!("#!/bin/sh\n{script}\n"));
        let soon = Instant::now() + Duration::from_millis(700);
        let report = module.review(&new, soon).unwrap();
        assert!(report.findings.is_empty());
        let notes: Vec<_> = report.unreviewed.iter().map(|(_, what)| &what[..]).collect();
        assert_eq!(notes.len(), 2, "{script}: {notes:?}");
        assert!(notes.iter().any(|note| note.contains(expected)), "{script}: {notes:?}");
    }
}

#[cfg(unix)]
#[test]
fn a_scanner_that_is_not_the_right_one_does_not_run() {
    let home = TempDir::new().unwrap();
    let mark = home.path().join("ran");
    let module = with_script(home.path(), &format!("#!/bin/sh\ntouch '{}'\n", mark.display()));
    let text = cargo(&[("a", "1.0.0")]);
    let new = change(&[("Cargo.lock", None, Some(&text))]);
    module.review(&new, deadline()).unwrap();
    assert!(mark.exists());
    fs::remove_file(&mark).unwrap();
    let nothing = change(&[("a.txt", None, Some("a")), ("Cargo.lock", Some(&text), None)]);
    let report = module.review(&nothing, deadline()).unwrap();
    assert!(report.unreviewed.is_empty() && !mark.exists(), "there was nothing to scan");
    let place = home.path().join(format!("osv-scanner-{}", toolbox::VERSION));
    let other = fs::read_to_string(&place).unwrap().replace("touch", "touch  ");
    fs::write(&place, other).unwrap();
    let report = module.review(&new, deadline()).unwrap();
    assert!(report.unreviewed[0].1.contains("not the authentic one") && !mark.exists());
}

#[test]
fn what_cannot_be_reviewed_is_told() {
    let toolbox = Toolbox { release: None, folder: None };
    let module = Dependencies { lang: Lang::En, toolbox };
    let notes = |files: &[(&str, Option<&str>, Option<&str>)]| {
        let report = module.review(&change(files), deadline()).unwrap();
        assert!(report.findings.is_empty());
        report.unreviewed.into_iter().map(|(_, what)| what).collect::<Vec<_>>()
    };
    let plain = r#"{"version": "1"}"#;
    let more = r#"{"version": "1", "dependencies": {"a": "1"}}"#;
    let any = r#"{"version": "1", "dependencies": {"a": "*"}}"#;
    let both = notes(&[("package.json", Some(plain), Some(more))]).join(" ");
    assert!(
        both.contains("no lockfile changes") && both.contains("none for this system"),
        "{both}"
    );
    for (files, expected) in [
        (("package.json", Some(plain), Some(any)), Some("no lockfile changes with them")),
        (("package.json", None, Some(any)), Some("no lockfile changes with them")),
        (("package.json", Some(more), Some(plain)), None),
        (("package.json", Some(plain), Some(r#"{"version": "2"}"#)), None),
        (("node_modules/a/package.json", None, Some(more)), None),
        (("Podfile.lock", None, Some("x")), Some("this kind of project")),
        (("build.gradle", Some("a\n"), Some("api 'a:b:1'\n")), Some("no lockfile")),
        (("Cargo.lock", None, Some("x")), Some("there is none for this system")),
        (("src/main.rs", None, Some("x")), None),
    ] {
        let notes = notes(&[files]);
        match expected {
            Some(expected) => {
                assert!(notes.len() == 1 && notes[0].contains(expected), "{files:?}: {notes:?}");
            }
            None => assert!(notes.is_empty(), "{files:?}: {notes:?}"),
        }
    }
}

#[test]
fn a_manifest_is_covered_by_the_lockfile_above_it() {
    let lock = |path: &str| Lock {
        version: version(path, "").unwrap(),
        kind: kinds::of(&RepoPath::new(path)).unwrap(),
        after: 0,
        before: None,
    };
    let told = |lockfile: &str, manifest: &str, listed: &str| {
        let path = RepoPath::new(manifest);
        let kind = kinds::of(&path).unwrap();
        let mut added = Declared::default();
        added.named.insert("a-b".to_string(), vec!["1".to_string()]);
        let view = View {
            locks: vec![lock(lockfile)],
            asked: Vec::new(),
            gone: Vec::new(),
            manifests: vec![Manifest { path, kind, added }],
        };
        let package = Package {
            ecosystem: kind.ecosystem.to_string(),
            name: listed.to_string(),
            version: "1".to_string(),
            only_development: false,
            flaws: Vec::new(),
        };
        let answer = Answer { files: vec![Some(vec![package])], ..Answer::default() };
        uncovered(&view, Some(&answer)).pop().map(|(_, what)| what)
    };
    assert_eq!(told("package-lock.json", "web/package.json", "a-b"), None);
    assert_eq!(told("uv.lock", "pyproject.toml", "A_B"), None);
    assert_eq!(told("requirements.txt", "requirements.in", "a-b"), None);
    assert_eq!(told("requirements.txt", "pyproject.toml", "a-b"), Some(Unread::NoLock));
    assert_eq!(told("api/package-lock.json", "web/package.json", "a-b"), Some(Unread::NoLock));
    assert_eq!(told("Cargo.lock", "package.json", "a-b"), Some(Unread::NoLock));
    let missing = Some(Unread::NotInLock(vec!["a-b".to_string()]));
    assert_eq!(told("yarn.lock", "package.json", "other"), missing);
}

#[test]
fn each_package_is_found_in_its_lockfile() {
    let found = |path: &str, text: &str, name: &str, number: &str| {
        let version = version(path, text).unwrap();
        let ecosystem = kinds::of(&version.path).unwrap().ecosystem;
        let package = Package {
            ecosystem: ecosystem.to_string(),
            name: name.to_string(),
            version: number.to_string(),
            only_development: false,
            flaws: Vec::new(),
        };
        let finder = Finder::new(&version, ecosystem);
        let place = finder.find(&package)?;
        Some((text[place.clone()].to_string(), finder.is_local(&place)))
    };
    let npm = "\"dependencies\": {\"a\": \"1.0.0\"}\n\"node_modules/b/node_modules/a\": {\n\
        \"version\": \"2.0.0\"\n\"node_modules/a\": {\n\"version\": \"1.0.0\"\n";
    let place = found("package-lock.json", npm, "a", "2.0.0").unwrap().0;
    assert_eq!(place, "a\": {\n\"version\": \"2.0.0");
    let python = "[[package]]\nname = \"zope_x\"\nversion = \"1.0\"\nsource = { editable = \".\" }\n\
        \n[[package]]\nname = \"b\"\nversion = \"1.0\"\nsource = { registry = \"u\" }\n";
    assert!(found("uv.lock", python, "zope.x", "1.0").unwrap().1);
    assert!(!found("uv.lock", python, "b", "1.0").unwrap().1);
    let go = "require (\n\tx.org/a/b v1.0.0\n\tx.org/a v1.0.0\n)\n";
    assert_eq!(found("go.mod", go, "x.org/a", "1.0.0").unwrap().0, "x.org/a v1.0.0");
    let swift = "\"location\": \"https://x.org/a/b.git\",\n\"version\": \"1.0.0\"\n";
    let place = found("Package.resolved", swift, "x.org/a/b", "1.0.0").unwrap().0;
    assert!(place.starts_with("x.org/a/b.git") && place.ends_with("1.0.0"), "{place}");
    let dart = "  http:\n    description:\n      name: http\n      url: \"https://pub.dev\"\n    \
        version: \"0.13.0\"\n";
    let place = found("pubspec.lock", dart, "http", "0.13.0").unwrap().0;
    assert!(place.starts_with("http\n") && place.ends_with("0.13.0"), "{place}");
    let gradle = "g:core:1.10=a\ng:core:1.1=a\n";
    assert_eq!(found("gradle.lockfile", gradle, "g:core", "1.1").unwrap().0, "g:core:1.1");
    assert_eq!(found("go.mod", go, "x.org/c", "1.0.0"), None);
}

#[test]
fn the_right_fix_is_chosen() {
    let of = |events: Value| {
        let told = json!({
            "package": {"name": "a", "version": "2.3.0", "ecosystem": "npm"},
            "vulnerabilities": [{"id": "X", "affected": [
                {"package": {"ecosystem": "npm", "name": "other"},
                 "ranges": [{"type": "SEMVER", "events": [{"introduced": "0"}, {"fixed": "9"}]}]},
                {"package": {"ecosystem": "npm", "name": "a"},
                 "ranges": [{"type": "SEMVER", "events": events}]},
            ]}],
            "groups": [{"ids": ["X"], "aliases": ["X", "CVE-9"], "max_severity": "7.0"}],
        });
        let sources =
            json!({"results": [{"source": {"path": "/h/files/0/a"}, "packages": [told]}]});
        let answer = programs::Answer {
            code: Some(1),
            out: sources.to_string().into_bytes(),
            err: Vec::new(),
        };
        let mut answer = scanner::read(answer, Path::new("/h"), 1).unwrap();
        let mut packages = answer.files.remove(0).unwrap();
        packages.remove(0).flaws.remove(0)
    };
    let ranges = json!([{"introduced": "1.0.0"}, {"fixed": "1.9.0"}, {"introduced": "2.0.0"}, {"fixed": "2.4.0"}]);
    let flaw = of(ranges);
    assert_eq!((flaw.fix.as_deref(), &flaw.shown[..]), (Some("2.4.0"), "CVE-9"));
    assert_eq!(flaw.severity, Severity::High);
    assert_eq!(of(json!([{"introduced": "0"}, {"last_affected": "3.0.0"}])).fix, None);
}

#[cfg(unix)]
struct Server {
    home: TempDir,
    curl: std::path::PathBuf,
    toolbox: Toolbox,
}

#[cfg(unix)]
impl Server {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;
        let home = TempDir::new().unwrap();
        let files = home.path().join("server");
        fs::create_dir(&files).unwrap();
        fs::write(files.join("scanner"), "scanner").unwrap();
        for name in ["npm", "Go"] {
            fs::write(files.join(name), format!("PK\x03\x04{name}PK\x05\x06")).unwrap();
        }
        let sum = Box::leak(toolbox::sum(&files.join("scanner")).unwrap().into_boxed_str());
        let curl = home.path().join("curl");
        let script = "#!/bin/sh\ncd \"${0%/*}/server\"\n\
            for word; do case $before in --output) to=$word;; esac; before=$word\n\
            case $word in *vulnerabilities*) name=${word%/all.zip}; name=${name##*/};;\n\
            https:*) name=scanner;; --head) head=1;; esac; done\n\
            [ -e \"$name\" ] || exit 6\n\
            if [ \"$head\" ]; then\n\
            printf 'content-length: %s\\r\\netag: %s\\r\\n' $(wc -c < $name) $(cksum < $name | tr -d ' ')\n\
            elif [ -e slow-$name ]; then head -c 3 $name > \"$to\"; exec sleep 30\n\
            else cat $name > \"$to\"; fi\n";
        fs::write(&curl, script).unwrap();
        fs::set_permissions(&curl, fs::Permissions::from_mode(0o700)).unwrap();
        let release = toolbox::Release { file: "scanner", size: 7, sum };
        let folder = home.path().join("data");
        let toolbox = Toolbox { release: Some(release), folder: Some(folder) };
        Self { home, curl, toolbox }
    }

    fn file(&self, name: &str) -> std::path::PathBuf {
        self.home.path().join("server").join(name)
    }

    fn get(
        &self,
        names: &[&'static str],
        stop_at: Option<&str>,
    ) -> Result<(u64, u64), toolbox::Trouble> {
        let mut last = (0, 0);
        let mut tell = |event: download::Event| match event {
            download::Event::Plan { .. } => true,
            download::Event::Progress { what, done, total } => {
                assert!(done >= last.0 && done <= total);
                last = (done, total);
                stop_at.is_none_or(|stop| what != stop)
            }
        };
        download::download(&self.toolbox, &self.curl, names.iter().copied(), &mut tell)?;
        Ok(last)
    }

    fn drafts(&self) -> usize {
        let mut folders = vec![self.home.path().join("data")];
        let mut drafts = 0;
        while let Some(folder) = folders.pop() {
            for entry in fs::read_dir(folder).unwrap().flatten() {
                match entry.path().is_dir() {
                    true => folders.push(entry.path()),
                    false => {
                        drafts += usize::from(entry.path().extension().is_some_and(|e| e == "part"))
                    }
                }
            }
        }
        drafts
    }
}

#[cfg(unix)]
#[test]
fn a_download_leaves_everything_or_nothing() {
    let server = Server::new();
    let toolbox = &server.toolbox;
    assert_eq!(toolbox.missing_size(&["Go"]), Some(7 + toolbox::usual_size("Go")));
    fs::write(server.file("slow-npm"), "").unwrap();
    let start = Instant::now();
    assert_eq!(server.get(&["Go", "npm"], Some("npm")), Err(toolbox::Trouble::Stopped));
    assert!(start.elapsed() < Duration::from_secs(10));
    assert!(!toolbox.is_set_up() && toolbox.scanner().is_ok() && server.drafts() == 0);

    fs::remove_file(server.file("slow-npm")).unwrap();
    assert_eq!(server.get(&["Go", "npm"], None), Ok((21, 21)));
    assert!(toolbox.data("Go").is_ok() && toolbox.data("npm").is_ok() && server.drafts() == 0);
    assert_eq!(server.get(&["Go", "npm"], None), Ok((0, 0)), "nothing has changed");

    fs::write(server.file("npm"), "PK\x03\x04morePK\x05\x06").unwrap();
    fs::write(server.file("slow-npm"), "").unwrap();
    assert_eq!(server.get(&["npm"], Some("npm")), Err(toolbox::Trouble::Stopped));
    assert_eq!(toolbox.data("npm").unwrap().size, 11, "what was there stays");
    fs::remove_file(server.file("npm")).unwrap();
    let failed = server.get(&["npm"], None).unwrap_err();
    assert_eq!(failed.kind(), "connection");
    fs::write(server.file("npm"), "something else").unwrap();
    fs::remove_file(server.file("slow-npm")).unwrap();
    assert_eq!(server.get(&["npm"], None).unwrap_err().kind(), "changed");
    assert!(toolbox.data("npm").is_ok() && server.drafts() == 0);

    toolbox.remove().unwrap();
    assert!(
        !toolbox.is_set_up() && toolbox.size() == 0 && !server.home.path().join("data").exists()
    );
}

#[cfg(unix)]
#[test]
fn only_abandoned_drafts_are_cleared() {
    let server = Server::new();
    server.get(&["Go"], None).unwrap();
    let folder = server.home.path().join("data");
    let drafts =
        [folder.join("osv/osv-scalibr/Go/all.zip.1.part"), folder.join("osv-scanner-1.1.part")];
    for draft in &drafts {
        fs::write(draft, "x").unwrap();
    }
    server.toolbox.clear_leftovers();
    assert_eq!(server.drafts(), 2);
    for draft in &drafts {
        let old = std::time::SystemTime::now() - Duration::from_secs(3600);
        fs::File::options().write(true).open(draft).unwrap().set_modified(old).unwrap();
    }
    server.toolbox.clear_leftovers();
    assert_eq!(server.drafts(), 0);
    assert!(server.toolbox.data("Go").is_ok() && server.toolbox.scanner().is_ok());
}

#[cfg(unix)]
#[test]
fn a_manifest_without_its_lockfile_is_reviewed() {
    let home = TempDir::new().unwrap();
    let scanned = |flaw: Value, listed: &str| {
        let package = json!({
            "package": {"name": "a", "version": "4.1.0", "ecosystem": "npm"},
            "vulnerabilities": [flaw],
            "groups": [{"ids": [flaw["id"]], "aliases": [], "max_severity": "9.0"}],
        });
        let other = json!({"package": {"name": listed, "version": "1.0.0", "ecosystem": "npm"}});
        let source = |number: usize, package: &Value| {
            json!({
                "source": {"path": format!("HOME/files/{number}/package-lock.json")},
                "packages": [package],
            })
        };
        json!({"results": [source(0, &package), source(1, &other)]}).to_string()
    };
    let flaw = |events: Value| {
        json!({"id": "GHSA-1", "affected": [{
            "package": {"ecosystem": "npm", "name": "a"},
            "ranges": [{"type": "SEMVER", "events": events}],
        }]})
    };
    let told = |wanted: &str, events: Value, lock: Option<&str>| {
        let answer = scanned(flaw(events), lock.unwrap_or("-"));
        let count = 1 + usize::from(lock.is_some());
        let answer = match count {
            1 => {
                let mut one: Value = serde_json::from_str(&answer).unwrap();
                one["results"].as_array_mut().unwrap().truncate(1);
                one.to_string()
            }
            _ => answer,
        };
        let script = format!(
            "#!/bin/sh\nfor last; do :; done\nsed \"s|HOME|${{last%/files}}|g\" <<'END'\n{answer}\nEND\nexit 1\n"
        );
        let module = with_script(home.path(), &script);
        let text = format!("{{\"dependencies\": {{\"a\": \"{wanted}\"}}}}");
        let mut files = vec![("package.json", Some("{}"), Some(&text[..]))];
        files.extend(lock.map(|_| ("package-lock.json", Some("{}"), Some("{ }"))));
        let report = module.review(&change(&files), deadline()).unwrap();
        assert!(
            report.unreviewed.iter().any(|(_, what)| what.contains("lockfile"))
                || lock == Some("a")
        );
        let one = |finding: &Finding| {
            let place = finding.location.range.clone().unwrap();
            assert!(text[place].contains('a'));
            (finding.severity, finding.explanation.clone())
        };
        report.findings.iter().map(one).collect::<Vec<_>>()
    };
    let until = |fixed: &str| json!([{"introduced": "0"}, {"fixed": fixed}]);
    let exact = told("4.1.0", until("4.2.0"), None);
    assert!(exact[0].0 == Severity::High && exact[0].1.starts_with("a 4.1.0 has"), "{exact:?}");
    let all = told("^4.1.0", until("5.0.1"), None);
    assert!(all[0].0 == Severity::High && all[0].1.contains("any version it allows"), "{all:?}");
    let endless = told(">=4.1.0", json!([{"introduced": "0"}]), None);
    assert!(endless[0].0 == Severity::High, "{endless:?}");
    for (wanted, events) in [
        ("^4.1.0", until("4.2.0")),
        (">=4.1.0", until("5.0.0")),
        ("^4.1.0", json!([{"introduced": "0"}, {"last_affected": "4.1.0"}])),
    ] {
        let some = told(wanted, events, None);
        assert_eq!(some[0].0, Severity::Low, "{some:?}");
        assert!(some[0].1.contains("allows version 4.1.0") && some[0].1.contains("no way to know"));
    }
    assert_eq!(told("4.1.0", until("4.2.0"), Some("b")).len(), 1);
    assert!(told("4.1.0", until("4.2.0"), Some("a")).is_empty());
}
