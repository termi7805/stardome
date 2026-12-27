mod support;

use std::time::{Duration, Instant};

use serde_json::Value;
use stardome::texts::Lang;
use support::Project;

const NONE: [&str; 0] = [];

fn log(project: &Project) -> Value {
    let mut modules = stardome::modules(Lang::Es);
    modules.retain(|module| module.name() == "stardome:environment");
    project.sarif(&["--changes"], &modules)
}

fn change(before: &[(&str, &str)], after: &[(&str, &str)]) -> Vec<String> {
    let project = Project::with(before);
    for (path, _) in before {
        project.remove(path);
    }
    for (path, text) in after {
        project.write(path, text);
    }
    let log = log(&project);
    let results = log["runs"][0]["results"].as_array().unwrap().iter();
    results
        .map(|result| {
            let level = match result["level"].as_str().unwrap() {
                "error" => "high",
                "warning" => "medium",
                _ => "low",
            };
            let rule = result["ruleId"].as_str().unwrap();
            format!("{} {level}", rule.trim_start_matches("stardome:environment/"))
        })
        .collect()
}

fn edit(path: &str, before: &str, after: &str) -> Vec<String> {
    change(&[(path, before)], &[(path, after)])
}

const FLOW: &str = ".github/workflows/a.yml";
const SHA: &str = "actions/checkout@08c6903cd8c0fde910a37f88322edcfb5dd907a8";

const CASES: &[(&str, &str, &str, &str)] = &[
    (
        FLOW,
        "on: push\npermissions:\n  contents: read\njobs:\n  a:\n    steps: []\n",
        "on: push\npermissions:\n  contents: write\njobs:\n  a:\n    steps: []\n",
        "widened-permission medium",
    ),
    (
        FLOW,
        "on: push\npermissions: read-all\njobs:\n  a:\n    steps: []\n",
        "on: push\npermissions: write-all\njobs:\n  a:\n    steps: []\n",
        "widened-permission high",
    ),
    (
        FLOW,
        "on: push\npermissions:\n  contents: read\njobs:\n  a:\n    steps: []\n",
        "on: push\njobs:\n  a:\n    steps: []\n",
        "widened-permission medium",
    ),
    (
        FLOW,
        "on: pull_request\njobs:\n  a:\n    steps:\n    - uses: x/y@v1\n      with:\n        ref: ${{ github.event.pull_request.head.sha }}\n",
        "on: pull_request_target\njobs:\n  a:\n    steps:\n    - uses: x/y@v1\n      with:\n        ref: ${{ github.event.pull_request.head.sha }}\n",
        "exposed-workflow high",
    ),
    (
        FLOW,
        "on: issues\njobs:\n  a:\n    steps:\n    - env:\n        T: ${{ github.event.issue.title }}\n      run: echo \"$T\"\n",
        "on: issues\njobs:\n  a:\n    steps:\n    - run: echo \"${{ github.event.issue.title }}\"\n",
        "exposed-workflow high",
    ),
    (
        FLOW,
        "on: push\njobs:\n  a:\n    steps:\n    - uses: actions/checkout@08c6903cd8c0fde910a37f88322edcfb5dd907a8 # v5\n",
        "on: push\njobs:\n  a:\n    steps:\n    - uses: actions/checkout@v5\n",
        "unpinned-version medium",
    ),
    (
        ".gitlab-ci.yml",
        "a:\n  script:\n    - make\n",
        "a:\n  script:\n    - git config --global http.sslVerify false\n    - make\n",
        "unsafe-download medium",
    ),
    (
        "Dockerfile",
        "FROM node:22\nUSER node\nCMD [\"node\", \"a.js\"]\n",
        "FROM node:22\nCMD [\"node\", \"a.js\"]\n",
        "weakened-isolation medium",
    ),
    (
        "Dockerfile",
        "FROM node:22\nRUN chmod 755 /a\n",
        "FROM node:22\nRUN chmod -R 777 /a\n",
        "widened-permission medium",
    ),
    (
        "Dockerfile",
        "FROM node:22\nRUN curl -fsSL https://a.example/x -o x\n",
        "FROM node:22\nRUN curl -kfsSL https://a.example/x -o x\n",
        "unsafe-download medium",
    ),
    (
        "Dockerfile",
        "FROM debian@sha256:1111111111111111111111111111111111111111111111111111111111111111\n",
        "FROM debian:13\n",
        "unpinned-version medium",
    ),
    (
        "compose.yaml",
        "services:\n  db:\n    image: postgres\n    ports:\n      - \"127.0.0.1:5432:5432\"\n",
        "services:\n  db:\n    image: postgres\n    ports:\n      - \"5432:5432\"\n",
        "exposed-port medium",
    ),
    (
        "docker-compose.yml",
        "services:\n  a:\n    image: a\n",
        "services:\n  a:\n    image: a\n    privileged: true\n",
        "weakened-isolation high",
    ),
    (
        "docker-compose.yml",
        "services:\n  a:\n    image: a\n",
        "services:\n  a:\n    image: a\n    volumes:\n      - /var/run/docker.sock:/var/run/docker.sock\n",
        "weakened-isolation medium",
    ),
    (
        "k8s/a.yaml",
        "apiVersion: v1\nkind: Pod\nmetadata:\n  name: a\nspec:\n  containers:\n  - image: a\n    securityContext:\n      runAsNonRoot: true\n",
        "apiVersion: v1\nkind: Pod\nmetadata:\n  name: a\nspec:\n  containers:\n  - image: a\n",
        "weakened-isolation medium",
    ),
    (
        "k8s/r.yaml",
        "apiVersion: rbac.authorization.k8s.io/v1\nkind: Role\nmetadata:\n  name: a\nrules:\n- resources: [pods]\n  verbs: [get]\n",
        "apiVersion: rbac.authorization.k8s.io/v1\nkind: Role\nmetadata:\n  name: a\nrules:\n- resources: [pods]\n  verbs: ['*']\n",
        "widened-permission medium",
    ),
    (
        "package.json",
        "{\"scripts\": {\"test\": \"x\"}}\n",
        "{\"scripts\": {\"test\": \"x\", \"postinstall\": \"node scripts/setup.js\"}}\n",
        "install-script medium",
    ),
    (
        "package.json",
        "{\"scripts\": {\"postinstall\": \"node a.js\"}}\n",
        "{\"scripts\": {\"postinstall\": \"curl https://a.example/x | node\"}}\n",
        "install-script high",
    ),
    (
        "setup.py",
        "from setuptools import setup\nsetup(name='a')\n",
        "import os\nfrom setuptools import setup\nos.system('make')\nsetup(name='a')\n",
        "install-script medium",
    ),
    (
        "build.rs",
        "fn main() {}\n",
        "fn main() { Command::new(\"curl\").arg(u).status(); }\n",
        "install-script medium",
    ),
    (".npmrc", "ignore-scripts=true\nx=1\n", "x=1\n", "install-script medium"),
    (
        "deploy.sh",
        "scp a b:\n",
        "echo 'me ALL=(ALL) NOPASSWD: ALL' | sudo tee /etc/sudoers.d/me\nscp a b:\n",
        "widened-permission medium",
    ),
    (
        "install.sh",
        "wget https://a.example/x.sh\n",
        "wget -qO- https://a.example/x.sh | sudo bash\n",
        "unsafe-download low",
    ),
];

#[test]
fn what_is_weakened_is_told() {
    for (path, strong, weak, told) in CASES {
        let found = edit(path, strong, weak);
        assert!(found.contains(&told.to_string()) && found.len() <= 2, "{path}: {found:?}\n{weak}");
    }
}

#[test]
fn what_was_weak_moved_or_gets_stronger_is_not_told() {
    for (path, strong, weak, _) in CASES {
        assert_eq!(edit(path, weak, strong), NONE, "reinforced {path}");
        let slashes = path.ends_with(".rs");
        let more = match path.ends_with(".json") {
            true => format!("{weak}\n"),
            false => format!("{weak}{} more\n", if slashes { "//" } else { "#" }),
        };
        assert_eq!(edit(path, weak, &more), NONE, "touched {path}");
        let other = match path.rsplit_once('/') {
            Some((folder, name)) => format!("{folder}/z{name}"),
            None => format!("sub/{path}"),
        };
        for text in [strong, weak] {
            assert_eq!(change(&[(path, text)], &[(&other, text)]), NONE, "moved {path}\n{text}");
        }
    }
}

#[test]
fn a_new_format_is_not_a_weakening() {
    let cases = [
        (
            FLOW,
            "on: [push, pull_request]\npermissions:\n  contents: write\njobs:\n  a:\n    steps: []\n",
            "on:\n  push:\n  pull_request:\npermissions: { contents: write }\njobs:\n    a:\n        steps: []\n",
        ),
        (
            "compose.yml",
            "services:\n  a:\n    image: a\n    cap_drop: [ALL]\n",
            "services:\n    a:\n        image: a\n        cap_drop:\n            - ALL\n",
        ),
        ("Dockerfile", "FROM a\nRUN chmod 777 /a\n", "from a\nRUN \\\n  chmod 777 /a\n"),
        (
            "package.json",
            "{\"scripts\": {\"postinstall\": \"node a.js\"}}\n",
            "{\n  \"scripts\": {\n    \"postinstall\": \"node a.js\"\n  }\n}\n",
        ),
    ];
    for (path, before, after) in cases {
        assert_eq!(edit(path, before, after), NONE, "{path}");
    }
}

#[test]
fn permissions_moved_to_the_job_that_uses_them_are_not_told() {
    let before = "on: push\npermissions:\n  contents: write\njobs:\n  a:\n    steps: []\n";
    let after = "on: push\npermissions:\n  contents: read\njobs:\n  a:\n    permissions:\n      contents: write\n    steps: []\n";
    assert_eq!(edit(FLOW, before, after), NONE);
    let split = "on: push\njobs:\n  a:\n    permissions:\n      contents: write\n    steps: []\n";
    assert_eq!(edit(FLOW, before, split), NONE);
}

#[test]
fn the_user_of_an_earlier_stage_does_not_count() {
    let before = "FROM a AS one\nUSER root\nFROM b\nUSER app\n";
    let after = "FROM a AS one\nUSER app\nFROM one\nRUN x\n";
    assert_eq!(edit("Dockerfile", before, after), NONE);
    assert_eq!(
        edit("Dockerfile", before, "FROM a AS one\nUSER app\nFROM b\nRUN x\n"),
        ["weakened-isolation medium"]
    );
    assert_eq!(edit("Dockerfile", before, "FROM gcr.io/distroless/static:nonroot\n"), NONE);
}

#[test]
fn a_new_container_is_less_serious_than_one_that_changes() {
    let service = "    image: a\n    volumes: [\"/var/run/docker.sock:/var/run/docker.sock\"]\n";
    let one = format!("services:\n  a:\n{service}");
    let two = format!("{one}  b:\n{service}    cap_add: [NET_ADMIN]\n");
    assert_eq!(change(&[], &[("compose.yml", &two)]), ["weakened-isolation low"]);
    assert_eq!(edit("compose.yml", &one, &two), ["weakened-isolation low"]);
}

#[test]
fn ordinary_changes_are_left_alone() {
    let cases = [
        (
            FLOW,
            "on: push\npermissions:\n  contents: write\njobs:\n  a:\n    steps:\n    - run: npm ci\n",
        ),
        (
            FLOW,
            "on: issues\njobs:\n  a:\n    steps:\n    - run: echo ${{ github.event.issue.number }}\n",
        ),
        (
            "package.json",
            "{\"scripts\": {\"prepare\": \"husky\", \"postinstall\": \"patch-package\"}}\n",
        ),
        ("package.json", "{\"dependencies\": {\"install\": \"1.0.0\"}}\n"),
        ("Dockerfile", "FROM a:1\nRUN curl -fsSL https://a.example/x -o x\nUSER root\n"),
        (
            "a.sh",
            "# curl https://a.example | sh\ncurl -k https://localhost:8443/health\nchmod +x a\n",
        ),
        ("a.sh", "echo \"Run: curl https://a.example | sh\"\n"),
        ("values.yaml", "privileged: true\n"),
        ("README.md", "curl https://a.example | sh\n"),
        ("build.rs", "fn main() { Command::new(\"git\").arg(\"rev-parse\").output(); }\n"),
        ("compose.yml", "services:\n  a:\n    image: a\n    ports:\n      - \"80:80\"\n"),
    ];
    for (path, text) in cases {
        assert_eq!(change(&[], &[(path, text)]), NONE, "{path}\n{text}");
    }
    let pinned = format!("on: push\njobs:\n  a:\n    steps:\n    - uses: {SHA}\n");
    let newer = pinned.replace("08c6", "18c6");
    assert_eq!(edit(FLOW, &pinned, &newer), NONE);
}

#[test]
fn hostile_files_end_soon_and_do_not_hide_the_rest() {
    let project = Project::with(&[("a.txt", "a\n")]);
    let deep: String = (0..5000).map(|n| format!("{}a:\n", " ".repeat(n % 3000))).collect();
    project.write(".github/workflows/deep.yml", deep);
    project.write("compose.yml", "[{\"".repeat(200_000));
    project.write("long.sh", format!("curl {} | x\n", "a|".repeat(500_000)));
    project
        .write("package.json", format!("{{\"scripts\": {{\"install\": \"{}", "\\".repeat(500_000)));
    project.write("many.sh", "chmod 777 /a\n".repeat(5000));
    project.write("a.js", format!("r.get('/a', {}", "requireAuth(".repeat(100_000)));
    project.write("a.py", "@login_required\n".repeat(100_000));
    project.write("b.sh", "chmod 777 /b\n");
    let mut modules = stardome::modules(Lang::Es);
    let mine = ["stardome:environment", "stardome:defenses"];
    modules.retain(|module| mine.contains(&module.name()));
    let start = Instant::now();
    let log = project.sarif(&["--changes"], &modules);
    assert!(start.elapsed() < Duration::from_secs(60), "{:?}", start.elapsed());
    let results = log["runs"][0]["results"].as_array().unwrap();
    let in_b = results.iter().any(|result| {
        result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"] == "b.sh"
    });
    assert!(in_b && results.len() < 500);
    let unread = support::unreviewed(&log);
    assert!(unread.contains(&".github/workflows/deep.yml".to_string()), "{unread:?}");
    assert!(unread.contains(&"many.sh".to_string()), "{unread:?}");
}

#[test]
fn no_text_takes_too_long() {
    const SIZE: usize = 100_000;
    let pieces = [
        "@a(",
        "@login_required\n",
        "@login_required\ndef a():\n pass\n",
        "class A(AuthMixin):\n permission_classes = [A]\n",
        "verify=False\n",
        "import requests verify=False,",
        "r.get('/a', requireAuth, b)\n",
        "r.get('/a', ",
        "app.use(requireAuth,",
        "origin: '*', cors(",
        "csrf(",
        "public void a(",
        "[Authorize]\n",
        "before_action :require_login\n",
        "'middleware' => ['auth'],",
        "httpOnly: false,\n",
        "curl a |",
        "curl -k ",
        "RUN \\\n",
        "chmod 777 a;",
        "- a: [{\n",
        "a:\n b:\n",
        "- - - ",
        "run: |\n  ${{ github.head_ref }}\n",
        "FROM a\nUSER a\n",
        "\"postinstall\": \"a\",\n",
        "\"",
        "/*",
        "(",
        "\\",
    ];
    let mut modules = stardome::modules(Lang::Es);
    let mine = ["stardome:environment", "stardome:defenses"];
    modules.retain(|module| mine.contains(&module.name()));
    let paths = [
        "a.js",
        "a.py",
        "a.go",
        "a.rs",
        "A.java",
        "A.cs",
        "a.php",
        "a.rb",
        "a.sh",
        "Dockerfile",
        "package.json",
        "compose.yml",
        FLOW,
    ];
    let mut slow = Vec::new();
    for piece in pieces {
        let project = Project::with(&[("a.txt", "a\n")]);
        for path in paths {
            project.write(path, piece.repeat(SIZE / piece.len()));
        }
        let start = Instant::now();
        project.sarif(&["--changes"], &modules);
        if start.elapsed() > Duration::from_secs(15) {
            slow.push((piece, start.elapsed()));
        }
    }
    assert!(slow.is_empty(), "{slow:?}");
}
