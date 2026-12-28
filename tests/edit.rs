mod support;

use std::io::Write;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};
use std::{fs, thread};

use serde_json::{Value, json};
use support::desk::FILE;
use support::{Answer, Project};

const WRITTEN: &str = "\
# Ours, do not sort
profile = \"strict\" # agreed in May

# About connections
[[rules]]
# the name
id = \"no-http\"
text = \"http://\" # as it is
in = [
  \"src/**\", # the code
  \"web/**\",
]
message = \"Use https\"
bad = \"http://a\"

[modules]
\"stardome:traps\" = \"warn\"

# Looks at the words
[modules.\"company:review\"]
command = \"python3 security/review.py\" # slow
network = [\"api.example.com\"]

# Views
[[rules]]
id = \"keep-login\"
pattern = '^@login\\b'
when = \"removed\"
message = \"Every view asks for a login\"

# the end
";

fn start(project: &Project, args: &[&str]) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_stardome"));
    command.args(args).current_dir(&project.root);
    command.env("HOME", project.home.path()).env("XDG_DATA_HOME", project.home.path());
    command.env("LOCALAPPDATA", project.home.path()).env("APPDATA", project.home.path());
    command.env_remove("XDG_CONFIG_HOME").env_remove("STARDOME_AGENT").env("LC_ALL", "C");
    command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

fn give(mut command: Command, input: &[u8]) -> Answer {
    let mut child = command.spawn().unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let input = input.to_vec();
    let giving = thread::spawn(move || stdin.write_all(&input));
    let output = child.wait_with_output().unwrap();
    let _ = giving.join();
    let text = |bytes| String::from_utf8(bytes).unwrap();
    let code = output.status.code().unwrap() as u8;
    Answer { code, out: text(output.stdout), err: text(output.stderr) }
}

fn run(project: &Project, args: &[&str]) -> Answer {
    give(start(project, args), b"")
}

fn put(project: &Project, args: &[&str], given: &Value) -> Answer {
    give(start(project, args), given.to_string().as_bytes())
}

fn told(answer: &Answer) -> Value {
    assert_eq!(answer.code, 0, "{}", answer.err);
    serde_json::from_str(&answer.out).unwrap()
}

fn rules(project: &Project) -> Value {
    told(&run(project, &["rules", "--format", "json"]))
}

fn rule<'a>(told: &'a Value, id: &str) -> &'a Value {
    told["rules"].as_array().unwrap().iter().find(|one| one["id"] == id).unwrap()
}

fn written(project: &Project) -> String {
    fs::read_to_string(project.root.join(FILE)).unwrap()
}

fn attempt(project: &Project, given: Value) -> Value {
    told(&put(project, &["rules", "try", "--format", "json"], &given))
}

fn project() -> Project {
    let script = "import json\nprint('{}')\n";
    Project::with(&[
        (FILE, WRITTEN),
        ("security/review.py", script),
        ("src/a.js", "one\nget('http://a')\n"),
        ("b.js", "http://b\n"),
    ])
}

#[test]
fn rules_say_where_they_stand() {
    let project = project();
    let told = rules(&project);
    assert_eq!((&told["mistakes"], &told["base"]), (&json!([]), &json!("main")));
    let http = rule(&told, "no-http");
    assert_eq!((&http["state"], &http["text"]), (&json!("applied"), &json!("http://")));
    assert_eq!(
        (&http["trial"]["state"], &http["in"]),
        (&json!("right"), &json!(["src/**", "web/**"]))
    );
    let login = rule(&told, "keep-login");
    assert_eq!(
        (&login["pattern"], &login["trial"]["state"]),
        (&json!("^@login\\b"), &json!("untested"))
    );

    let new =
        json!({"text": "TODO", "message": "Añade la tarea", "bad": ["TODO"], "good": ["TODO"]});
    let done = self::told(&put(&project, &["rules", "put", "--format", "json"], &new));
    assert_eq!(done["id"], "anade-la-tarea");
    assert_eq!(run(&project, &["rules", "remove", "keep-login"]).code, 0);
    let mut http = http.clone();
    http.as_object_mut().unwrap().retain(|key, _| key != "state" && key != "trial");
    http["severity"] = "high".into();
    assert_eq!(put(&project, &["rules", "put", "no-http"], &http).code, 0);
    let told = rules(&project);
    let states =
        ["no-http", "anade-la-tarea", "keep-login"].map(|id| rule(&told, id)["state"].clone());
    assert_eq!(states, ["changed", "pending", "removed"]);
    let trial = &rule(&told, "anade-la-tarea")["trial"];
    assert_eq!((&trial["state"], &trial["loud"]), (&json!("wrong"), &json!([1])));
}

#[test]
fn what_is_not_touched_stays_as_it_was() {
    let project = project();
    let change = json!({"text": "http://", "in": ["web/**", "app/**"], "message": "Use https",
        "bad": ["http://a"], "good": ["https://a"]});
    assert_eq!(put(&project, &["rules", "put", "no-http"], &change).code, 0);
    let now = written(&project);
    let expected = WRITTEN
        .replace("  \"src/**\", # the code\n  \"web/**\",", "  \"web/**\",\n  \"app/**\",")
        .replace("bad = \"http://a\"\n", "bad = \"http://a\"\ngood = [\"https://a\"]\n");
    assert_eq!(now, expected);

    project.write(FILE, WRITTEN);
    assert_eq!(run(&project, &["rules", "remove", "no-http"]).code, 0);
    let (first, rest) = WRITTEN.split_once("# About connections").unwrap();
    let (_, rest) = rest.split_once("[modules]").unwrap();
    assert_eq!(written(&project), format!("{first}[modules]{rest}"));

    project.write(FILE, WRITTEN);
    assert_eq!(run(&project, &["modules", "remove", "company:review"]).code, 0);
    let (first, rest) = WRITTEN.split_once("# Looks at the words").unwrap();
    let (_, rest) = rest.split_once("# Views").unwrap();
    assert_eq!(written(&project), format!("{first}# Views{rest}"));

    for text in [WRITTEN.replace('\n', "\r\n"), format!("\u{feff}{WRITTEN}")] {
        project.write(FILE, &text);
        let new = json!({"text": "x", "message": "X"});
        assert_eq!(put(&project, &["rules", "put"], &new).code, 0);
        assert_eq!(run(&project, &["rules", "remove", "x"]).code, 0);
        assert_eq!(written(&project), text);
    }
}

#[test]
fn other_ways_of_writing_it_work_too() {
    let project = Project::with(&[(
        FILE,
        "rules = [{ id = \"a\", text = \"x\", message = \"A\" }]\nmodules = { \"a:b\" = { command = \"python3 a.py\" } }\n",
    )]);
    let new = json!({"text": "y", "message": "B"});
    assert_eq!(put(&project, &["rules", "put"], &new).code, 0);
    assert_eq!(run(&project, &["rules", "remove", "a"]).code, 0);
    let module = json!({"name": "c:d", "command": ["python3", "b.py", "a b"], "in": ["src"]});
    assert_eq!(put(&project, &["modules", "put"], &module).code, 0);
    assert_eq!(run(&project, &["modules", "remove", "a:b"]).code, 0);
    let text = written(&project);
    assert!(text.starts_with("rules = [") && !text.contains("a.py"), "{text}");
    assert_eq!(rules(&project)["rules"][0]["id"], "b");

    let empty = Project::with(&[("a.txt", "a\n")]);
    let rule = json!({"text": "y", "message": "B"});
    assert_eq!(put(&empty, &["rules", "put", "--expect", "none"], &rule).code, 0);
    let module = json!({"name": "c:d", "command": "python3 b.py", "network": ["a.io"]});
    assert_eq!(put(&empty, &["modules", "put"], &module).code, 0);
    assert!(written(&empty).contains("[modules.\"c:d\"]"), "{}", written(&empty));
}

#[test]
fn a_file_is_left_alone_when_in_doubt() {
    let project = project();
    let new = json!({"text": "x", "message": "X"});
    let refused = |args: &[&str], given: &Value, why: &str| {
        let before = written(&project);
        let answer = put(&project, args, given);
        assert_eq!(answer.code, 2, "{args:?}");
        assert!(answer.err.contains(why), "{args:?}: {}", answer.err);
        assert_eq!(written(&project), before);
    };
    let stamp = rules(&project)["stamp"].as_str().unwrap().to_string();
    project.write(FILE, format!("{WRITTEN}# more\n"));
    refused(&["rules", "put", "--expect", &stamp], &new, "changed since it was read");
    refused(&["rules", "remove", "no-http", "--expect", &stamp], &new, "changed since");
    refused(&["modules", "remove", "company:review", "--expect", "none"], &new, "changed since");
    refused(&["rules", "put", "other"], &new, "no rule of yours");
    refused(&["modules", "put", "a:b"], &json!({"command": "x"}), "no \"a:b\" module");
    refused(
        &["modules", "put"],
        &json!({"name": "stardome:x", "command": "x"}),
        "not valid as a name",
    );
    refused(&["modules", "put"], &json!({"name": "company:review", "command": "x"}), "already has");
    refused(&["modules", "put"], &json!({"name": "a:b", "command": "x | y"}), "|");
    refused(&["modules", "put"], &json!({"name": "a:b", "command": "x", "network": ["*"]}), "*");
    refused(&["modules", "put"], &json!({"name": "a:b", "command": "x", "level": "off"}), "level");
    refused(
        &["rules", "put"],
        &json!({"id": "no-http", "text": "x", "message": "X"}),
        "another rule",
    );
    refused(&["rules", "put"], &json!({"pattern": "(", "message": "X"}), "not valid");
    refused(&["rules", "put"], &json!({"pattern": "a{999}{999}", "message": "X"}), "too large");
    refused(&["rules", "put"], &json!({"text": "x", "message": "X", "command": "x"}), "command");
    refused(&["rules", "put"], &json!({"text": "x", "message": "X".repeat(70_000)}), "more than");

    project.write(
        FILE,
        format!("{WRITTEN}[[exceptions]]\nrule = \"rules/no-http\"\naction = \"off\"\n"),
    );
    refused(&["rules", "remove", "no-http"], &new, "would have mistakes");
    project.write(FILE, format!("{WRITTEN}profil = 1\n"));
    refused(&["rules", "put"], &new, "has to be fixed first");
    assert!(!rules(&project)["mistakes"].as_array().unwrap().is_empty());

    #[cfg(unix)]
    {
        let outside = project.home.path().join("outside.toml");
        fs::write(&outside, WRITTEN).unwrap();
        fs::remove_file(project.root.join(FILE)).unwrap();
        std::os::unix::fs::symlink(&outside, project.root.join(FILE)).unwrap();
        refused(&["rules", "put"], &new, "it is a link");
        refused(&["modules", "remove", "company:review"], &new, "it is a link");
        assert_eq!(fs::read_to_string(outside).unwrap(), WRITTEN);
    }
}

#[test]
fn a_rule_is_tried_without_saving_it() {
    let project = project();
    let state = project.state();
    let tried =
        attempt(&project, json!({"text": "http://", "bad": ["http://x", "y"], "good": ["z"]}));
    assert_eq!(tried["trial"], json!({"state": "wrong", "bad": [true, false], "good": [false]}));
    let places = json!([{"path": "b.js", "line": 1}, {"path": "src/a.js", "line": 2}]);
    assert_eq!((&tried["project"]["count"], &tried["project"]["places"]), (&json!(2), &places));
    let gone = attempt(&project, json!({"text": "http://", "when": "removed", "in": ["src"]}));
    assert_eq!(gone["project"]["count"], 1);
    let missing = attempt(&project, json!({"text": "one", "when": "missing", "in": ["*.js"]}));
    assert_eq!(missing["project"]["places"], json!([{"path": "b.js", "line": 1}]));
    let wrong = attempt(&project, json!({"pattern": "("}));
    assert_eq!(wrong["mistakes"].as_array().unwrap().len(), 1);
    assert!(!wrong.to_string().contains(FILE), "{wrong}");
    assert_eq!(attempt(&project, json!({"text": ""}))["mistakes"].as_array().unwrap().len(), 1);
    assert!(project.state() == state);
}

#[test]
fn a_slow_expression_does_not_hang_it() {
    let project = project();
    project.write("src/big.txt", "A".repeat(9 << 20));
    let start = Instant::now();
    let given =
        json!({"pattern": ".*[^A-Z]|[A-Z]", "in": ["src/big.txt"], "bad": ["A".repeat(30_000)]});
    let tried = attempt(&project, given);
    assert!(start.elapsed() < Duration::from_secs(25), "{:?}", start.elapsed());
    let slow = !tried["project"]["error"].is_null() || tried["slow"] == true;
    assert!(slow, "{tried}");
    assert_eq!(tried["trial"]["bad"], json!([true]));
}

#[test]
fn an_agent_cannot_decide_for_the_person() {
    let project = project();
    let marked = |args: &[&str]| {
        let mut command = start(&project, args);
        command.env("STARDOME_AGENT", "1");
        give(command, b"")
    };
    let orders: [&[&str]; 4] = [
        &["approve", "company:review", "--confirm", "0000000000000000"],
        &["revoke", "company:review"],
        &["add", "user/module"],
        &["add"],
    ];
    for args in orders {
        let answer = marked(args);
        assert_eq!(answer.code, 2);
        assert!(answer.err.contains("a person decides this"), "{}", answer.err);
    }
    for args in [&["approve"][..], &["modules"], &["rules"], &["check"]] {
        assert!(!marked(args).err.contains("a person decides this"));
    }
    assert_eq!(told(&run(&project, &["info"]))["ownEditing"], 1);
}
