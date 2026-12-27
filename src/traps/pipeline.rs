use std::collections::HashSet;
use std::ops::Range;

use super::code::shorten;
use super::lexer::digest;
use super::{Fact, Mark};

const STEP: usize = 80;
const LONGEST_LINE: usize = 4000;

#[derive(Default)]
pub struct Pipeline {
    pub marks: Vec<Mark>,
    pub commands: Vec<Command>,
    pub commented: Vec<Command>,
    pub excluded: Vec<(String, Range<usize>)>,
    pub chosen: HashSet<String>,
    pub runs_tests: bool,
    pub is_ci: bool,
    pub thresholds: Vec<Threshold>,
}

pub struct Command {
    pub kind: Verification,
    pub text: u64,
    pub range: Range<usize>,
    pub goals: Vec<Goal>,
}

pub struct Threshold {
    pub key: String,
    pub value: f64,
    pub range: Range<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Goal {
    Tests,
    Lint,
    Types,
    Format,
    Security,
    Everything,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Verification {
    pub ecosystem: &'static str,
    pub goal: Goal,
}

impl Command {
    pub fn runs_tests(&self) -> bool {
        self.kind.goal == Goal::Tests || self.goals.contains(&Goal::Tests)
    }
}

struct Line<'a> {
    range: Range<usize>,
    indent: usize,
    text: &'a str,
}

pub fn belongs(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path);
    let under = |folder: &str| path.starts_with(folder) || path.contains(&format!("/{folder}"));
    let yaml = name.ends_with(".yml") || name.ends_with(".yaml");
    (yaml && (under(".github/") || under(".circleci/") || name.contains("pipelines")))
        || under(".husky/")
        || under(".githooks/")
        || [".sh", ".bash", ".mk"].iter().any(|end| name.ends_with(end))
        || matches!(
            name,
            ".gitlab-ci.yml"
                | ".travis.yml"
                | ".pre-commit-config.yaml"
                | "lefthook.yml"
                | "lefthook.yaml"
                | "Makefile"
                | "makefile"
                | "GNUmakefile"
                | "justfile"
                | "Justfile"
                | "Taskfile.yml"
                | "package.json"
                | "tox.ini"
                | "setup.cfg"
                | "pyproject.toml"
                | "pytest.ini"
                | "mypy.ini"
                | ".coveragerc"
                | "Cargo.toml"
                | "biome.json"
                | "biome.jsonc"
                | "codecov.yml"
                | ".codecov.yml"
                | "pre-commit"
                | "pre-push"
                | "commit-msg"
                | "Jenkinsfile"
        )
        || is_config(name)
}

fn is_config(name: &str) -> bool {
    let starts = [
        "jest.config.",
        "vitest.config.",
        "vite.config.",
        "eslint.config.",
        ".eslintrc",
        ".nycrc",
        ".oxlintrc",
    ];
    starts.iter().any(|start| name.starts_with(start))
        || (name.starts_with("tsconfig") && name.ends_with(".json"))
}

pub fn read(path: &str, bytes: &[u8]) -> Pipeline {
    let mut found = Pipeline::default();
    let text = String::from_utf8_lossy(bytes);
    if text.len() != bytes.len() {
        return found;
    }
    let name = path.rsplit('/').next().unwrap_or(path);
    let folders = [".github/workflows/", ".circleci/"];
    found.is_ci = folders.iter().any(|folder| path.starts_with(folder))
        || matches!(name, ".gitlab-ci.yml" | ".travis.yml" | "Jenkinsfile")
        || name.contains("pipelines");
    let lines = lines(&text);
    let runs_code = !(is_config(name) && !name.starts_with("tsconfig"));
    let mut section = "";
    if runs_code && name != "package.json" && name != "Cargo.toml" {
        commented(&mut found, &text);
    }
    for (at, line) in lines.iter().enumerate() {
        if line.text.starts_with('[') {
            section = line.text;
        }
        if name == "Cargo.toml" && !section.contains("metadata") {
            if section.contains("lints") && line.text.contains("\"allow\"") {
                found.add(
                    Fact::RuleOff { what: shorten(line.text.as_bytes()), new_file: false },
                    line,
                    key(line.text),
                );
            }
            continue;
        }
        if runs_code {
            commands(&mut found, line);
            exclusions(&mut found, name, line);
        }
        step(&mut found, &lines, at);
        rule_off(&mut found, name, line);
        threshold(&mut found, &lines, at);
        if name.trim_start_matches('.') == "codecov.yml"
            && let Some(value) = line.text.strip_prefix("target:")
            && let Some(value) = number(value.trim_start())
        {
            let range = line.range.clone();
            found.thresholds.push(Threshold { key: "target".into(), value, range });
        }
    }
    found.runs_tests = found
        .commands
        .iter()
        .any(|command| matches!(command.kind.goal, Goal::Tests | Goal::Everything))
        || !found.excluded.is_empty()
        || !found.chosen.is_empty()
        || lines.iter().any(|line| line.text.contains("pytest"));
    found
}

impl Pipeline {
    fn add(&mut self, fact: Fact, line: &Line, text: &str) {
        let (range, at) = (line.range.clone(), line.range.start);
        self.marks.push(Mark { fact, text: digest(text), at, range, was: None });
    }

    pub fn kinds(&self) -> HashSet<Verification> {
        self.commands.iter().map(|command| command.kind).collect()
    }
}

fn lines(text: &str) -> Vec<Line<'_>> {
    let mut lines: Vec<Line> = Vec::new();
    let mut start = 0;
    for whole in text.split_inclusive('\n') {
        let from = start;
        start += whole.len();
        let body = whole.trim_start();
        let indent = whole.len() - body.len();
        let body = without_comment(body).trim_end();
        if body.is_empty() || body.len() > LONGEST_LINE {
            continue;
        }
        let range = from + indent..from + indent + body.len();
        let joined = lines.last().filter(|last| {
            last.text.ends_with('\\') && last.range.len() + whole.len() <= LONGEST_LINE
        });
        if let Some(last) = joined.map(|last| (last.range.start, last.indent)) {
            lines.pop();
            let range = last.0..range.end;
            lines.push(Line { text: &text[range.clone()], range, indent: last.1 });
        } else {
            lines.push(Line { range, indent, text: body });
        }
    }
    lines
}

fn without_comment(line: &str) -> &str {
    if line.starts_with("//")
        || line.starts_with('#')
        || line.starts_with("/*")
        || line.starts_with('*')
    {
        return "";
    }
    let bytes = line.as_bytes();
    let mut quote = None;
    for (at, byte) in bytes.iter().enumerate() {
        match (quote, byte) {
            (Some(open), byte) if open == *byte => quote = None,
            (None, b'"' | b'\'') => quote = Some(*byte),
            (None, b'#') if bytes[at - 1].is_ascii_whitespace() => return &line[..at],
            _ => {}
        }
    }
    line
}

fn commands(found: &mut Pipeline, line: &Line) {
    let text = command_text(line.text);
    let pieces = split(text);
    for (at, (piece, _)) in pieces.iter().enumerate() {
        let last = pieces[at..].iter().position(|(_, after)| *after != "|").unwrap_or(0) + at;
        let after = pieces[last].1;
        if let Some(kind) = verification(piece) {
            let (range, goals) = (line.range.clone(), goals(piece, kind));
            found.commands.push(Command { kind, text: digest(text), range, goals });
            let next: Vec<_> = pieces
                .get(last + 1)
                .map(|(next, _)| next.split_whitespace().take(2).collect())
                .unwrap_or_default();
            let quiet = match next[..] {
                ["true" | ":" | "true;", ..] | ["exit", "0"] => true,
                ["echo" | "printf", ..] => {
                    let ends = |(piece, _): &(&str, &str)| {
                        let piece = piece.trim_start_matches(['{', '(', ' ']);
                        piece.starts_with("exit") || piece.starts_with("return") || piece == "false"
                    };
                    after == "||" && !pieces[last + 1..].iter().any(ends)
                }
                _ => false,
            };
            let conditional = piece.trim_start().starts_with("if ");
            if quiet && !conditional && matches!(after, "||" | ";") {
                let fact = Fact::StepVoided {
                    what: shorten(text.as_bytes()),
                    serious: kind.is_serious(),
                    step: None,
                };
                found.add(fact, line, "quiet");
            }
            let flags = [
                "--exit-zero",
                "--passWithNoTests",
                "--pass-with-no-tests",
                "-DskipTests",
                "-DskipTests=true",
                "-Dmaven.test.skip=true",
                "-Dmaven.test.failure.ignore",
                "-Dmaven.test.failure.ignore=true",
            ];
            if piece.split_whitespace().any(|word| flags.contains(&word)) {
                let fact =
                    Fact::StepVoided { what: shorten(text.as_bytes()), serious: false, step: None };
                found.add(fact, line, "flag");
            }
        }
        let words: Vec<_> =
            piece.split_whitespace().skip_while(|word| word.contains('=')).collect();
        let hook = matches!(words[..], ["git", "commit" | "push" | "merge", ..])
            && words
                .iter()
                .any(|word| *word == "--no-verify" || (*word == "-n" && words[1] == "commit"));
        let hooks_off = piece.contains("core.hooksPath /dev/null")
            || piece.split_whitespace().any(|word| word == "HUSKY=0");
        if hook || hooks_off {
            let fact =
                Fact::StepVoided { what: shorten(text.as_bytes()), serious: false, step: None };
            found.add(fact, line, "hooks");
        }
    }
}

fn commented(found: &mut Pipeline, text: &str) {
    let mut start = 0;
    for whole in text.split_inclusive('\n') {
        let from = start + whole.len() - whole.trim_start().len();
        start += whole.len();
        let line = whole.trim();
        if !line.starts_with('#') || line.len() > LONGEST_LINE {
            continue;
        }
        let body = without_comment(line.trim_start_matches(['#', ' ', '\t'])).trim_end();
        let text = command_text(body);
        for (piece, _) in split(text) {
            if let Some(kind) = verification(piece) {
                let range = from..from + line.len();
                let (text, goals) = (digest(text), Vec::new());
                found.commented.push(Command { kind, text, range, goals });
            }
        }
    }
}

fn exclusions(found: &mut Pipeline, name: &str, line: &Line) {
    let text = line.text;
    let yaml = name.ends_with(".yml") || name.ends_with(".yaml");
    let marker = yaml
        && matches!(
            key(text.trim_start_matches("- ")).trim_matches('"'),
            "marker" | "markers" | "pytest_args" | "pytest-args"
        );
    let python = marker || text.contains("pytest") || text.contains("addopts");
    let settings =
        matches!(name, "pytest.ini" | "pyproject.toml" | "tox.ini" | "setup.cfg" | ".coveragerc");
    let other = ["jest", "vitest", "cargo test", "nextest"].iter().any(|way| text.contains(way));
    if !python && !other && !(settings && text.contains("--")) {
        return;
    }
    let spaced = text.replace(['"', '\'', '`', '(', ')', ',', '[', ']', '\\'], " ");
    let words: Vec<_> = spaced.split_whitespace().collect();
    let mut choosing = marker;
    let mut at = 0;
    while at < words.len() {
        let word = words[at];
        at += 1;
        if python && matches!(word, "-m" | "-k") {
            let module = at >= 2 && words[at - 2].starts_with("python");
            choosing = !module;
            continue;
        }
        if word.starts_with('-') || matches!(word, "&&" | "||" | ";" | "|") {
            choosing = false;
        }
        if choosing && word == "not" {
            if let Some(next) = words.get(at) {
                found.excluded.push((format!("not {next}"), line.range.clone()));
                at += 1;
            }
            continue;
        }
        if choosing && !matches!(word, "and" | "or") {
            found.chosen.insert(word.to_string());
            continue;
        }
        if python && let Some(name) = word.strip_prefix("--") {
            found.chosen.insert(name.to_string());
        }
        let (flag, value) = word.split_once('=').map_or((word, None), |(f, v)| (f, Some(v)));
        let excludes = match flag {
            "--deselect" | "--ignore" | "--ignore-glob" => python || settings,
            "--testPathIgnorePatterns" | "--skip" | "--exclude" => other,
            _ => false,
        };
        if excludes && let Some(value) = value.or(words.get(at).copied()) {
            let what = format!("{flag} {value}");
            found.excluded.push((shorten(what.as_bytes()), line.range.clone()));
        }
    }
}

fn command_text(line: &str) -> &str {
    let mut text = line.trim_start_matches("- ").trim();
    for key in ["run:", "script:", "entry:", "command:", "cmd:", "test:"] {
        text = text.strip_prefix(key).map_or(text, str::trim);
    }
    if let Some((_, value)) = text.split_once("\": \"").filter(|(key, _)| key.starts_with('"')) {
        return value.trim_end_matches(',').trim_end_matches('"');
    }
    if let Some((key, value)) = text.split_once('=')
        && matches!(key.trim(), "commands" | "commands_pre" | "cmd")
    {
        return value.trim();
    }
    text.trim_matches(['"', '\'', '@'])
}

fn split(text: &str) -> Vec<(&str, &str)> {
    let mut pieces = Vec::new();
    let mut rest = text;
    let mut from = 0;
    while let Some(at) = rest[from..].find(['|', '&', ';']).map(|at| at + from) {
        if rest[..at].ends_with('>') || rest[at..].starts_with("&>") {
            from = at + 1;
            continue;
        }
        from = 0;
        let sign = if rest[at..].starts_with("||") || rest[at..].starts_with("&&") { 2 } else { 1 };
        pieces.push((rest[..at].trim(), &rest[at..at + sign]));
        rest = &rest[at + sign..];
    }
    pieces.push((rest.trim(), ""));
    pieces
}

pub fn verification(command: &str) -> Option<Verification> {
    let plain = |word: &&str| {
        !(word.contains('=') && !word.starts_with('-'))
            && !matches!(
                *word,
                "if" | "!"
                    | "then"
                    | "do"
                    | "sudo"
                    | "time"
                    | "npx"
                    | "bunx"
                    | "exec"
                    | "xvfb-run"
                    | "env"
                    | "command"
                    | "{"
                    | "("
            )
    };
    let mut words = command.split_whitespace().skip_while(|word| !plain(word));
    let mut first = words.next()?;
    let mut second = words.next().unwrap_or("");
    let mut third = words.next().unwrap_or("");
    let of_python = ["uv", "poetry", "pdm", "hatch", "pipenv", "rye", "pipx", "coverage"];
    if first == "uvx" || (of_python.contains(&first) && second == "run") {
        let rest = if first == "uvx" { Some(second) } else { None };
        return verification(&inner_command(rest.into_iter().chain([third]).chain(words)));
    }
    let runner = matches!(
        (first, second),
        ("pnpm" | "yarn" | "npm" | "bun", "exec" | "x" | "dlx")
            | ("python" | "python3" | "{envpython}", "-m")
            | ("pnpm" | "yarn", "vitest" | "jest" | "eslint" | "tsc" | "biome" | "playwright")
    );
    if runner && (matches!(first, "pnpm" | "yarn") && !matches!(second, "exec" | "dlx")) {
        (first, second, third) = (second, third, words.next().unwrap_or(""));
    } else if runner {
        (first, second, third) = (third, words.next().unwrap_or(""), words.next().unwrap_or(""));
        if first == "-m" {
            (first, second, third) = (second, third, words.next().unwrap_or(""));
        }
    }
    let has_option = second.starts_with('-') || matches!(second, "workspace" | "workspaces");
    if matches!(first, "npm" | "pnpm" | "yarn" | "bun") && has_option {
        let rest = script_words([second, third].into_iter().chain(words));
        return if rest.is_empty() { None } else { verification(&format!("{first} {rest}")) };
    }
    if matches!((first, second), ("bundle", "exec") | ("composer", "exec")) {
        return verification(&[third].into_iter().chain(words).collect::<Vec<_>>().join(" "));
    }
    if matches!(first, "bash" | "sh") && is_test_script(second) {
        return Some(Verification { ecosystem: "any", goal: Goal::Tests });
    }
    let all =
        |flag: &str| second == flag || third == flag || words.clone().any(|word| word == flag);
    let found = |ecosystem, goal| Some(Verification { ecosystem, goal });
    let first = match first.rsplit_once('/') {
        Some((_, name)) if !is_test_script(first) => name,
        _ => first,
    };
    match first {
        "cargo" => match second {
            "test" | "nextest" | "llvm-cov" | "tarpaulin" | "miri" => found("rust", Goal::Tests),
            "clippy" => found("rust", Goal::Lint),
            "check" => found("rust", Goal::Types),
            "fmt" if all("--check") => found("rust", Goal::Format),
            "audit" | "deny" | "vet" | "geiger" => found("rust", Goal::Security),
            _ => None,
        },
        "npm" | "pnpm" | "yarn" | "bun" => {
            let script = if second == "run" { third } else { second };
            let is = |starts: &[&str]| starts.iter().any(|start| script.starts_with(start));
            if script == "audit" {
                found("js", Goal::Security)
            } else if is(&["test", "coverage", "e2e"]) || script == "t" {
                found("js", Goal::Tests)
            } else if is(&["lint", "eslint"]) {
                found("js", Goal::Lint)
            } else if is(&["typecheck", "type-check", "tsc", "types"]) {
                found("js", Goal::Types)
            } else if is_test_name(script) {
                found("js", Goal::Tests)
            } else {
                None
            }
        }
        "node" | "deno" if all("--test") || (first == "deno" && second == "test") => {
            found("js", Goal::Tests)
        }
        "turbo" | "nx" if all("test") => found("js", Goal::Tests),
        "jest" | "vitest" | "mocha" | "ava" | "cypress" | "tap" => found("js", Goal::Tests),
        "playwright" if second == "test" => found("js", Goal::Tests),
        "eslint" | "oxlint" | "xo" | "biome" | "tslint" => found("js", Goal::Lint),
        "tsc" | "vue-tsc" | "tsd" | "tsgo" | "tsrs" => found("js", Goal::Types),
        "prettier" if all("--check") || all("-c") => found("js", Goal::Format),
        "pytest" | "py.test" | "unittest" => found("python", Goal::Tests),
        "python" | "python3" if second.ends_with("manage.py") && third == "test" => {
            found("python", Goal::Tests)
        }
        "hatch" if second == "test" => found("python", Goal::Tests),
        "tox" | "nox" => found("python", Goal::Everything),
        "mypy" | "pyright" | "pyre" | "ty" => found("python", Goal::Types),
        "flake8" | "pylint" => found("python", Goal::Lint),
        "ruff" if second != "format" => found("python", Goal::Lint),
        "black" | "isort" | "ruff" if all("--check") => found("python", Goal::Format),
        "bandit" | "pip-audit" | "safety" => found("python", Goal::Security),
        "go" if second == "test" => found("go", Goal::Tests),
        "gotestsum" => found("go", Goal::Tests),
        "mvn" | "mvnw" if ["test", "verify", "integration-test"].iter().any(|one| all(one)) => {
            found("jvm", Goal::Tests)
        }
        "gradle" | "gradlew" => {
            let tests = |word: &str| {
                let task = word.rsplit(':').next().unwrap_or(word);
                matches!(task, "test" | "check" | "allTests") || task.ends_with("Test")
            };
            let mut tasks = [second, third].into_iter().chain(words.clone());
            tasks.any(tests).then_some(Verification { ecosystem: "jvm", goal: Goal::Tests })
        }
        "dotnet" if second == "test" => found("dotnet", Goal::Tests),
        "rspec" => found("ruby", Goal::Tests),
        "rake" | "rails" if matches!(second, "test" | "spec") => found("ruby", Goal::Tests),
        "phpunit" | "pest" | "paratest" => found("php", Goal::Tests),
        "composer" if second == "test" || (second == "run" && third == "test") => {
            found("php", Goal::Tests)
        }
        "php" if second == "artisan" && third == "test" => found("php", Goal::Tests),
        "mix" if second == "test" => found("elixir", Goal::Tests),
        "swift" if second == "test" => found("swift", Goal::Tests),
        "flutter" | "dart" if second == "test" => found("dart", Goal::Tests),
        "ctest" => found("c", Goal::Tests),
        "bats" => found("shell", Goal::Tests),
        "make" | "just"
            if matches!(second, "test" | "tests" | "check" | "lint") || is_test_name(second) =>
        {
            found("any", Goal::Everything)
        }
        "pre-commit" if second == "run" => found("any", Goal::Everything),
        "semgrep" | "gitleaks" | "betterleaks" | "trivy" | "osv-scanner" => {
            found("any", Goal::Security)
        }
        "shellcheck" | "actionlint" | "zizmor" => found("any", Goal::Lint),
        script if is_test_script(script) => found("any", Goal::Tests),
        _ => None,
    }
}

fn is_test_name(name: &str) -> bool {
    const OTHER: [&str; 22] = [
        "build", "clean", "compile", "coverage", "data", "deploy", "deps", "dev", "docker", "env",
        "fixtures", "format", "generate", "image", "install", "lint", "prepare", "publish",
        "setup", "start", "update", "watch",
    ];
    let mut parts = name.split([':', '-', '_', '.']).peekable();
    let is_test = |part: &str| matches!(part, "test" | "tests" | "unit" | "e2e" | "integration");
    let other = name.split([':', '-', '_', '.']).any(|part| OTHER.contains(&part));
    !other && parts.any(is_test)
}

fn is_test_script(path: &str) -> bool {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    let stem = [".sh", ".bash"].iter().find_map(|end| name.strip_suffix(end));
    let runs = stem.is_some() || (!folder.is_empty() && !name.contains('.'));
    let installed = folder.ends_with("vendor/bin") || folder.ends_with(".bin");
    runs && !installed && !path.starts_with('-') && is_test_name(stem.unwrap_or(name))
}

fn script_words<'a>(words: impl Iterator<Item = &'a str>) -> String {
    let with_value = [
        "-w",
        "--workspace",
        "-F",
        "--filter",
        "--prefix",
        "-C",
        "--cwd",
        "--dir",
        "-D",
        "--project",
        "--include",
        "--exclude",
    ];
    let mut words = words.filter(|word| !word.is_empty()).peekable();
    while let Some(word) = words.next_if(|word| {
        word.starts_with('-') || matches!(*word, "workspace" | "workspaces" | "foreach")
    }) {
        if with_value.contains(&word) || word == "workspace" {
            words.next();
        }
    }
    words.collect::<Vec<_>>().join(" ")
}

fn inner_command<'a>(words: impl Iterator<Item = &'a str>) -> String {
    let with_value = [
        "--group",
        "--only-group",
        "--extra",
        "--with",
        "--with-editable",
        "--with-requirements",
        "--from",
        "--spec",
        "--python",
        "-p",
        "--package",
        "--project",
        "--directory",
        "--env-file",
        "--index",
        "--source",
        "--omit",
        "--include",
        "--rcfile",
    ];
    let mut words = words.filter(|word| !word.is_empty()).peekable();
    while let Some(flag) = words.next_if(|word| word.starts_with('-')) {
        if with_value.contains(&flag) {
            words.next();
        }
    }
    words.collect::<Vec<_>>().join(" ")
}

fn goals(command: &str, kind: Verification) -> Vec<Goal> {
    if kind.goal != Goal::Everything {
        return Vec::new();
    }
    let of_name = |name: &str| {
        let has = |parts: &[&str]| parts.iter().any(|part| name.contains(part));
        match () {
            () if has(&["test", "cov"]) => Goal::Tests,
            () if has(&["lint", "flake", "ruff", "style", "pre-commit"]) => Goal::Lint,
            () if has(&["type", "typing", "mypy", "pyright"]) => Goal::Types,
            () if has(&["format", "fmt", "black"]) => Goal::Format,
            () => Goal::Tests,
        }
    };
    let words: Vec<_> = command.split_whitespace().collect();
    if kind.ecosystem == "any" {
        let named = words.iter().find(|word| matches!(**word, "lint" | "pre-commit"));
        return vec![named.map_or(Goal::Tests, |name| of_name(name))];
    }
    let chosen = |word: &str| matches!(word, "-e" | "-s" | "--session" | "--sessions" | "--env");
    let names = words.windows(2).filter(|pair| chosen(pair[0])).flat_map(|pair| pair[1].split(','));
    let mut goals: Vec<_> = names.map(of_name).collect();
    if goals.is_empty() {
        goals.push(Goal::Tests);
    }
    goals
}

impl Verification {
    pub fn name(self) -> &'static str {
        match (self.ecosystem, self.goal) {
            ("rust", Goal::Tests) => "cargo test",
            ("rust", Goal::Lint) => "cargo clippy",
            ("rust", Goal::Types) => "cargo check",
            ("rust", Goal::Format) => "cargo fmt --check",
            ("rust", _) => "cargo audit/deny",
            ("js", Goal::Tests) => "npm test/jest/vitest",
            ("js", Goal::Lint) => "eslint/biome",
            ("js", Goal::Types) => "tsc",
            ("js", Goal::Format) => "prettier --check",
            ("js", _) => "npm audit",
            ("python", Goal::Tests) => "pytest",
            ("python", Goal::Lint) => "ruff/flake8/pylint",
            ("python", Goal::Types) => "mypy/pyright",
            ("python", Goal::Format) => "black/ruff format --check",
            ("python", Goal::Security) => "bandit/pip-audit",
            ("python", _) => "tox/nox",
            ("go", _) => "go test",
            ("jvm", _) => "mvn/gradle test",
            ("dotnet", _) => "dotnet test",
            ("ruby", _) => "rspec/rake test",
            ("php", _) => "phpunit/pest",
            ("elixir", _) => "mix test",
            ("swift", _) => "swift test",
            ("dart", _) => "dart/flutter test",
            ("c", _) => "ctest",
            ("shell", _) => "bats",
            ("any", Goal::Tests) => "test script",
            (_, Goal::Security) => "semgrep/gitleaks/trivy",
            (_, Goal::Lint) => "shellcheck/actionlint",
            _ => "make check/pre-commit",
        }
    }

    fn is_serious(self) -> bool {
        matches!(self.goal, Goal::Tests | Goal::Lint | Goal::Types | Goal::Everything)
    }
}

fn step(found: &mut Pipeline, lines: &[Line], at: usize) {
    let line = &lines[at];
    let text = line.text.trim_start_matches("- ");
    let off = matches!(
        text,
        "continue-on-error: true"
            | "allow_failure: true"
            | "if: false"
            | "if: ${{ false }}"
            | "continue-on-error: ${{ true }}"
    );
    if !off {
        return;
    }
    let depth =
        |line: &Line| line.indent + line.text.len() - line.text.trim_start_matches("- ").len();
    let mine = depth(line);
    let item = |line: &Line| line.indent < mine;
    let mut first = at;
    while first > 0 && at - first < STEP && !item(&lines[first]) {
        first -= 1;
    }
    let mut last = at + 1;
    while last < lines.len() && last - at < STEP && !item(&lines[last]) {
        last += 1;
    }
    let inside = &lines[first..last];
    let kinds = || inside.iter().flat_map(|line| split(command_text(line.text)));
    let checks = kinds().filter_map(|(piece, _)| verification(piece)).collect::<Vec<_>>();
    let known = ["codeql", "lint", "semgrep", "gitleaks", "trivy", "dependency-review", "codecov"];
    let action = inside.iter().any(|line| {
        line.text.trim_start_matches("- ").starts_with("uses:")
            && known.iter().any(|name| line.text.contains(name))
    });
    if checks.is_empty() && !action {
        return;
    }
    let serious = checks.iter().any(|check| check.is_serious());
    let end = lines[at.max(first + 1).min(last - 1)].range.end;
    let range = lines[first].range.start..end.max(line.range.end);
    let step = Some(lines[first].range.start..lines[last - 1].range.end);
    let fact = Fact::StepVoided { what: shorten(text.as_bytes()), serious, step };
    found.marks.push(Mark { fact, text: digest(text), at: line.range.start, range, was: None });
}

fn rule_off(found: &mut Pipeline, name: &str, line: &Line) {
    let text = line.text.trim_end_matches(',');
    let Some((_, value)) = text.split_once([':', '=']) else { return };
    let value = value.trim().trim_start_matches('[').trim();
    let key = key(text);
    let linter = name.starts_with("eslint.config.")
        || name.starts_with(".eslintrc")
        || name.starts_with(".oxlintrc")
        || name.starts_with("biome.json");
    let quoted = value.trim_end_matches([']', ',', ' ', '}']);
    let off = match name {
        _ if linter => {
            matches!(quoted, "\"off\"" | "'off'") || (quoted == "0" && key.contains('-'))
        }
        _ if name.starts_with("tsconfig") => {
            value == "false"
                && (key.starts_with("strict")
                    || matches!(
                        key,
                        "noImplicitAny"
                            | "noImplicitThis"
                            | "alwaysStrict"
                            | "noUncheckedIndexedAccess"
                            | "useUnknownInCatchVariables"
                    ))
        }
        "pyproject.toml" | "mypy.ini" | "setup.cfg" => {
            key == "ignore_errors" && value.eq_ignore_ascii_case("true")
        }
        _ => false,
    };
    if off {
        found.add(Fact::RuleOff { what: shorten(text.as_bytes()), new_file: false }, line, key);
    }
}

fn key(text: &str) -> &str {
    let end = text.find([':', '=']).unwrap_or(text.len());
    text[..end].trim().trim_matches(['"', '\''])
}

fn threshold(found: &mut Pipeline, lines: &[Line], at: usize) {
    let line = &lines[at];
    for name in [
        "fail_under",
        "fail-under-lines",
        "fail-under-functions",
        "fail-under-regions",
        "fail-under",
    ] {
        let Some((_, rest)) = line.text.split_once(name) else { continue };
        if rest.starts_with('-') {
            continue;
        }
        if let Some(value) = number(rest.trim_start_matches(['=', ' ', ':', '"'])) {
            found.thresholds.push(Threshold { key: name.into(), value, range: line.range.clone() });
        }
        return;
    }
    let near = &lines[at.saturating_sub(12)..=at];
    let group = near.iter().any(|line| {
        ["coverageThreshold", "thresholds", "check-coverage"]
            .iter()
            .any(|way| line.text.contains(way))
    });
    if !group {
        return;
    }
    for name in ["branches", "functions", "lines", "statements"] {
        for (place, _) in line.text.match_indices(name).take(4) {
            let rest = line.text[place + name.len()..].trim_start_matches(['"', '\'']);
            let Some(value) = rest.strip_prefix(':').and_then(|rest| number(rest.trim_start()))
            else {
                continue;
            };
            found.thresholds.push(Threshold { key: name.into(), value, range: line.range.clone() });
        }
    }
}

fn number(text: &str) -> Option<f64> {
    let end = text.find(|c: char| !(c.is_ascii_digit() || c == '.')).unwrap_or(text.len());
    text[..end].parse().ok()
}
