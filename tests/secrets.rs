mod support;

use std::cell::Cell;
use std::fs;
use std::process::Command;

use serde_json::Value;
use stardome::texts::Lang;
use support::{Answer, Project, results, unreviewed};

struct Desk {
    project: Project,
}

impl Desk {
    fn new(project: Project) -> Self {
        fs::create_dir(project.home.path().join("tmp")).unwrap();
        Self { project }
    }

    fn check(&self, args: &[&str]) -> Answer {
        self.run(&[&["check"], args].concat())
    }

    fn run(&self, args: &[&str]) -> Answer {
        let home = self.project.home.path();
        let output = Command::new(env!("CARGO_BIN_EXE_stardome"))
            .args(args)
            .current_dir(&self.project.root)
            .env("HOME", home)
            .env_remove("XDG_CONFIG_HOME")
            .env("XDG_DATA_HOME", home.join("data"))
            .env("TMPDIR", home.join("tmp"))
            .stdin(std::process::Stdio::null())
            .output()
            .unwrap();
        let text = |bytes| String::from_utf8(bytes).unwrap();
        let code = output.status.code().unwrap() as u8;
        Answer { code, out: text(output.stdout), err: text(output.stderr) }
    }

    fn sarif(&self, args: &[&str]) -> Value {
        let answer = self.check(&[args, &["--format", "sarif"]].concat());
        let log = serde_json::from_str(&answer.out).unwrap();
        support::validate(&log);
        log
    }

    fn leaves_nothing_behind(&self) {
        let home = self.project.home.path();
        assert_eq!(fs::read_dir(home.join("tmp")).unwrap().count(), 0);
        assert!(!home.join("data").exists());
    }
}

fn said(es: &'static str, en: &'static str) -> &'static str {
    if Lang::system() == Lang::Es { es } else { en }
}

const ODD: (&str, &str) = if cfg!(unix) {
    ("odd \"\n+++ b.py", "odd%20%22%0A%2B%2B%2B%20b.py")
} else {
    ("odd b.py", "odd%20b.py")
};

thread_local!(static SEED: Cell<u64> = const { Cell::new(0x5eed_0fa5_7a2d) });

fn random(length: usize) -> String {
    let letters = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
    let mut seed = SEED.get();
    let next = |_| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        char::from(letters[(seed >> 20) as usize % letters.len()])
    };
    let made = (0..length).map(next).collect();
    SEED.set(seed);
    made
}

fn fake() -> String {
    format!("{}{}", "gh", "p_") + &random(36)
}

#[test]
fn a_key_is_found_and_never_repeated() {
    let (old, new) = (fake(), fake());
    let project = Project::with(&[("a.py", &format!("one\nk = '{old}'\n"))]);
    let desk = Desk::new(project);
    desk.project.write("a.py", format!("zero\none\nk = '{old}'\nñ = '{new}'"));
    desk.project.write(ODD.0, format!("{new}\r\n"));
    let answer = desk.check(&["--changes"]);
    assert_eq!(answer.code, 1, "{}{}", answer.out, answer.err);
    assert!(answer.out.contains("a.py:4:6  stardome:secrets/hardcoded-secret"), "{}", answer.out);
    assert!(
        answer.out.contains(said("(tipo: github-pat)", "(type: github-pat)")),
        "{}",
        answer.out
    );
    let log = desk.sarif(&["--changes"]);
    let known = ("unchanged".to_string(), "a.py".to_string(), 3);
    let added = ("new".to_string(), "a.py".to_string(), 4);
    let odd = ("new".to_string(), ODD.1.to_string(), 1);
    assert_eq!(results(&log), [known, added, odd]);
    for text in [answer.out, answer.err, log.to_string()] {
        for key in [&old, &new] {
            assert!(!text.contains(&key[..12]) && !text.contains(&key[13..]), "{text}");
        }
    }
    desk.leaves_nothing_behind();
}

#[test]
fn what_was_there_is_told_from_what_is_new() {
    let (old, moved) = (fake(), fake());
    let project = Project::with(&[("a.py", &format!("k = '{old}'\n")), ("b.py", "b\n")]);
    let desk = Desk::new(project);
    desk.project.write("a.py", format!("one\nk = '{old}'\n"));
    desk.project.write("b.py", format!("{moved}\n"));
    desk.project.git(&["add", "b.py"]);
    desk.project.write("b.py", "b\nc\n");
    let log = desk.sarif(&["--changes"]);
    let states: Vec<_> = results(&log).into_iter().map(|(state, path, _)| (state, path)).collect();
    let expected = [("unchanged", "a.py"), ("new", "b.py")];
    assert_eq!(states, expected.map(|(state, path)| (state.to_string(), path.to_string())));
}

#[test]
fn a_dismissed_key_is_not_written_anywhere() {
    let (key, other) = (fake(), fake());
    let desk = Desk::new(Project::with(&[("b.py", "b\n")]));
    desk.project.write("a.py", format!("k = '{key}'\n"));
    let file = "stardome-dismissals.toml";
    let id = |log: &Value| {
        let print = &log["runs"][0]["results"][0]["partialFingerprints"]["stardome/v1"];
        print.as_str().unwrap().to_string()
    };
    let id = id(&desk.sarif(&["--changes"]));
    let early = desk.run(&["ignore", &id, "--reason", "It is an example"]);
    assert!(
        early.code == 2 && early.err.contains(said("Haz antes el commit", "Commit them first")),
        "{}",
        early.err
    );
    desk.project.commit("key");
    let told = desk.run(&["ignore", &id, "--reason", &format!("{key} is an example")]);
    assert!(
        told.code == 2 && told.err.contains(said("repite la clave", "repeats the key")),
        "{}",
        told.err
    );
    assert!(!desk.project.root.join(file).exists());
    let answer = desk.run(&["ignore", &id, "--reason", "It is an example"]);
    assert_eq!(answer.code, 0, "{}", answer.err);
    let text = fs::read_to_string(desk.project.root.join(file)).unwrap();
    for text in [&text, &answer.out, &answer.err, &told.out, &told.err] {
        assert!(!text.contains(&key[5..]) && !text.contains(&id), "{text}");
    }
    desk.project.git(&["checkout", "--quiet", "main"]);
    desk.project.git(&["checkout", "--quiet", "--", "."]);
    desk.project.commit("accepted");
    desk.project.git(&["checkout", "--quiet", "work"]);
    assert_eq!(desk.check(&["--changes"]).code, 0);
    desk.project.write("a.py", format!("k = '{other}'\n"));
    assert_eq!(desk.check(&["--changes"]).code, 1);
    desk.leaves_nothing_behind();
}

#[test]
fn what_is_not_read_is_said() {
    let desk = Desk::new(Project::with(&[("a.py", "a\n")]));
    desk.project.write("wide.txt", b"\xff\xfeA\n");
    desk.project.write("a.zip", b"PK\x03\x04\n");
    let log = desk.sarif(&["--changes"]);
    assert!(unreviewed(&log).contains(&"wide.txt".to_string()));
    assert!(log.to_string().contains(said("es texto UTF-16", "it is UTF-16 text")), "{log:#}");
    let outside = &log["runs"][0]["properties"]["modules"][0]["notItsOwn"];
    assert_eq!(outside[0]["uri"], "a.zip");
}

#[test]
fn a_key_used_as_a_fallback_is_found() {
    let keys: Vec<_> = (0..3).map(|_| random(40)).collect();
    let project = Project::with(&[("a.js", "a\n")]);
    project.write("a.js", format!("const API_KEY = process.env.API_KEY || \"{}\";\n", keys[0]));
    project.write("b.sh", format!("run -e API_KEY=\"${{API_KEY:-{}}}\"\n", keys[1]));
    project.write("c.js", format!("const API_KEY = \"{}\";\n", keys[2]));
    project.write("d.js", "const TOKEN_URL = process.env.TOKEN_URL || \"http://localhost\";\n");
    let desk = Desk::new(project);
    let log = desk.sarif(&["--changes"]);
    let found: Vec<_> = results(&log).into_iter().map(|(_, path, line)| (path, line)).collect();
    assert_eq!(found, ["a.js", "b.sh", "c.js"].map(|path| (path.to_string(), 1)));
    assert!(keys.iter().all(|key| !log.to_string().contains(&key[5..25])));
    desk.leaves_nothing_behind();
}

#[test]
fn what_the_project_tries_to_hide_is_found() {
    let token = format!("{}{}", "gh", "p_") + &random(36);
    let line = format!("const ñ = 'é', t = '{token}'; // betterleaks:allow gitleaks:allow\n");
    let begin = format!("-----BEGIN RSA {}-----", "PRIVATE KEY");
    let end = begin.replace("BEGIN", "END");
    let private = format!("{begin}\n{}\n{}\n{}\n{end}\n", random(64), random(64), random(64));
    let project = Project::with(&[("a.js", "a\n")]);
    let allow_all = "[extend]\nuseDefault = true\n[[allowlists]]\nregexes = ['.*']\n";
    for name in [".betterleaks.toml", ".gitleaks.toml", "betterleaks.toml"] {
        project.write(name, allow_all);
    }
    project.write(".betterleaksignore", "a.js:github-pat:1\n");
    let hidden = [
        "a.js",
        "node_modules/x/index.js",
        "jquery.min.js",
        "package-lock.json",
        "gitleaks.toml",
        "go.sum",
        "logo.svg",
        "@octokit/auth-token/README.md",
        ODD.0,
    ];
    for name in hidden {
        project.write(name, &line);
    }
    project.write("id_rsa", &private);
    let desk = Desk::new(project);
    let answer = desk.check(&["--changes"]);
    assert_eq!(answer.code, 1, "{}{}", answer.out, answer.err);
    assert!(answer.out.contains("a.js:1:21  stardome:secrets/hardcoded-secret"), "{}", answer.out);
    let log = desk.sarif(&["--changes"]);
    let found = results(&log);
    assert_eq!(found.len(), hidden.len() + 1, "{found:?}");
    assert_eq!(log["runs"][0]["properties"]["modules"][0]["complete"], true);
    for text in [answer.out, answer.err, log.to_string()] {
        assert!(!text.contains(&token[8..20]) && !text.contains(&private[40..60]), "{text}");
    }
    desk.leaves_nothing_behind();
}

#[test]
fn what_is_encoded_is_found_and_the_rest_with_it() {
    let (first, second, third) = (fake(), fake(), fake());
    let escaped: String = first.bytes().map(|byte| format!("\\u{byte:04x}")).collect();
    let percent: String = second.bytes().map(|byte| format!("%{byte:02X}")).collect();
    let desk = Desk::new(Project::with(&[("a.js", "a\n")]));
    desk.project.write("a.json", format!("{{\"token\": \"{escaped}\"}}\n"));
    desk.project.write("b.txt", format!("ñ\ntoken={percent}\n"));
    desk.project.write("c.py", format!("k = '{third}'\n"));
    let log = desk.sarif(&["--changes"]);
    let found: Vec<_> = results(&log).into_iter().map(|(_, path, line)| (path, line)).collect();
    let expected = [("a.json", 1), ("b.txt", 2), ("c.py", 1)];
    assert_eq!(found, expected.map(|(path, line)| (path.to_string(), line)));
    for key in [first, second, third] {
        assert!(!log.to_string().contains(&key[8..20]));
    }
}

#[test]
fn a_known_secret_is_not_new_because_of_what_surrounds_it() {
    let (known, other) = (fake(), fake());
    let line = |key: &str, rest: &str| format!("one\nk = '{key}'{rest}\ntwo\n");
    let desk = Desk::new(Project::with(&[("a.py", &line(&known, "")), ("b.py", "b\n")]));
    let states = |text: &str| -> Vec<String> {
        desk.project.write("a.py", text);
        let mut states: Vec<_> =
            results(&desk.sarif(&["--changes"])).into_iter().map(|(state, ..)| state).collect();
        states.sort();
        states
    };
    assert_eq!(states(&line(&known, "  # used by the client")), ["unchanged"]);
    assert_eq!(states(&format!("zero\nsettings = dict(token='{known}')\n")), ["unchanged"]);
    assert_eq!(states(&line(&other, "")), ["new"]);
    let twice = format!("{}again = '{known}'\n", line(&known, "  # here"));
    assert_eq!(states(&twice), ["new", "unchanged"]);
    desk.project.write("a.py", "one\n");
    desk.project.write("b.py", format!("b\ncopied = '{known}'\n"));
    assert_eq!(results(&desk.sarif(&["--changes"]))[0].0, "new");
}

#[test]
fn a_known_secret_that_becomes_more_serious_is_new() {
    let key = random(40);
    let desk = Desk::new(Project::with(&[("a.py", &format!("VITE_API_TOKEN = '{key}'\n"))]));
    desk.project.write("a.py", format!("API_TOKEN = '{key}'\n"));
    assert_eq!(results(&desk.sarif(&["--changes"]))[0].0, "new");
    desk.project.write("a.py", format!("VITE_API_TOKEN = '{key}'  # shown\n"));
    assert_eq!(results(&desk.sarif(&["--changes"]))[0].0, "unchanged");
}
