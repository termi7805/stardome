mod commands;
mod containers;
mod install;
mod texts;
mod workflow;
mod yaml;

use std::collections::HashSet;
use std::ops::Range;
use std::time::Instant;

use crate::content::{Change, File, Side};
use crate::module::{Module, Report, Severity};
use crate::texts::Lang;
use crate::weakened::{self, Mark, Pattern, Told, path};
use containers::{Containers, Image};
use install::Script;
use workflow::{Pin, Workflow};

const NAME: &str = "stardome:environment";
const RULES: [&str; 7] = [
    "stardome:environment/widened-permission",
    "stardome:environment/exposed-workflow",
    "stardome:environment/unpinned-version",
    "stardome:environment/weakened-isolation",
    "stardome:environment/exposed-port",
    "stardome:environment/install-script",
    "stardome:environment/unsafe-download",
];

static KUBERNETES: Pattern = Pattern::new(r"^kind:\s*\w+");
static VERSIONED: Pattern = Pattern::new(r"^apiVersion:\s*\S+");
static NO_SCRIPTS: Pattern =
    Pattern::new(r"^\s*(ignore-scripts\s*=\s*true|enableScripts\s*:\s*false)\b");
static INSTALLS: Pattern =
    Pattern::new(r"\b(npm|pnpm|yarn|bun)\s+(ci|i|install|add)\b[^&|;\n]{0,300}");
static ARGUMENT: Pattern = Pattern::new(r"--ignore-scripts\b");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Danger {
    Piped,
    Unchecked,
    Setting,
    Host,
    Mode,
    Setuid,
    Sudo,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Loose {
    Privileged,
    Escalation,
    Host,
    Unconfined,
    Root,
    Disk,
    Socket,
    Capability,
}

#[derive(Debug)]
pub enum Fact {
    Command { danger: Danger, what: String, serious: bool },
    Permission { scope: String, before: Option<String>, minor: bool, limited: bool },
    PermissionsGone,
    Trigger { name: String, runs: bool },
    Injected { what: String, serious: bool },
    Unpinned { before: String, now: String },
    RootUser { before: String },
    Isolation { loose: Loose, what: String, unit: String, new: bool },
    WallGone { wall: String, place: String },
    Port { before: String, now: String },
    Cluster { admin: bool, unit: String },
    InstallScript { name: String, changed: bool, risky: bool },
    Program { name: String, what: String },
    ScriptsOn,
}

pub struct Found {
    side: Side,
    fact: Fact,
    range: Range<usize>,
}

pub struct Environment {
    pub lang: Lang,
}

impl Fact {
    fn rule(&self) -> &'static str {
        match self {
            Self::Command { danger: Danger::Mode | Danger::Setuid | Danger::Sudo, .. }
            | Self::Permission { .. }
            | Self::PermissionsGone
            | Self::Cluster { .. } => "stardome:environment/widened-permission",
            Self::Command { .. } => "stardome:environment/unsafe-download",
            Self::Trigger { .. } | Self::Injected { .. } => "stardome:environment/exposed-workflow",
            Self::Unpinned { .. } => "stardome:environment/unpinned-version",
            Self::RootUser { .. } | Self::Isolation { .. } | Self::WallGone { .. } => {
                "stardome:environment/weakened-isolation"
            }
            Self::Port { .. } => "stardome:environment/exposed-port",
            Self::InstallScript { .. } | Self::Program { .. } | Self::ScriptsOn => {
                "stardome:environment/install-script"
            }
        }
    }

    fn severity(&self) -> Severity {
        match self {
            Self::Trigger { runs: true, .. }
            | Self::Injected { serious: true, .. }
            | Self::InstallScript { risky: true, .. }
            | Self::Command { serious: true, .. }
            | Self::Isolation { loose: Loose::Privileged | Loose::Disk, new: false, .. } => {
                Severity::High
            }
            Self::Isolation { loose: Loose::Privileged, .. } => Severity::Medium,
            Self::Permission { scope, limited: true, .. } if scope == "*" => Severity::High,
            Self::Permission { scope, .. } if scope == "id-token" => Severity::Low,
            Self::Trigger { .. }
            | Self::Isolation { new: true, .. }
            | Self::Permission { minor: true, .. }
            | Self::Command { danger: Danger::Piped | Danger::Host | Danger::Setuid, .. } => {
                Severity::Low
            }
            _ => Severity::Medium,
        }
    }

    fn detail(&self) -> String {
        format!("{self:?}")
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Workflow,
    Yaml,
    Compose,
    Kubernetes,
    Docker,
    Shell,
    Package,
    Composer,
    Program,
    Settings,
}

#[derive(Default)]
struct Read {
    flow: Workflow,
    containers: Containers,
    image: Image,
    pins: Vec<Pin>,
    scripts: Vec<Script>,
    no_scripts: Vec<Range<usize>>,
    installs: Vec<Range<usize>>,
    own: bool,
}

fn kind(path: &str, bytes: &[u8]) -> Option<Kind> {
    let name = path.rsplit('/').next().unwrap_or(path);
    let lower = name.to_ascii_lowercase();
    let yaml = lower.ends_with(".yml") || lower.ends_with(".yaml");
    let under = |folder: &str| path.starts_with(folder) || path.contains(&format!("/{folder}"));
    let docker = lower.starts_with("dockerfile")
        || lower.starts_with("containerfile")
        || lower.ends_with(".dockerfile");
    match name {
        _ if docker && !lower.ends_with(".dockerignore") => return Some(Kind::Docker),
        _ if yaml && (under(".github/workflows/") || lower.starts_with("action.")) => {
            return Some(Kind::Workflow);
        }
        _ if yaml && (lower.starts_with("docker-compose") || lower.starts_with("compose")) => {
            return Some(Kind::Compose);
        }
        _ if yaml
            && (lower == ".gitlab-ci.yml"
                || under(".gitlab/")
                || under(".circleci/")
                || lower == ".travis.yml"
                || lower.contains("pipelines")) =>
        {
            return Some(Kind::Yaml);
        }
        ".yarnrc.yml" | ".npmrc" => return Some(Kind::Settings),
        _ if yaml => {
            let is_it = KUBERNETES.is_in(bytes) && VERSIONED.is_in(bytes);
            return is_it.then_some(Kind::Kubernetes);
        }
        "package.json" => return Some(Kind::Package),
        "composer.json" => return Some(Kind::Composer),
        "setup.py" | "build.rs" => return Some(Kind::Program),
        "Makefile" | "makefile" | "GNUmakefile" | "justfile" | "Justfile" | "Jenkinsfile"
        | "sudoers" | "Vagrantfile" => return Some(Kind::Shell),
        _ => {}
    }
    let ending = lower.rsplit_once('.').map_or("", |(_, ending)| ending);
    let hook = [".husky/", ".githooks/"].iter().any(|folder| under(folder));
    let shebang = bytes.starts_with(b"#!") && {
        let first = bytes.split(|byte| *byte == b'\n').next().unwrap_or_default();
        first.trim_ascii_end().ends_with(b"sh")
    };
    let shell = matches!(ending, "sh" | "bash" | "zsh" | "ksh" | "mk" | "ps1") || hook || shebang;
    shell.then_some(Kind::Shell)
}

impl Module for Environment {
    fn name(&self) -> &str {
        NAME
    }

    fn rules(&self) -> &'static [&'static str] {
        &RULES
    }

    fn review(&self, change: &Change, deadline: Instant) -> Result<Report, String> {
        let mut report = Report::default();
        if change.starting {
            return Ok(report);
        }
        let (mut before, mut after, mut pairs) = (Vec::new(), Vec::new(), Vec::new());
        for file in &change.files {
            if Instant::now() > deadline {
                return Err(self.lang.out_of_time().to_string());
            }
            let (old_marks, old) = self.read(file, Side::Before, &mut report);
            let (new_marks, new) = self.read(file, Side::After, &mut report);
            let own = if file.after.is_some() { new.own } else { old.own };
            if let Some(version) = file.after.as_ref().or(file.before.as_ref()).filter(|_| !own) {
                report.outside.push(version.path.clone());
            }
            before.push(old_marks);
            after.push(new_marks);
            pairs.push((old, new));
        }
        let mut found = Vec::new();
        let mut told = HashSet::new();
        for (index, mark) in weakened::surplus(&before, after) {
            let Mark { mut fact, range, .. } = mark;
            if let Fact::Isolation { loose, unit, new, .. } = &mut fact {
                *new = !pairs[index].0.containers.has(unit);
                let worth = matches!(loose, Loose::Privileged | Loose::Disk | Loose::Socket);
                if *new && !(worth && told.insert((index, *loose))) {
                    continue;
                }
            }
            if let Fact::Cluster { unit, admin: false } = &fact
                && !pairs[index].0.containers.has(unit)
            {
                continue;
            }
            found.push((index, Found { side: Side::After, fact, range }));
        }
        for (index, (old, new)) in pairs.iter_mut().enumerate() {
            if change.files[index].after.is_none() {
                continue;
            }
            let mut own = workflow::compare(&old.flow, &new.flow);
            own.extend(workflow::loosened(&old.pins, &new.pins));
            own.extend(containers::compare(&old.containers, &new.containers));
            own.extend(containers::lost_user(&old.image, &new.image));
            own.extend(install::compare(&old.scripts, std::mem::take(&mut new.scripts)));
            own.extend(scripts_on(old, new));
            found.extend(own.into_iter().map(|one| (index, one)));
        }
        let mut told = Vec::new();
        for (file, Found { side, fact, range }) in found {
            let Some(version) = change.files[file].side(side) else { continue };
            let path = path(version);
            let is_flow = path.contains(".github/workflows/");
            let severity = match weakened::is_aside(&path) && !is_flow {
                true => Severity::Low,
                false => fact.severity(),
            };
            let (explanation, fix) = self.lang.environment(&fact);
            let (rule, fix, detail) = (fact.rule(), fix.to_string(), fact.detail());
            told.push(Told { file, side, range, rule, severity, explanation, fix, detail });
        }
        weakened::finish(change, told, self.lang, &mut report);
        Ok(report)
    }
}

impl Environment {
    fn read(&self, file: &File, side: Side, report: &mut Report) -> (Vec<Mark<Fact>>, Read) {
        let (mut marks, mut read) = (Vec::new(), Read::default());
        let Some(version) = file.side(side).filter(|version| !version.symlink) else {
            return (marks, read);
        };
        let path = path(version);
        let Some(kind) = kind(&path, version.bytes()) else { return (marks, read) };
        read.own = true;
        let told = side == Side::After;
        let bytes = weakened::readable(version, &mut report.unreviewed, self.lang, told);
        let Some(text) = bytes.and_then(|bytes| str::from_utf8(bytes).ok()) else {
            return (marks, read);
        };
        let text_bytes = text.as_bytes();
        let done = match kind {
            Kind::Workflow | Kind::Yaml | Kind::Compose | Kind::Kubernetes => {
                read_yaml(kind, text, &mut marks, &mut read)
            }
            Kind::Program => install::program(&path, text_bytes, &mut marks),
            Kind::Package => {
                read.scripts = install::npm(text);
                Some(())
            }
            Kind::Composer => {
                read.scripts = install::composer(text);
                Some(())
            }
            Kind::Docker | Kind::Shell | Kind::Settings => Some(()),
        };
        if done.is_none() && told {
            let reason = self.lang.trap_problem(&crate::traps::Problem::TooComplex);
            report.unreviewed.push((version.path.clone(), reason.to_string()));
        }
        if matches!(kind, Kind::Docker | Kind::Shell | Kind::Settings | Kind::Package) {
            let lines = commands::lines(text);
            for line in &lines {
                commands::read(text, line.clone(), &mut marks);
            }
            if kind == Kind::Docker {
                read.image = containers::dockerfile(text, &lines);
                read.pins.append(&mut read.image.pins);
            }
        }
        if kind == Kind::Settings {
            read.no_scripts = NO_SCRIPTS.all(text_bytes).collect();
        } else if !matches!(kind, Kind::Kubernetes | Kind::Composer | Kind::Program) {
            let installs = INSTALLS.all(text_bytes);
            let (off, on) = installs.partition(|range| ARGUMENT.is_in(&text_bytes[range.clone()]));
            (read.no_scripts, read.installs) = (off, on);
        }
        (marks, read)
    }
}

fn read_yaml(kind: Kind, text: &str, marks: &mut Vec<Mark<Fact>>, read: &mut Read) -> Option<()> {
    let entries = yaml::read(text)?;
    for entry in &entries {
        if entry.lines.is_empty() {
            commands::read(text, entry.range.clone(), marks);
            continue;
        }
        let mut last: Option<Range<usize>> = None;
        for line in &entry.lines {
            let joined = match last.take() {
                Some(open) => open.start..line.end,
                None => line.clone(),
            };
            match text[line.clone()].ends_with('\\') {
                true => last = Some(joined),
                false => commands::read(text, joined, marks),
            }
        }
        if let Some(open) = last {
            commands::read(text, open, marks);
        }
    }
    match kind {
        Kind::Workflow => {
            read.flow = workflow::read(text, &entries, marks);
            for entry in entries.iter().filter(|entry| entry.key() == "uses") {
                read.pins.extend(workflow::action(&entry.value, &entry.range));
            }
        }
        Kind::Compose | Kind::Kubernetes => {
            read.containers = containers::read(&entries, kind == Kind::Compose, marks);
            read.pins.append(&mut read.containers.pins);
        }
        _ => {}
    }
    Some(())
}

fn scripts_on(old: &Read, new: &Read) -> Option<Found> {
    let lost = new.no_scripts.len() < old.no_scripts.len();
    let settings = old.installs.is_empty() && new.installs.is_empty();
    if !lost || !(settings || new.installs.len() > old.installs.len()) {
        return None;
    }
    let range = old.no_scripts.last()?.clone();
    Some(Found { side: Side::Before, fact: Fact::ScriptsOn, range })
}
