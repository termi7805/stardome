#![cfg(unix)]

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use support::{Answer, Project, results, unreviewed};

const SIMULATED: &str = r#"#!/bin/sh
[ "$1" = --version ] && { echo 2.0.3; exit 0; }
[ -z "$BETTERLEAKS_CONFIG" ] || exit 9
exec awk '
/^diff --git/ { path = substr($3, 3); next }
left == 0 && /^@@/ { split($3, range, ","); left = range[2]; line = 0; next }
left > 0 {
    left--; line++; text = substr($0, 2); bytes += length(text) + 1
    at = index(text, "FAKED")
    if (at) {
        count++; print text > "/dev/stderr"
        printf "{\"finding\":{\"rule_id\":\"simulated.1\",\"confidence\":\"high\",\"match\":{\"value\":\"%s\"},", substr(text, at, 25)
        printf "\"location\":{\"path\":\"%s\",\"start_line\":%d,\"end_line\":%d,", path, line, line
        printf "\"start_column\":%d,\"end_column\":%d}}}\n", at, at + 24
    }
    next
}
/^\\/ { bytes-- }
END {
    printf "{\"scan\":{\"state\":\"complete\",\"betterleaks_version\":\"2.0.3\","
    printf "\"bytes_scanned\":%d,\"num_findings\":%d}}\n", bytes, count
}'
"#;

struct Desk {
    project: Project,
    path: String,
}

impl Desk {
    fn new(project: Project, tool: &str) -> Self {
        let home = project.home.path();
        for folder in ["bin", "tmp"] {
            fs::create_dir(home.join(folder)).unwrap();
        }
        let program = home.join("bin/betterleaks");
        fs::write(&program, tool).unwrap();
        fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
        let path = format!("{}:{}", home.join("bin").display(), std::env::var("PATH").unwrap());
        Self { project, path }
    }

    fn check(&self, args: &[&str]) -> Answer {
        self.run(&[&["check"], args].concat())
    }

    fn run(&self, args: &[&str]) -> Answer {
        let home = self.project.home.path();
        let output = Command::new(env!("CARGO_BIN_EXE_stardome"))
            .args(args)
            .current_dir(&self.project.root)
            .env("PATH", &self.path)
            .env("HOME", home)
            .env("XDG_DATA_HOME", home.join("data"))
            .env("TMPDIR", home.join("tmp"))
            .env("LC_ALL", "es_ES.UTF-8")
            .env("BETTERLEAKS_CONFIG", "other.toml")
            .env("BETTERLEAKS_VALIDATE", "true")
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
        assert!(!Path::exists(&home.join("data")));
    }
}

fn random(length: usize) -> String {
    let letters = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
    let mut seed = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos() as u64 | 1;
    let next = |_| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        char::from(letters[(seed >> 20) as usize % letters.len()])
    };
    (0..length).map(next).collect()
}

fn fake() -> String {
    format!("FAKED{}", random(20))
}

#[test]
fn a_key_is_found_and_never_repeated() {
    let (old, new) = (fake(), fake());
    let project = Project::with(&[("a.py", &format!("one\nk = '{old}'\n"))]);
    let desk = Desk::new(project, SIMULATED);
    desk.project.write("a.py", format!("zero\none\nk = '{old}'\nñ = '{new}'"));
    desk.project.write("odd \"\n+++ b.py", format!("{new}\r\n"));
    let answer = desk.check(&["--changes"]);
    assert_eq!(answer.code, 1, "{}{}", answer.out, answer.err);
    assert!(answer.out.contains("a.py:4:6  stardome:secrets/hardcoded-secret"), "{}", answer.out);
    assert!(answer.out.contains("(tipo: simulated)"), "{}", answer.out);
    let log = desk.sarif(&["--changes"]);
    let known = ("unchanged".to_string(), "a.py".to_string(), 3);
    let added = ("new".to_string(), "a.py".to_string(), 4);
    let odd = ("new".to_string(), "odd%20%22%0A%2B%2B%2B%20b.py".to_string(), 1);
    assert_eq!(results(&log), [known, added, odd]);
    for text in [answer.out, answer.err, log.to_string()] {
        for key in [&old, &new] {
            assert!(!text.contains(&key[..12]) && !text.contains(&key[13..]), "{text}");
        }
    }
    desk.leaves_nothing_behind();
}

#[test]
fn the_tool_is_called_once_for_what_was_and_what_is() {
    let (old, moved) = (fake(), fake());
    let project = Project::with(&[("a.py", &format!("k = '{old}'\n")), ("b.py", "b\n")]);
    let calls = project.home.path().join("calls");
    let counted = format!("exit 9\necho call >> '{}'\n", calls.display());
    let desk = Desk::new(project, &SIMULATED.replacen("exit 9\n", &counted, 1));
    desk.project.write("a.py", format!("one\nk = '{old}'\n"));
    desk.project.write("b.py", format!("{moved}\n"));
    desk.project.git(&["add", "b.py"]);
    desk.project.write("b.py", "b\nc\n");
    let log = desk.sarif(&["--changes"]);
    let states: Vec<_> = results(&log).into_iter().map(|(state, path, _)| (state, path)).collect();
    let expected = [("unchanged", "a.py"), ("new", "b.py")];
    assert_eq!(states, expected.map(|(state, path)| (state.to_string(), path.to_string())));
    assert_eq!(fs::read_to_string(calls).unwrap(), "call\n");
}

#[test]
fn a_dismissed_key_is_not_written_anywhere() {
    let (key, other) = (fake(), fake());
    let desk = Desk::new(Project::with(&[("b.py", "b\n")]), SIMULATED);
    desk.project.write("a.py", format!("k = '{key}'\n"));
    let file = "stardome-dismissals.toml";
    let id = |log: &Value| {
        let print = &log["runs"][0]["results"][0]["partialFingerprints"]["stardome/v1"];
        print.as_str().unwrap().to_string()
    };
    let id = id(&desk.sarif(&["--changes"]));
    let early = desk.run(&["ignore", &id, "--reason", "It is an example"]);
    assert!(early.code == 2 && early.err.contains("Haz antes el commit"), "{}", early.err);
    desk.project.commit("key");
    let told = desk.run(&["ignore", &id, "--reason", &format!("{key} is an example")]);
    assert!(told.code == 2 && told.err.contains("repite la clave"), "{}", told.err);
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
fn without_the_tool_the_review_is_incomplete_and_nothing_is_downloaded() {
    let desk = Desk::new(Project::with(&[("a.py", "a = 1\n")]), "#!/bin/sh\necho 1.0.0\n");
    for args in [&[][..], &["--format", "sarif"]] {
        let answer = desk.check(args);
        assert_eq!(answer.code, 3, "{}", answer.out);
        assert!(answer.out.contains("no se han buscado claves"), "{}", answer.out);
        assert!(answer.out.contains("2.0.3") && !answer.out.contains("Sin avisos"));
        assert!(!answer.err.contains("Descarg"), "{}", answer.err);
    }
    assert_eq!(desk.check(&["--changes"]).code, 0);
    desk.leaves_nothing_behind();
}

#[test]
fn a_tool_that_fails_does_not_tell_the_key() {
    let key = fake();
    for end in ["exit 1", "exit 0", "kill -9 $$"] {
        let tool = format!(
            "#!/bin/sh\n[ \"$1\" = --version ] && {{ echo 2.0.3; exit 0; }}\ncat\ncat >&2\n{end}\n"
        );
        let desk = Desk::new(Project::with(&[("a.py", &format!("{key}\n"))]), &tool);
        for args in [&[][..], &["--format", "sarif"]] {
            let answer = desk.check(args);
            assert_eq!(answer.code, 3, "{}", answer.out);
            assert!(!(answer.out + &answer.err).contains(&key[5..]));
        }
        desk.leaves_nothing_behind();
    }
}

#[test]
fn what_is_not_read_is_said() {
    let desk = Desk::new(Project::with(&[("a.py", "a\n")]), SIMULATED);
    desk.project.write("wide.txt", b"\xff\xfeA\n");
    desk.project.write("a.zip", b"PK\x03\x04\n");
    let log = desk.sarif(&["--changes"]);
    assert!(unreviewed(&log).contains(&"wide.txt".to_string()));
    assert!(log.to_string().contains("stardome:secrets: es texto UTF-16"), "{log:#}");
    let outside = &log["runs"][0]["properties"]["modules"][0]["notItsOwn"];
    assert_eq!(outside[0]["uri"], "a.zip");
}

#[test]
#[ignore = "needs the real Betterleaks in the PATH"]
fn the_real_tool_finds_a_key_used_as_a_fallback() {
    let keys: Vec<_> = (0..3).map(|_| random(40)).collect();
    let project = Project::with(&[("a.js", "a\n")]);
    project.write("a.js", format!("const API_KEY = process.env.API_KEY || \"{}\";\n", keys[0]));
    project.write("b.sh", format!("run -e API_KEY=\"${{API_KEY:-{}}}\"\n", keys[1]));
    project.write("c.js", format!("const API_KEY = \"{}\";\n", keys[2]));
    project.write("d.js", "const TOKEN_URL = process.env.TOKEN_URL || \"http://localhost\";\n");
    let desk = Desk::new(project, "");
    fs::remove_file(desk.project.home.path().join("bin/betterleaks")).unwrap();
    let log = desk.sarif(&["--changes"]);
    let found: Vec<_> = results(&log).into_iter().map(|(_, path, line)| (path, line)).collect();
    assert_eq!(found, ["a.js", "b.sh", "c.js"].map(|path| (path.to_string(), 1)));
    assert!(keys.iter().all(|key| !log.to_string().contains(&key[5..25])));
    desk.leaves_nothing_behind();
}

#[test]
#[ignore = "needs the real Betterleaks in the PATH"]
fn the_real_tool_finds_what_tool_finds_what_the_project_tries_to_hide() {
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
        "odd \"\n+++ b/x.py",
    ];
    for name in hidden {
        project.write(name, &line);
    }
    project.write("id_rsa", &private);
    let path = std::env::var("PATH").unwrap();
    let desk = Desk::new(project, "");
    fs::remove_file(desk.project.home.path().join("bin/betterleaks")).unwrap();
    assert!(desk.path.ends_with(&path));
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
