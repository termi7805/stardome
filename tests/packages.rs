mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::ffi::OsString;
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{fs, thread};

use serde_json::{Value, json};
use stardome::texts::Lang;
use stardome::{Console, Limits, Registries};
use support::{Answer, Project};

const ON: &str = "[modules]\n\"stardome:packages\" = \"block\"\n";
const ABSENT: &str = "stardome:packages/nonexistent-package";
const RECENT: &str = "stardome:packages/recent-package";
const SIMILAR: &str = "stardome:packages/similar-name";

type Case = (&'static str, &'static [(&'static str, &'static str)], &'static str);
type Pages = BTreeMap<String, (u16, String)>;

struct Desk {
    project: Project,
    address: String,
    asked: Arc<Mutex<Vec<String>>>,
    pages: Arc<Mutex<Pages>>,
}

fn date(days_ago: u64) -> String {
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs() / 86400;
    let days = now - days_ago + 719_468;
    let (era, rest) = (days / 146_097, days % 146_097);
    let year = (rest - rest / 1460 + rest / 36_524 - rest / 146_096) / 365;
    let in_year = rest - (365 * year + year / 4 - year / 100);
    let shifted = (5 * in_year + 2) / 153;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year + era * 400 + u64::from(month <= 2);
    format!("{year}-{month:02}-{:02}T01:02:03Z", in_year - (153 * shifted + 2) / 5 + 1)
}

fn answer(mut stream: TcpStream, pages: &Mutex<Pages>, asked: &Mutex<Vec<String>>) {
    let mut request = Vec::new();
    for line in BufReader::new(&stream).lines().map_while(Result::ok) {
        if line.is_empty() {
            break;
        }
        request.push(line);
    }
    let path = request[0].split(' ').nth(1).unwrap().to_string();
    let (status, body) = pages.lock().unwrap().get(&path).cloned().unwrap_or((404, "no".into()));
    asked.lock().unwrap().push(request.join("\n"));
    let head = format!("HTTP/1.1 {status} X\r\nContent-Length: {}\r\n", body.len());
    let _ = write!(stream, "{head}Location: /elsewhere\r\nConnection: close\r\n\r\n{body}");
}

impl Desk {
    fn new(files: &[(&str, &str)]) -> Self {
        let project = Project::with(files);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = format!("http://{}", listener.local_addr().unwrap());
        let (asked, pages) = (Arc::new(Mutex::default()), Arc::new(Mutex::new(Pages::new())));
        let (theirs, seen) = (pages.clone(), asked.clone());
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let (theirs, seen) = (theirs.clone(), seen.clone());
                thread::spawn(move || answer(stream, &theirs, &seen));
            }
        });
        let desk = Self { project, address, asked, pages };
        desk.has("npm", "isarray", 4000);
        desk.has("PyPI", "six", 4000);
        desk.has("crates.io", "cfg-if", 4000);
        desk.has("Packagist", "psr/log", 4000);
        desk.default(ON);
        desk
    }

    fn page(&self, path: &str, status: u16, body: impl ToString) {
        self.pages.lock().unwrap().insert(path.to_string(), (status, body.to_string()));
    }

    fn has(&self, ecosystem: &str, name: &str, days_ago: u64) {
        let date = date(days_ago);
        let (path, body) = match ecosystem {
            "npm" => (
                name.replace('/', "%2F"),
                json!({"name": name, "versions": {}, "time": {"created": date}}),
            ),
            "PyPI" => {
                (format!("simple/{name}/"), json!({"name": name, "files": [{"upload-time": date}]}))
            }
            "crates.io" => (
                format!("{}/{}/{name}", &name[..2], &name[2..4]),
                json!({"name": name, "pubtime": date}),
            ),
            _ => {
                (format!("p2/{name}.json"), json!({"packages": {name: [{"published-time": date}]}}))
            }
        };
        self.page(&format!("/{ecosystem}/{path}"), 200, body);
    }

    fn default(&self, text: &str) {
        fs::write(self.project.home.path().join("settings.toml"), text).unwrap();
    }

    fn run(&self, args: &[&str]) -> Answer {
        let home = self.project.home.path();
        let limits = Limits {
            defaults: Some(home.join("settings.toml")),
            registries: Some(Registries {
                address: self.address.clone(),
                home: home.to_path_buf(),
            }),
            ..Limits::default()
        };
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let lang = Lang::En;
        let mut console = Console { out: &mut out, err: &mut err, color: false, lang };
        let args = args.iter().map(OsString::from);
        let modules = stardome::modules(lang);
        let code = stardome::run(args, &self.project.root, &modules, &limits, &mut console);
        Answer { code, out: String::from_utf8(out).unwrap(), err: String::from_utf8(err).unwrap() }
    }

    fn check(&self) -> (u8, Value) {
        let answer = self.run(&["check", "--changes", "--format", "summary"]);
        let told = serde_json::from_str(&answer.out).unwrap_or_else(|_| panic!("{}", answer.err));
        (answer.code, told)
    }

    fn asked(&self) -> BTreeSet<String> {
        let asked = std::mem::take(&mut *self.asked.lock().unwrap());
        asked.iter().map(|one| one.split(' ').nth(1).unwrap().to_string()).collect()
    }
}

fn found(told: &Value) -> Vec<(&str, &str)> {
    let findings = told["findings"].as_array().unwrap().iter();
    let ours = findings.filter(|one| one["rule"].as_str().unwrap().contains("stardome:packages"));
    ours.map(|one| (one["rule"].as_str().unwrap(), one["severity"].as_str().unwrap())).collect()
}

fn texts(told: &Value, key: &str) -> String {
    told[key]
        .as_array()
        .unwrap()
        .iter()
        .map(|one| one.as_str().unwrap())
        .collect::<Vec<_>>()
        .join("\n")
}

fn npm(names: &[&str]) -> String {
    let wanted: BTreeMap<_, _> = names.iter().map(|name| (*name, "^1.0.0")).collect();
    serde_json::to_string_pretty(&json!({"dependencies": wanted})).unwrap()
}

#[test]
fn a_package_that_does_not_exist_blocks_in_every_ecosystem() {
    for (ecosystem, file, text, name) in [
        ("npm", "package.json", npm(&["made-up-thing"]), "made-up-thing"),
        ("PyPI", "requirements.txt", "Made_Up.thing>=1 # x\n".to_string(), "made-up-thing"),
        (
            "PyPI",
            "pyproject.toml",
            "[project]\ndependencies = [\"made-up-thing\"]\n".into(),
            "made-up-thing",
        ),
        (
            "crates.io",
            "Cargo.toml",
            "[dependencies]\nmade-up-thing = \"1\"\n".into(),
            "made-up-thing",
        ),
        (
            "Packagist",
            "composer.json",
            r#"{"require": {"php": "^8", "made/up": "^1"}}"#.into(),
            "made/up",
        ),
    ] {
        let desk = Desk::new(&[("a.txt", "a\n")]);
        desk.project.write(file, text);
        let (code, told) = desk.check();
        assert_eq!((code, found(&told)), (1, vec![(ABSENT, "high")]), "{told}");
        let finding = &told["findings"][0];
        assert!(finding["text"].as_str().unwrap().contains(name), "{finding}");
        assert_eq!(finding["places"][0]["path"], file);
        assert!(finding["places"][0]["line"].is_u64(), "{finding}");
        assert_eq!(desk.asked().len(), 2, "{ecosystem}");
        desk.has(ecosystem, name, 3000);
        let (code, told) = desk.check();
        assert_eq!((code, found(&told).len()), (0, 0), "{told}");
        assert!(texts(&told, "remarks").contains("looked up on the internet"), "{told}");
    }
}

#[test]
fn a_recent_package_warns_and_an_almost_equal_name_depends_on_its_age() {
    for (name, days, rule, severity, blocks) in [
        ("brand-new-thing", 3, RECENT, "medium", 0),
        ("loadsh", 3, SIMILAR, "high", 1),
        ("loadsh", 100, SIMILAR, "medium", 0),
        ("loadsh", 2000, SIMILAR, "low", 0),
    ] {
        let desk = Desk::new(&[("package.json", &npm(&[]))]);
        desk.project.write("package.json", npm(&[name]));
        desk.has("npm", name, days);
        let (code, told) = desk.check();
        assert_eq!((code, found(&told)), (blocks, vec![(rule, severity)]), "{told}");
        assert_eq!(told["complete"], true, "{told}");
        desk.default(&format!("profile = \"strict\"\n{ON}"));
        assert_eq!(desk.check().0, u8::from(severity != "low"), "{name} {days}");
    }
}

#[test]
fn only_what_is_new_is_asked_and_only_its_name() {
    let desk = Desk::new(&[
        ("package.json", &npm(&["already-there"])),
        ("other/package.json", &npm(&["used-elsewhere"])),
    ]);
    let names = ["already-there", "used-elsewhere", "react", "new-thing"];
    desk.project.write("package.json", npm(&names).replace("\"^1.0.0\"", "\"^2.0.0\""));
    desk.has("npm", "new-thing", 900);
    assert_eq!(found(&desk.check().1).len(), 0);
    let asked = desk.asked.lock().unwrap().clone();
    let [request] = &asked[..] else { panic!("{asked:?}") };
    let lines: BTreeSet<_> = request.lines().map(str::to_lowercase).collect();
    let host = desk.address.replace("http://", "host: ");
    let expected = ["get /npm/new-thing http/1.1", &host, "user-agent: stardome", "accept: */*"];
    assert_eq!(lines, expected.map(str::to_string).into());
}

#[test]
fn a_private_package_is_never_asked() {
    let cases: &[Case] = &[
        (
            "package.json",
            &[(".npmrc", "registry=https://npm.example/\n")],
            r#"{"dependencies": {"inner": "1"}}"#,
        ),
        (
            "package.json",
            &[(".gitignore", ".npmrc\n"), (".npmrc", "registry=https://n.example\n")],
            r#"{"dependencies": {"inner": "1"}}"#,
        ),
        (
            "app/package.json",
            &[(".npmrc", "registry=https://npm.example/\n")],
            r#"{"dependencies": {"inner": "1"}}"#,
        ),
        (
            "package.json",
            &[(".npmrc", "@types:registry=https://n.example\n")],
            r#"{"dependencies": {"@types/inner": "1"}}"#,
        ),
        ("package.json", &[], r#"{"dependencies": {"@company/inner": "1"}}"#),
        (
            "package.json",
            &[("lib/package.json", r#"{"name": "inner", "private": true}"#)],
            r#"{"dependencies": {"inner": "*"}}"#,
        ),
        (
            "package.json",
            &[],
            r#"{"dependencies": {"inner": "git+ssh://git@h.example/inner.git"}}"#,
        ),
        ("package.json", &[], r#"{"dependencies": {"inner": "company/inner"}}"#),
        (
            "package.json",
            &[],
            r#"{"dependencies": {"inner": "1"}, "overrides": {"inner": "file:../inner"}}"#,
        ),
        (
            "package.json",
            &[(
                "package-lock.json",
                r#"{"packages": {"node_modules/inner": {"resolved": "https://n.example/i.tgz"}}}"#,
            )],
            r#"{"dependencies": {"inner": "1"}}"#,
        ),
        ("requirements.txt", &[], "--extra-index-url https://p.example/simple\ninner==1\n"),
        ("requirements.txt", &[], "inner @ https://p.example/inner.whl\n"),
        (
            "requirements.txt",
            &[("pyproject.toml", "[[tool.uv.index]]\nurl = \"https://p.example\"\n")],
            "inner==1\n",
        ),
        (
            "pyproject.toml",
            &[],
            "[project]\ndependencies = [\"inner\"]\n[tool.uv.sources]\ninner = { workspace = true }\n",
        ),
        (
            "pyproject.toml",
            &[],
            "[tool.poetry.dependencies]\ninner = { version = \"1\", source = \"company\" }\n",
        ),
        (
            "Cargo.toml",
            &[],
            "[dependencies]\ninner = { version = \"1\", registry = \"company\" }\n",
        ),
        (
            "Cargo.toml",
            &[],
            "[dependencies]\ninner = \"1\"\n[patch.crates-io]\ninner = { path = \"../inner\" }\n",
        ),
        (
            "Cargo.toml",
            &[(".cargo/config.toml", "[source.crates-io]\nreplace-with = \"m\"\n")],
            "[dependencies]\ninner = \"1\"\n",
        ),
        (
            "Cargo.toml",
            &[("lib/Cargo.toml", "[package]\nname = \"inner\"\n")],
            "[dependencies]\ninner = \"1\"\n",
        ),
        (
            "composer.json",
            &[],
            r#"{"require": {"company/inner": "1"}, "repositories": [{"type": "vcs", "url": "https://h.example"}]}"#,
        ),
    ];
    for (file, before, text) in cases {
        let desk = Desk::new(before);
        desk.project.write(file, text);
        let (code, told) = desk.check();
        assert_eq!((code, desk.asked().len()), (0, 0), "{file} {before:?} {text}\n{told}");
        assert!(found(&told).is_empty() && told["complete"] == true, "{told}");
        let remarks = texts(&told, "remarks");
        assert!(remarks.contains("Not looked up") && remarks.contains("inner"), "{text}\n{told}");
    }
    let desk = Desk::new(&[("package.json", &npm(&[]))]);
    fs::write(desk.project.home.path().join(".npmrc"), "registry=https://n.example\n").unwrap();
    desk.project.write("package.json", npm(&["inner", "loadsh"]));
    let (_, told) = desk.check();
    assert_eq!((desk.asked().len(), found(&told)), (0, vec![(SIMILAR, "medium")]), "{told}");
}

#[test]
fn a_change_cannot_get_a_private_name_sent_by_removing_its_registry() {
    let desk =
        Desk::new(&[("package.json", &npm(&[])), (".npmrc", "registry=https://n.example\n")]);
    desk.project.remove(".npmrc");
    desk.project.write("package.json", npm(&["inner"]));
    assert_eq!((found(&desk.check().1).len(), desk.asked().len()), (0, 0));
}

#[test]
fn a_project_cannot_turn_it_on() {
    let exception =
        "[[exceptions]]\nrule = \"stardome:packages/recent-package\"\naction = \"block\"\n";
    let everything = "[[exceptions]]\nin = \"**\"\naction = \"block\"\n";
    for (default, project, code, says) in [
        ("", "", 0, false),
        ("", ON, 3, true),
        ("", exception, 3, true),
        ("", everything, 0, false),
        ("profile = \"strict\"\n", "", 0, false),
        ("[modules]\n\"stardome:packages\" = \"off\"\n", ON, 3, true),
        (ON, "[modules]\n\"stardome:packages\" = \"off\"\n", 0, false),
    ] {
        let desk = Desk::new(&[("stardome.toml", project), ("package.json", &npm(&[]))]);
        desk.default(default);
        desk.project.write("package.json", npm(&["made-up-thing"]));
        let (got, told) = desk.check();
        assert_eq!((got, found(&told).len()), (code, 0), "{default} {project}\n{told}");
        assert_eq!(desk.asked().len(), 0, "{default} {project}");
        let notes = texts(&told, "notes");
        assert_eq!(
            notes.contains("stardome set stardome:packages block --default"),
            says,
            "{told}"
        );
        assert!(told["approvals"].as_array().unwrap().is_empty());
    }
}

#[test]
fn a_change_that_asks_for_it_is_not_enough() {
    let desk = Desk::new(&[("package.json", &npm(&[]))]);
    desk.default("");
    desk.project.write("stardome.toml", ON);
    desk.project.write("package.json", npm(&["made-up-thing"]));
    let (code, _) = desk.check();
    assert_eq!((code, desk.asked().len()), (0, 0));
}

#[test]
fn an_answer_that_is_not_clear_leaves_it_unreviewed() {
    let good = json!({"name": "other", "versions": {}, "time": {"created": date(5)}}).to_string();
    for (status, body) in [
        (429, "slow down"),
        (500, "x"),
        (403, "x"),
        (301, "x"),
        (200, "<html>login</html>"),
        (200, ""),
        (200, &good),
    ] {
        let desk = Desk::new(&[("package.json", &npm(&[]))]);
        desk.page("/npm/some-thing", status, body);
        desk.project.write("package.json", npm(&["some-thing"]));
        let (code, told) = desk.check();
        assert_eq!((code, found(&told).len()), (3, 0), "{status} {told}");
        let notes = texts(&told, "notes");
        assert!(notes.contains("package.json") && notes.contains("some-thing"), "{told}");
        assert!(!desk.asked().contains("/elsewhere"));
    }
}

#[test]
fn a_registry_that_knows_nothing_is_not_believed() {
    let desk = Desk::new(&[("package.json", &npm(&[]))]);
    desk.page("/npm/isarray", 404, "blocked");
    desk.project.write("package.json", npm(&["some-thing"]));
    let (code, told) = desk.check();
    assert_eq!((code, found(&told).len()), (3, 0), "{told}");
}

#[test]
fn without_a_connection_nothing_is_claimed() {
    let mut desk = Desk::new(&[("package.json", &npm(&[]))]);
    let closed = TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
    desk.address = format!("http://{closed}");
    desk.project.write("package.json", npm(&["some-thing", "loadsh"]));
    let (code, told) = desk.check();
    assert_eq!((code, found(&told)), (3, vec![(SIMILAR, "medium")]), "{told}");
    assert!(texts(&told, "notes").contains("cannot be reached"), "{told}");
}

#[test]
fn there_is_a_limit_of_names() {
    let desk = Desk::new(&[("package.json", &npm(&[]))]);
    let names: Vec<_> = (0..230).map(|number| format!("some-thing-{number:03}")).collect();
    names.iter().for_each(|name| desk.has("npm", name, 900));
    let names: Vec<_> = names.iter().map(String::as_str).collect();
    desk.project.write("package.json", npm(&names));
    let (code, told) = desk.check();
    assert_eq!((code, desk.asked().len()), (3, 200), "{told}");
    assert!(texts(&told, "notes").contains("too many"), "{told}");
}

#[test]
fn what_is_not_looked_at_is_told() {
    let desk = Desk::new(&[("package.json", &npm(&[]))]);
    desk.project.write("Gemfile", "gem \"thing\", \"1\"\n");
    desk.project.write("package.json", "{ broken");
    desk.project.write("requirements.txt", "../escape?x\n-r other.txt\n");
    let (code, told) = desk.check();
    assert_eq!((code, desk.asked().len()), (3, 0));
    let (notes, remarks) = (texts(&told, "notes"), texts(&told, "remarks"));
    assert!(remarks.contains("Gemfile") && notes.contains("package.json"), "{told}");
    let desk = Desk::new(&[("package.json", &npm(&[]))]);
    desk.project.write("package.json", npm(&["../../etc", "réact-thing"]));
    let (code, told) = desk.check();
    assert_eq!((code, desk.asked().len(), found(&told).len()), (3, 0, 0), "{told}");
    assert!(texts(&told, "notes").contains("not valid"), "{told}");
}

#[test]
fn the_settings_show_it_off_until_the_person_turns_it_on() {
    let desk = Desk::new(&[("a.txt", "a\n")]);
    fs::remove_file(desk.project.home.path().join("settings.toml")).unwrap();
    let own = |args: &[&str]| {
        let told: Value = serde_json::from_str(&desk.run(args).out).unwrap();
        let modules = told["modules"].as_array().unwrap().clone();
        modules.into_iter().find(|one| one["name"] == "stardome:packages").unwrap()
    };
    let shown = own(&["settings"]);
    let expected = json!(["off", "builtin", "off", false]);
    assert_eq!(json!([shown["action"], shown["from"], shown["followed"], shown["own"]]), expected);
    assert!(shown["about"].as_str().unwrap().contains("internet"));
    assert_eq!(desk.run(&["set", "stardome:packages", "warn", "--default"]).code, 0);
    let shown = own(&["settings"]);
    let expected = json!(["warn", "default", "warn", false]);
    assert_eq!(json!([shown["action"], shown["from"], shown["followed"], shown["own"]]), expected);
    assert_eq!(own(&["settings", "--default"])["action"], "warn");
    for rule in [ABSENT, RECENT, SIMILAR] {
        assert_eq!(desk.run(&["explain", rule]).code, 0);
    }
}

#[test]
fn the_same_package_in_two_files_is_asked_once() {
    let desk = Desk::new(&[("a.txt", "a\n")]);
    desk.has("npm", "some-thing", 900);
    desk.project.write("a/package.json", npm(&["some-thing"]));
    desk.project.write("b/package.json", npm(&["some-thing"]));
    desk.project.git(&["add", "--all"]);
    desk.project.write("a/package.json", npm(&["some-thing", "react"]));
    assert_eq!(desk.check().0, 0);
    assert_eq!(desk.asked.lock().unwrap().len(), 1);
}
