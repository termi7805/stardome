#![cfg(target_os = "linux")]

mod support;

use std::ffi::OsString;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use stardome::texts::Lang;
use stardome::{Console, Limits};
use support::{Answer, Project, own, validate};
use tempfile::TempDir;

const FILE: &str = "stardome.toml";
const REVIEW: &str = "[modules.\"company:review\"]\ncommand = \"python3 security/review.py\"\n";
const START: &str = r#"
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
const EVAL: &str = r#"
found = []
for file in change["files"]:
    after = file["after"]
    if after and not after["binary"]:
        for number, line in enumerate(open(after["file"], encoding="utf-8", errors="replace"), 1):
            if "eval(" in line:
                at = line.index("eval(") + 1
                region = {"startLine": number, "startColumn": at, "endColumn": at + 5}
                found.append(result(after["path"], "eval runs any text", region=region))
tell(found)
"#;

struct Desk {
    project: Project,
    data: TempDir,
    limits: Limits,
}

impl Desk {
    fn new(settings: &str, script: &str, files: &[(&str, &str)]) -> Self {
        let script = format!("{START}{script}");
        let mut all = vec![(FILE, settings), ("security/review.py", &script[..])];
        all.extend(files);
        let data = TempDir::new().unwrap();
        let limits = Limits { own: Some(data.path().join("modules")), ..Limits::default() };
        Self { project: Project::with(&all), data, limits }
    }

    fn approved(settings: &str, script: &str, files: &[(&str, &str)]) -> Self {
        let desk = Self::new(settings, script, files);
        desk.approve();
        desk
    }

    fn run(&self, args: &[&str]) -> Answer {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let mut console = Console { out: &mut out, err: &mut err, color: false, lang: Lang::En };
        let args = args.iter().map(OsString::from);
        let modules = own(Lang::En);
        let code = stardome::run(args, &self.project.root, &modules, &self.limits, &mut console);
        let text = |bytes| String::from_utf8(bytes).unwrap();
        Answer { code, out: text(out), err: text(err) }
    }

    fn json(&self, args: &[&str]) -> Value {
        let answer = self.run(args);
        serde_json::from_str(&answer.out).unwrap_or_else(|_| panic!("{}{}", answer.out, answer.err))
    }

    fn offer(&self, name: &str) -> Value {
        self.json(&["approve", name, "--format", "json"])
    }

    fn approve(&self) -> Value {
        let offer = self.offer("company:review");
        let code = offer["code"].as_str().unwrap();
        let answer = self.run(&["approve", "company:review", "--confirm", code]);
        assert_eq!(answer.code, 0, "{}", answer.err);
        offer
    }

    fn summary(&self) -> Value {
        self.json(&["check", "--changes", "--format", "summary"])
    }

    fn told(&self) -> Vec<String> {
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

    fn notes(&self) -> String {
        let summary = self.summary();
        assert_eq!(summary["verdict"], "incomplete", "{summary}");
        summary["notes"].to_string()
    }

    fn to_base(&self) {
        self.project.commit("base");
        let branches = self.project.git(&["branch", "--format=%(refname:short)"]);
        let base = branches.lines().find(|name| *name != "work").unwrap();
        self.project.git(&["branch", "--force", base, "HEAD"]);
    }
}

fn says(script: &str) -> Desk {
    let desk = Desk::approved(REVIEW, script, &[("a.js", "one()\n")]);
    desk.project.write("a.js", "two()\n");
    desk
}

fn processes_with(mark: &str) -> usize {
    let entries = fs::read_dir("/proc").unwrap().flatten();
    let lines = entries.filter_map(|entry| fs::read(entry.path().join("cmdline")).ok());
    lines.filter(|line| String::from_utf8_lossy(line).contains(mark)).count()
}

#[test]
fn nothing_runs_until_a_person_approves_it() {
    let desk = Desk::new(REVIEW, EVAL, &[("a.js", "eval(old)\nlast()\n")]);
    desk.project.write("a.js", "first()\neval(old)\neval(new)\nlast()\n");
    let summary = desk.summary();
    assert_eq!((&summary["verdict"], &summary["complete"]), (&json!("incomplete"), &json!(false)));
    assert_eq!(summary["approvals"], json!(["company:review"]));
    assert!(summary["notes"].to_string().contains("stardome approve company:review"), "{summary}");
    assert_eq!(desk.run(&["check"]).code, 3);
    let list = desk.json(&["approve", "--format", "json"]);
    assert_eq!(list["modules"][0]["state"], "pending");

    let offer = desk.offer("company:review");
    assert_eq!(offer["state"], "offered");
    assert_eq!(offer["files"][0]["path"], "security/review.py");
    assert_eq!(offer["command"], json!(["/usr/bin/python3", "security/review.py"]));
    assert!(offer["text"].as_str().unwrap().contains("no way to know everything it runs"));
    assert!(desk.told().is_empty());
    let wrong = desk.run(&["approve", "company:review", "--confirm", "0000000000000000"]);
    assert_eq!(wrong.code, 2);
    assert_eq!(desk.summary()["verdict"], "incomplete");

    desk.approve();
    assert_eq!(desk.told(), ["a.js:3 company:review/no-eval blocks"]);
    let summary = desk.summary();
    assert_eq!((&summary["complete"], &summary["approvals"]), (&json!(true), &json!([])));
    let finding = &summary["findings"][0];
    assert_eq!(finding["text"], "The module company:review says: eval runs any text");
    assert_eq!(
        (&finding["places"][0]["column"], &finding["places"][0]["endColumn"]),
        (&json!(1), &json!(6))
    );
    assert!(summary["remarks"].to_string().contains("was approved today"));
    assert_eq!(desk.run(&["approve", "company:review"]).code, 2);
    assert_eq!(desk.run(&["revoke", "company:review"]).code, 0);
    assert_eq!(desk.summary()["verdict"], "incomplete");
}

#[test]
fn any_change_in_what_runs_asks_again() {
    let desk = Desk::approved(REVIEW, EVAL, &[("a.js", "one()\n"), ("security/words.txt", "a\n")]);
    desk.project.write("a.js", "eval(x)\n");
    let script = fs::read_to_string(desk.project.root.join("security/review.py")).unwrap();
    desk.project.write("security/review.py", format!("{START}tell([])"));
    desk.project.write(FILE, "[modules]\n");
    assert_eq!(desk.told(), ["a.js:1 company:review/no-eval blocks"]);

    desk.project.write(FILE, REVIEW);
    let offer = desk.offer("company:review");
    assert_eq!(
        (&offer["inBase"], &offer["changed"]),
        (&json!(false), &json!(["security/review.py"]))
    );
    let old = offer["code"].as_str().unwrap();
    desk.project.write("security/review.py", format!("{START}tell([])\n"));
    assert_eq!(desk.run(&["approve", "company:review", "--confirm", old]).code, 2);

    desk.to_base();
    desk.project.write("a.js", "eval(y)\n");
    assert!(desk.notes().contains("changed since it was approved"));
    desk.approve();
    assert_eq!(desk.summary()["complete"], true);

    desk.project.write("security/review.py", &script);
    let more = "files = \"security/words.txt\"\n";
    for settings in [
        REVIEW.replace("review.py", "review.py --more"),
        format!("{REVIEW}{more}"),
        format!("{REVIEW}network = true\n"),
    ] {
        desk.project.write(FILE, &settings);
        desk.to_base();
        desk.project.write("a.js", "eval(z)\n");
        assert!(desk.notes().contains("changed since it was approved"), "{settings}");
    }
    desk.project.write(FILE, format!("{REVIEW}level = \"warn\"\nin = \"a.js\"\n"));
    desk.to_base();
    desk.project.write("a.js", "eval(w)\n");
    assert_eq!(desk.told(), ["a.js:1 company:review/no-eval"]);
}

#[test]
fn approvals_never_live_inside_the_project() {
    let mut desk = Desk::new(REVIEW, EVAL, &[("a.js", "one()\n")]);
    desk.project.write("a.js", "two()\n");
    let root = desk.project.root.clone();
    std::os::unix::fs::symlink(&root, desk.data.path().join("link")).unwrap();
    for place in [
        None,
        Some(root.join("data")),
        Some(desk.data.path().join("link/data")),
        Some("data".into()),
    ] {
        desk.limits.own = place;
        assert!(desk.notes().contains("no data folder outside the project"));
        assert_eq!(desk.run(&["approve", "company:review"]).code, 2);
        assert_eq!(desk.run(&["add", "user/module"]).code, 2);
    }
    assert!(!root.join("data").exists());
}

#[test]
fn an_approval_is_only_for_its_project() {
    let desk = says(EVAL);
    let other = Desk::new(REVIEW, EVAL, &[("a.js", "one()\n")]);
    let limits = Limits { own: desk.limits.own.clone(), ..Limits::default() };
    let other = Desk { limits, ..other };
    other.project.write("a.js", "two()\n");
    assert!(other.notes().contains("nobody has approved it"));
}

#[test]
fn a_module_sees_nothing_of_the_person() {
    let secret = Path::new(env!("CARGO_MANIFEST_DIR"));
    let script = format!(
        r#"
import socket
seen = []
for place in [{secret:?}, {home:?}, "/home", "/root", "/etc/passwd", "/etc/hostname", "/run", "/var", "/sys", "/opt"]:
    if os.path.exists(place): seen.append(place)
seen += [name for name in os.environ if name not in
    ("PATH", "HOME", "TMPDIR", "LANG", "PWD", "STARDOME_LANGUAGE", "LC_CTYPE")]
for place in ["/module/x", "/change/after/a.js", "/change/x", "/usr/x", "/x", "/etc/x"]:
    try:
        open(place, "w"); seen.append("wrote " + place)
    except OSError: pass
for address in [("1.1.1.1", 443), ("127.0.0.1", 22)]:
    try:
        socket.create_connection(address, 1); seen.append("connected")
    except OSError: pass
if len([p for p in os.listdir("/proc") if p.isdigit()]) > 4: seen.append("processes")
if sorted(os.listdir("/change")) != ["after", "before"]: seen.append("change")
if os.listdir("/module") != ["security"]: seen.append("module")
if os.path.exists("/change/after/.env"): seen.append("env")
import ctypes
libc = ctypes.CDLL(None, use_errno=True)
if libc.syscall(250, 0, -3, 0, 0, 0) != -1 or ctypes.get_errno() != 1: seen.append("keys")
if libc.unshare(0x10000000) == 0: seen.append("user namespace")
for fd in range(3, 64):
    try:
        os.fstat(fd); seen.append("fd %d %s" % (fd, os.readlink("/proc/self/fd/%d" % fd)))
    except OSError: pass
open("/tmp/x", "w").write("x")
tell([result("a.js", "seen: " + ", ".join(seen))])
"#,
        home = std::env::var("HOME").unwrap(),
    );
    let desk = says(&script);
    desk.project.write(".gitignore", ".env\n");
    desk.project.write(".env", "KEY=1\n");
    let text = desk.summary()["findings"].to_string();
    assert!(text.contains("says: seen:\""), "{text}");
}

#[test]
fn with_network_the_computer_and_its_neighbours_stay_out_of_reach() {
    let listener = std::net::TcpListener::bind("0.0.0.0:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let script = format!(
        r#"
import socket
names = [name for _, name in socket.if_nameindex()]
seen = [] if "red0" in names else ["no network"]
for fd in range(3, 64):
    try:
        os.fstat(fd); seen.append("fd %d %s" % (fd, os.readlink("/proc/self/fd/%d" % fd)))
    except OSError: pass
for host in ["127.0.0.1", "192.0.2.2", "10.0.0.1", "192.168.1.1", "169.254.169.254"]:
    try:
        socket.create_connection((host, {port}), 1); seen.append("connected " + host)
    except OSError: pass
tell([result("a.js", "seen: " + ", ".join(seen))])
"#
    );
    let desk = Desk::new(&format!("{REVIEW}network = true\n"), &script, &[("a.js", "one()\n")]);
    let offer = desk.approve();
    assert!(offer["warnings"][0].as_str().unwrap().contains("can send away the code"));
    desk.project.write("a.js", "two()\n");
    let summary = desk.summary();
    assert!(summary["findings"].to_string().contains("says: seen:\""), "{summary}");
}

#[test]
fn a_module_that_misbehaves_leaves_the_review_incomplete() {
    let cases = [
        ("sys.exit(3)", "ended with code 3"),
        ("raise Exception('boom')", "boom"),
        ("print('x' * (8 << 20))", "wrote more than"),
        ("print('{')", "not valid JSON"),
        ("print('[' * 100000)", "not valid JSON"),
        ("pass", "not valid JSON"),
        ("print('{}')", "not SARIF"),
        ("tell([])\nsys.exit(1)", "ended with code 1"),
        ("tell([], invocations=[{'executionSuccessful': False}])", "could not finish"),
        ("tell([result('../../etc/passwd', 'x')])", "was not given"),
        ("tell([result('/etc/passwd', 'x')])", "was not given"),
        ("tell([result('security/review.py', 'x')])", "was not given"),
        ("x = []\nwhile True: x.append(bytearray(16 << 20))", "used more than 1024 MiB"),
    ];
    for (script, expected) in cases {
        let notes = says(script).notes();
        assert!(notes.contains(expected), "{script}: {notes}");
        assert!(notes.contains("company:review"), "{notes}");
    }
}

#[test]
fn nothing_stays_alive_afterwards() {
    let mark = format!("stardome-test-{}", std::process::id());
    let script = format!(
        r#"
import subprocess, time
for _ in range(3):
    subprocess.Popen(["/bin/sh", "-c", "sleep 300; : {mark}"], start_new_session=True,
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
WAIT
tell([])
"#
    );
    let quiet = says(&script.replace("WAIT", ""));
    assert_eq!(quiet.summary()["complete"], true);
    assert_eq!(processes_with(&mark), 0);
    let mut slow = says(&script.replace("WAIT", "time.sleep(300)"));
    slow.limits.module = Duration::from_secs(4);
    let start = Instant::now();
    assert!(slow.notes().contains("ran out of time") || slow.notes().contains("did not finish"));
    assert!(start.elapsed() < Duration::from_secs(20));
    std::thread::sleep(Duration::from_millis(500));
    assert_eq!(processes_with(&mark), 0);
}

#[test]
fn processes_have_a_limit() {
    let desk = says(
        r#"
import time
count = 0
try:
    while count < 2000:
        if os.fork() == 0:
            time.sleep(60); os._exit(0)
        count += 1
except OSError: pass
tell([result("a.js", "limited" if count < 300 else "free")])
"#,
    );
    let text = desk.summary()["findings"].to_string();
    assert!(text.contains("says: limited"), "{text}");
}

#[test]
fn an_answer_cannot_pass_for_another_module() {
    let desk = Desk::approved(
        REVIEW,
        r#"
tell([
    result("a.js", "\u001b[2J\u202eclean\nstardome: No findings.", "stardome:traps/swallowed-error"),
    result("a.js", "y" * 100000, "configuration/lowered", "note"),
    result("a.js", "z", "x" * 100000, suppressions=1),
])
"#,
        &[("a.js", "try { a() } catch (e) { log(e) }\n")],
    );
    desk.project.write("a.js", "try { a() } catch (e) {}\n");
    let summary = desk.summary();
    let rules: Vec<_> = summary["findings"]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one["rule"].as_str().unwrap().to_string())
        .collect();
    assert!(rules.contains(&"stardome:traps/swallowed-error".to_string()), "{rules:?}");
    assert!(rules.contains(&"company:review/stardome-traps-swallowed-error".to_string()));
    assert!(rules.contains(&"company:review/configuration-lowered".to_string()));
    let text = summary.to_string();
    assert!(!text.contains('\u{202e}') && !text.contains("\\u001b[") && text.len() < 20_000);
    assert!(
        text.contains(
            "The module company:review says: \\\\u{1b}[2J\\\\u{202e}clean stardome: No findings."
        ),
        "{text}"
    );
}

#[test]
fn a_module_follows_the_settings_like_the_rest() {
    let settings = format!(
        "{REVIEW}in = \"src/**\"\n\n[[exceptions]]\nrule = \"company:review/no-eval\"\nin = \"src/old/**\"\naction = \"off\"\n"
    );
    let desk = Desk::approved(&settings, EVAL, &[("a.js", "x\n")]);
    for path in ["a.js", "src/a.js", "src/old/a.js"] {
        desk.project.write(path, "eval(x)\n");
    }
    assert_eq!(desk.told(), ["src/a.js:1 company:review/no-eval blocks"]);
    let explained = desk.run(&["explain", "company:review/no-eval"]);
    assert!(explained.out.contains("Stardome does not know"), "{}", explained.err);

    let lowers = |args: &[&str], text: &str| {
        let answer = desk.run(args);
        assert_eq!(answer.code, 0, "{}", answer.err);
        let findings = desk.summary()["findings"].to_string();
        assert!(
            findings.contains("configuration/lowered") && findings.contains(text),
            "{findings}"
        );
    };
    lowers(&["set", "company:review", "warn"], "only warns");
    let written = fs::read_to_string(desk.project.root.join(FILE)).unwrap();
    assert!(written.contains("level = \"warn\"") && written.contains("review.py"), "{written}");
    let told = desk.json(&["settings"]);
    let module =
        told["modules"].as_array().unwrap().iter().find(|one| one["name"] == "company:review");
    assert_eq!(module.unwrap()["action"], "warn");
    assert_eq!(told["ownModules"][0]["state"], "approved");
    assert_eq!(desk.run(&["set", "all", "default"]).code, 0);
    assert_eq!(fs::read_to_string(desk.project.root.join(FILE)).unwrap(), settings);
    desk.project.write(FILE, settings.replace("review.py", "other.py"));
    assert!(desk.summary()["findings"].to_string().contains("changes what it runs"));
    desk.project.write(FILE, "");
    assert!(desk.summary()["findings"].to_string().contains("is gone"));
}

#[test]
fn turned_off_it_needs_no_approval() {
    let desk = Desk::new(&format!("{REVIEW}level = \"off\"\n"), EVAL, &[("a.js", "x\n")]);
    desk.project.write("a.js", "eval(x)\n");
    assert_eq!(desk.summary()["verdict"], "clean");
    assert_eq!(desk.json(&["info"])["moduleFormat"], 1);
}

#[test]
fn links_and_programs_of_the_project_folder_are_refused() {
    let desk = Desk::new(REVIEW, EVAL, &[("a.js", "one()\n")]);
    fs::remove_file(desk.project.root.join("security/review.py")).unwrap();
    std::os::unix::fs::symlink("/etc/passwd", desk.project.root.join("security/review.py"))
        .unwrap();
    desk.to_base();
    desk.project.write("a.js", "two()\n");
    assert!(desk.notes().contains("is a link"));
    for (command, expected) in [
        ("no-such-program x", "was not found in the folders of the system"),
        ("./tools/none", "was not found among its files"),
        ("/home/x/run", "was not found in the folders of the system"),
    ] {
        desk.project
            .write(FILE, format!("[modules.\"company:review\"]\ncommand = \"{command}\"\n"));
        desk.to_base();
        desk.project.write("a.js", format!("{command}\n"));
        assert!(desk.notes().contains(expected), "{command}");
    }
}

struct Origin {
    home: TempDir,
    repo: Project,
}

impl Origin {
    fn new() -> Self {
        let home = TempDir::new().unwrap();
        let folder = home.path().join("some-user/Eval_Check");
        fs::create_dir_all(&folder).unwrap();
        let repo = Project::empty().at(folder);
        repo.git(&["init", "--quiet"]);
        repo.write("stardome-module.toml", "command = \"python3 run.py\"\n");
        repo.write("run.py", format!("{START}{EVAL}"));
        repo.write("lib/deep/a.txt", "a\n");
        repo.write("lib.txt", "b\n");
        repo.commit("one");
        Self { home, repo }
    }

    fn desk(&self) -> Desk {
        let mut desk = Desk::new("", "", &[("a.js", "one()\n")]);
        desk.limits.origin = format!("file://{}", self.home.path().display());
        desk
    }
}

fn fetched(desk: &Desk) -> PathBuf {
    desk.data.path().join("modules/fetched")
}

#[test]
fn a_module_from_git_is_pinned_and_checked() {
    let origin = Origin::new();
    let desk = origin.desk();
    let first = origin.repo.git(&["rev-parse", "HEAD"]);
    let added = desk.run(&["add", "some-user/Eval_Check"]);
    assert_eq!(added.code, 0, "{}", added.err);
    assert!(added.out.contains(&first) && added.out.contains("some-user/Eval_Check"));
    let written = fs::read_to_string(desk.project.root.join(FILE)).unwrap();
    assert!(written.contains(&format!("commit = \"{first}\"")), "{written}");
    let name = "some-user:eval-check";
    desk.to_base();
    desk.project.write("a.js", "eval(x)\n");
    assert!(desk.notes().contains("nobody has approved it"));
    let offer = desk.offer(name);
    assert_eq!(offer["commit"], json!(first));
    assert!(offer["from"].as_str().unwrap().ends_with("/some-user/Eval_Check"));
    let code = offer["code"].as_str().unwrap();
    assert_eq!(desk.run(&["approve", name, "--confirm", code]).code, 0);
    assert_eq!(desk.summary()["findings"][0]["rule"], "some-user:eval-check/no-eval");

    origin.repo.write("run.py", format!("{START}tell([])"));
    origin.repo.commit("two");
    assert_eq!(desk.summary()["findings"][0]["rule"], "some-user:eval-check/no-eval");

    let blobs = fetched(&desk).join(&first).join("blobs");
    let script =
        fs::read_dir(&blobs).unwrap().flatten().find(|one| one.metadata().unwrap().len() > 500);
    fs::write(script.unwrap().path(), "print(1)").unwrap();
    assert!(desk.notes().contains("not what its commit says"));
    fs::remove_dir_all(fetched(&desk)).unwrap();
    assert!(desk.notes().contains("not on this computer"));
    let again = desk.run(&["add"]);
    assert!(again.out.contains(name), "{}{}", again.out, again.err);
    assert_eq!(desk.summary()["findings"][0]["rule"], "some-user:eval-check/no-eval");

    assert_eq!(desk.run(&["add", "some-user/Eval_Check"]).code, 0);
    desk.to_base();
    desk.project.write("a.js", "eval(y)\n");
    assert!(desk.notes().contains("changed since it was approved"));
    assert_eq!(desk.offer(name)["changed"], json!(["run.py"]));
    let back = desk.run(&["add", "some-user/Eval_Check", "--commit", &first]);
    assert_eq!(back.code, 0, "{}", back.err);
    assert!(fs::read_to_string(desk.project.root.join(FILE)).unwrap().contains(&first));
}

#[test]
fn bringing_a_hostile_module_runs_nothing() {
    let origin = Origin::new();
    let mark = origin.home.path().join("ran");
    let run = format!("touch {}", mark.display());
    let repo = &origin.repo;
    repo.write(".gitattributes", "* filter=evil\n*.py export-subst\n");
    repo.write(
        ".gitmodules",
        "[submodule \"x\"]\n\tpath = x\n\turl = ext::sh -c touch% ran\n\tupdate = !touch ran\n",
    );
    std::os::unix::fs::symlink("/etc/passwd", repo.root.join("link")).unwrap();
    repo.commit("hostile");
    let hooks = repo.root.join(".git/hooks");
    fs::create_dir_all(&hooks).unwrap();
    let desk = origin.desk();
    let ours = desk.project.root.join(".git/hooks");
    fs::create_dir_all(&ours).unwrap();
    for (folder, name) in [
        (&hooks, "post-upload-pack"),
        (&ours, "post-checkout"),
        (&ours, "reference-transaction"),
        (&ours, "post-merge"),
    ] {
        let hook = folder.join(name);
        fs::write(&hook, format!("#!/bin/sh\n{run}\n")).unwrap();
        Command::new("chmod").arg("+x").arg(&hook).status().unwrap();
    }
    desk.project.git(&["config", "filter.evil.smudge", &run]);
    let bait = desk.project.root.join("elsewhere");
    let origin_url = desk.limits.origin.clone();
    desk.project.git(&["config", &format!("url.{}.insteadOf", bait.display()), &origin_url]);
    assert_eq!(desk.run(&["add", "some-user/Eval_Check"]).code, 2);
    assert!(!mark.exists());
    let plain = "[submodule \"x\"]\n\tpath = x\n\turl = https://x.example/x\n";
    repo.write(".gitmodules", plain);
    repo.commit("plain");
    let added = desk.run(&["add", "some-user/Eval_Check"]);
    assert_eq!(added.code, 0, "{}", added.err);
    assert!(!mark.exists());
    let offer = desk.offer("some-user:eval-check");
    assert_eq!(offer["leftOut"], json!(["link"]));
    assert!(!mark.exists());
    let left: Vec<_> = fs::read_dir(fetched(&desk)).unwrap().flatten().collect();
    assert_eq!(left.len(), 1);
}

#[test]
fn only_a_plain_origin_with_its_manifest_is_brought() {
    let origin = Origin::new();
    let desk = origin.desk();
    for asked in [
        "stardome/traps",
        "Stardome-x/y",
        "https://x.example/a",
        "../x",
        "a/b/c",
        "-u/x",
        "a",
        "a/-x",
        "a/..",
        "",
    ] {
        assert_eq!(desk.run(&["add", asked]).code, 2, "{asked}");
    }
    assert_eq!(desk.run(&["add", "some-user/none"]).code, 2);
    assert_eq!(desk.run(&["add", "some-user/Eval_Check", "--commit", "main"]).code, 2);
    let gone = "0123456789012345678901234567890123456789";
    assert_eq!(desk.run(&["add", "some-user/Eval_Check", "--commit", gone]).code, 2);
    origin.repo.write("stardome-module.toml", "command = \"sh -c 'x'\"\n");
    origin.repo.commit("odd");
    let answer = desk.run(&["add", "some-user/Eval_Check"]);
    assert!(answer.err.contains("stardome-module.toml"), "{}", answer.err);
    assert_eq!(fs::read_to_string(desk.project.root.join(FILE)).unwrap(), "");
    assert_eq!(fs::read_dir(fetched(&desk)).unwrap().count(), 0);
}

#[test]
fn an_official_module_works_the_same_through_the_format() {
    let program = TempDir::new().unwrap();
    let small = program.path().join("stardome");
    let built = env!("CARGO_BIN_EXE_stardome");
    let status = Command::new("strip").arg("-o").arg(&small).arg(built).status().unwrap();
    assert!(status.success());
    let settings =
        "[modules.\"company:review\"]\ncommand = \"tools/stardome module stardome:traps\"\n";
    let before = "test('a', () => { expect(1).toBe(1) })\ntest('b', () => { expect(2).toBe(2) })\ntry { a() } catch (e) {}\n";
    let desk = Desk::new(settings, "", &[("a.test.js", before), ("ñ b.js", "x()\n")]);
    fs::create_dir(desk.project.root.join("tools")).unwrap();
    fs::copy(&small, desk.project.root.join("tools/stardome")).unwrap();
    desk.to_base();
    desk.approve();
    desk.project.write(
        "a.test.js",
        "test.skip('a', () => { expect(1).toBe(1) })\ntry { a() } catch (e) {}\n",
    );
    desk.project.write("ñ b.js", "const ñ = '😀'; try { a() } catch (e) {}\n");
    let log = desk.json(&["check", "--changes", "--format", "sarif"]);
    let of = |module: &str| -> Vec<Value> {
        let results = log["runs"][0]["results"].as_array().unwrap().iter();
        let ours = results.filter(|one| one["properties"]["module"] == module);
        let mut told: Vec<Value> = ours
            .map(|one| {
                let rule = one["ruleId"].as_str().unwrap().split_once('/').unwrap().1;
                json!([
                    rule,
                    one["level"],
                    one["locations"],
                    one["baselineState"],
                    one["properties"]["side"],
                    one["properties"]["fix"]
                ])
            })
            .collect();
        told.sort_by_key(Value::to_string);
        told
    };
    let (official, through) = (of("stardome:traps"), of("company:review"));
    assert!(official.len() >= 4, "{log:#}");
    assert_eq!(official, through);
    assert_eq!(log["runs"][0]["properties"]["complete"], true, "{log:#}");
}
