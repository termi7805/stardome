pub(crate) mod files;
mod hidden;
mod permits;
mod settings;
mod shown;
mod tree;

use std::cmp::Reverse;
use std::collections::HashMap;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use crate::content::{Change, File, RepoPath, Side, Version};
use crate::module::{Finding, Location, Module, Report, Severity};
use crate::texts::Lang;
use crate::traps::is_test_file;
use files::Place;
pub use files::{Kind, Who};
pub use permits::{Reach, Rule};
pub use settings::Wall;
use settings::{Barrier, Settings};
pub use shown::command as shown_command;

const MOST_FINDINGS: usize = 1000;
const MARKED: usize = 32 << 20;
const SHORT: usize = 400;

const RULES: [&str; 12] = [
    "stardome:agents/automatic-command",
    "stardome:agents/changed-program",
    "stardome:agents/changed-instructions",
    "stardome:agents/widened-permission",
    "stardome:agents/unattended-mode",
    "stardome:agents/weakened-isolation",
    "stardome:agents/mcp-server",
    "stardome:agents/added-plugin",
    "stardome:agents/redirected-connection",
    "stardome:agents/removed-restriction",
    "stardome:agents/hidden-text",
    "stardome:agents/reordered-text",
];

pub struct Agents {
    pub lang: Lang,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum How {
    New,
    Changed,
    Removed,
    Linked,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Everything,
    NoWarning,
    Orders,
    Edits,
    Judge,
    Never,
    Trusted,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Opening {
    NoSandbox,
    Outside(Option<String>),
    Network(String),
    Sockets,
    Weaker,
}

#[derive(Clone, Debug)]
pub enum Fact {
    File { who: Who, kind: Kind, how: How },
    Permit { who: Who, rule: Rule, brief: bool, denied: bool },
    Folder { who: Who, path: String, write: bool },
    Mode { who: Who, mode: Mode },
    Open { who: Who, opening: Opening },
    Hook { who: Who, event: String, command: String, sends: bool },
    HookModel { who: Who, event: String },
    Program { who: Who, name: String, command: String },
    Inline { who: Who, command: String },
    Server { who: Who, name: String, local: bool, target: String, secrets: Vec<String>, asks: bool },
    Approved { who: Who, server: Option<String> },
    Package { who: Who, name: String, starts: bool },
    Redirect { who: Who, name: String, to: String, local: bool },
    Told { who: Who, from: String, far: bool },
    Shared { who: Who },
    Installed(Box<Fact>),
    WallGone { who: Who, wall: Wall, subject: Rule, replaced: bool },
    Hidden { count: usize, sample: String, name: bool, severity: Severity },
    Moved { count: usize, sample: String, name: bool, severity: Severity },
}

pub struct Mark {
    fact: Fact,
    seed: u64,
    range: Option<Range<usize>>,
    was: Option<usize>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Problem {
    Broken,
    Comments,
    Repeated,
    Header,
    Unclear,
    Large,
    Binary,
    Link,
    TooMany,
}

impl Fact {
    pub fn rule(&self) -> &'static str {
        match self {
            Self::File { kind: Kind::Plugin, .. } => "stardome:agents/automatic-command",
            Self::File { kind: Kind::Script | Kind::HookScript, .. } => {
                "stardome:agents/changed-program"
            }
            Self::File { .. } | Self::Told { .. } => "stardome:agents/changed-instructions",
            Self::Permit { .. } => "stardome:agents/widened-permission",
            Self::Mode { .. } => "stardome:agents/unattended-mode",
            Self::Folder { .. } | Self::Open { .. } => "stardome:agents/weakened-isolation",
            Self::Hook { .. }
            | Self::HookModel { .. }
            | Self::Program { .. }
            | Self::Inline { .. } => "stardome:agents/automatic-command",
            Self::Server { .. } | Self::Approved { .. } => "stardome:agents/mcp-server",
            Self::Package { .. } => "stardome:agents/added-plugin",
            Self::Redirect { .. } | Self::Shared { .. } => "stardome:agents/redirected-connection",
            Self::Installed(fact) => fact.rule(),
            Self::WallGone { .. } => "stardome:agents/removed-restriction",
            Self::Hidden { .. } => "stardome:agents/hidden-text",
            Self::Moved { .. } => "stardome:agents/reordered-text",
        }
    }

    fn is_lasting(&self) -> bool {
        matches!(self, Self::File { kind, how, .. } if *kind == Kind::Plugin || *how == How::Linked)
    }

    fn detail(&self) -> String {
        match self {
            Self::File { who, kind, .. } => format!("{who:?} {kind:?}"),
            Self::Permit { who, rule, brief, .. } => format!("{who:?} {rule:?} {brief}"),
            Self::WallGone { who, wall, subject, .. } => format!("{who:?} {wall:?} {subject:?}"),
            Self::Installed(fact) => format!("installed {}", fact.detail()),
            fact => format!("{fact:?}"),
        }
    }

    fn severity(&self) -> Severity {
        match self {
            Self::Hidden { severity, .. } | Self::Moved { severity, .. } => *severity,
            Self::Installed(fact) => fact.severity().min(Severity::Medium),
            Self::File { kind: Kind::Plugin, how: How::New | How::Linked, .. }
            | Self::Permit { denied: true, .. }
            | Self::Mode { mode: Mode::Everything | Mode::NoWarning, .. }
            | Self::Open { opening: Opening::NoSandbox | Opening::Sockets, .. }
            | Self::Hook { .. }
            | Self::Program { .. }
            | Self::Server { local: true, asks: false, .. }
            | Self::Approved { .. }
            | Self::Package { starts: true, .. }
            | Self::Redirect { local: false, .. }
            | Self::WallGone { wall: Wall::Deny | Wall::Isolation, replaced: false, .. } => {
                Severity::High
            }
            Self::Permit { rule, .. } => match rule.reach() {
                Reach::Look => Severity::Low,
                reach if settings::is_serious(reach) => Severity::High,
                _ => Severity::Medium,
            },
            Self::Folder { path, .. } if is_everywhere(path) => Severity::High,
            Self::Open { opening: Opening::Outside(Some(command)), .. } if command == "*" => {
                Severity::High
            }
            Self::Open { opening: Opening::Network(host), .. } if host != "*" => Severity::Low,
            Self::File { how: How::Removed, .. }
            | Self::File { kind: Kind::Script, .. }
            | Self::Inline { .. }
            | Self::Told { far: false, .. } => Severity::Low,
            Self::File { kind: Kind::HookScript | Kind::Plugin, .. } => Severity::Medium,
            Self::File { .. } => Severity::Low,
            _ => Severity::Medium,
        }
    }
}

impl Mark {
    fn detail(&self) -> String {
        format!("{} {}", self.fact.detail(), self.seed)
    }
}

fn is_everywhere(path: &str) -> bool {
    let path = path.trim_end_matches(['*', '/']);
    matches!(
        path,
        "" | "~" | "$HOME" | "${HOME}" | "/home" | "/Users" | "/root" | "C:" | "C:\\" | ":root"
    )
}

fn digest(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

struct Seen {
    place: Option<Place>,
    settings: Settings,
}

impl Module for Agents {
    fn name(&self) -> &str {
        "stardome:agents"
    }

    fn rules(&self) -> &'static [&'static str] {
        &RULES
    }

    fn reads_ignored(&self) -> bool {
        true
    }

    fn review(&self, change: &Change, deadline: Instant) -> Result<Report, String> {
        let mut report = Report::default();
        let mut marks: Vec<(usize, Side, Mark)> = Vec::new();
        let mut seen = Vec::new();
        let gone = change.files.iter().filter(|file| {
            file.after.as_ref().map(|version| &version.path)
                != file.before.as_ref().map(|version| &version.path)
        });
        let gone = gone.filter_map(|file| place(&file.before)).map(|place| depth(&place));
        let deepest = gone.max().unwrap_or(0);
        for (index, file) in change.files.iter().enumerate() {
            if Instant::now() > deadline {
                return Err(self.lang.out_of_time().to_string());
            }
            let before = see(&file.before);
            let mut after = see(&file.after);
            if let Some(version) = &file.after {
                self.report_reading(version, &after, &mut report);
            }
            let mut new = std::mem::take(&mut after.settings.marks);
            let mark = file_mark(file, &before.place, &after.place);
            if let Some(mark) = mark.filter(|mark| !change.undated || mark.fact.is_lasting()) {
                match file.after {
                    Some(_) => new.push(mark),
                    None => marks.push((index, Side::Before, mark)),
                }
            }
            if before.place == after.place {
                follow(&before.settings.marks, &mut new);
            }
            let raised = after
                .place
                .as_ref()
                .is_some_and(|place| depth(place) < before.place.as_ref().map_or(deepest, depth));
            for mark in new.iter_mut().filter(|_| raised) {
                mark.range = None;
                mark.was = None;
            }
            marks.extend(new.into_iter().map(|mark| (index, Side::After, mark)));
            if let Some(version) = &file.after {
                let moved = file.before.as_ref().is_none_or(|before| before.path != version.path);
                let mut new = hidden_marks(version, &after.place, moved);
                if let Some(before_version) = file.before.as_ref().filter(|_| !new.is_empty()) {
                    follow(&hidden_marks(before_version, &before.place, false), &mut new);
                }
                marks.extend(new.into_iter().map(|mark| (index, Side::After, mark)));
            }
            seen.push((before, after));
        }
        if !close(&seen, &mut marks, deadline) {
            return Err(self.lang.out_of_time().to_string());
        }
        marks.sort_by_key(|(index, side, mark)| {
            let start = mark.range.as_ref().map_or(0, |range| range.start);
            (*index, Reverse(mark.fact.severity()), *side, start)
        });
        let mut left = MARKED;
        let mut told = vec![0; change.files.len()];
        for (index, side, mut mark) in marks {
            if let Some(range) = &mut mark.range {
                if range.len() > left {
                    range.end = range.start + range.len().min(SHORT);
                }
                left = left.saturating_sub(range.len());
            }
            told[index] += 1;
            let Some(version) = change.files[index].side(side) else { continue };
            if told[index] <= MOST_FINDINGS {
                report.findings.push(self.finding(version.path.clone(), side, mark));
            } else if told[index] == MOST_FINDINGS + 1 {
                self.skip(version, Problem::TooMany, &mut report);
            }
        }
        Ok(report)
    }
}

impl Agents {
    fn finding(&self, path: RepoPath, side: Side, mark: Mark) -> Finding {
        let (explanation, fix) = self.lang.agent(&mark.fact);
        let detail = mark.detail();
        Finding {
            rule: mark.fact.rule().to_string(),
            severity: mark.fact.severity(),
            location: Location { path, side, range: mark.range },
            explanation,
            fix: fix.to_string(),
            was: mark.was,
            same: None,
            shown: None,
            context: None,
            detail,
        }
    }

    fn skip(&self, version: &Version, problem: Problem, report: &mut Report) {
        let reason = self.lang.agent_problem(problem).to_string();
        report.unreviewed.push((version.path.clone(), reason));
    }

    fn report_reading(&self, version: &Version, seen: &Seen, report: &mut Report) {
        let kind = seen.place.as_ref().map(|place| place.kind);
        if version.symlink {
            if kind.is_some_and(|kind| kind.is_configuration() || kind == Kind::Folder) {
                self.skip(version, Problem::Link, report);
            }
        } else if !hidden::is_text(version.bytes()) {
            if kind.is_some() || files::is_readable(&path(version)) {
                self.skip(version, Problem::Binary, report);
            } else {
                report.outside.push(version.path.clone());
            }
        } else if let Some(problem) = seen.settings.problem {
            self.skip(version, problem, report);
        }
    }
}

fn path(version: &Version) -> String {
    String::from_utf8_lossy(version.path.as_bytes()).into_owned()
}

fn place(version: &Option<Arc<Version>>) -> Option<Place> {
    version.as_ref().and_then(|version| files::place(&path(version)))
}

fn depth(place: &Place) -> usize {
    place.base.split('/').filter(|part| !part.is_empty()).count()
}

fn see(version: &Option<Arc<Version>>) -> Seen {
    let place = place(version);
    let settings = match (version, &place) {
        (Some(version), Some(place)) if !version.symlink => {
            settings::read(place, &path(version), version.bytes())
        }
        _ => Settings { unread: version.is_some(), ..Settings::default() },
    };
    Seen { place, settings }
}

fn key(mark: &Mark) -> u64 {
    digest((mark.fact.rule(), format!("{:?}", mark.fact), mark.seed))
}

fn follow(old: &[Mark], new: &mut [Mark]) {
    let mut places: HashMap<u64, Vec<usize>> = HashMap::new();
    for mark in old.iter().rev() {
        if let Some(range) = &mark.range {
            places.entry(key(mark)).or_default().push(range.start);
        }
    }
    for mark in new.iter_mut().filter(|mark| mark.range.is_some()) {
        mark.was = places.get_mut(&key(mark)).and_then(Vec::pop);
    }
}

fn file_mark(file: &File, before: &Option<Place>, after: &Option<Place>) -> Option<Mark> {
    let place = after.as_ref().or(before.as_ref().filter(|_| file.after.is_none()))?;
    let kind = place.kind;
    let told = kind.is_instructions()
        || matches!(kind, Kind::Script | Kind::HookScript | Kind::Plugin | Kind::Subfolder);
    let linked = file.after.as_ref().is_some_and(|version| version.symlink);
    let same = before.as_ref().is_some_and(|before| before.kind == kind);
    let how = match (&file.after, same) {
        (None, _) => How::Removed,
        _ if linked => How::Linked,
        (_, true) => How::Changed,
        _ => How::New,
    };
    let fact = Fact::File { who: place.who, kind, how };
    (told && (linked || kind != Kind::Subfolder)).then_some(Mark {
        fact,
        seed: 0,
        range: None,
        was: None,
    })
}

fn is_recorded(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let kinds = [".snap", ".txt", ".out", ".log", ".ansi", ".golden", ".stdout", ".stderr"];
    let kept = |folder: &str| matches!(folder, "__snapshots__" | "snapshots" | "testdata");
    kinds.iter().any(|kind| name.ends_with(kind))
        && (is_test_file(path) || path.split('/').any(kept))
}

fn hidden_marks(version: &Version, place: &Option<Place>, with_name: bool) -> Vec<Mark> {
    let name = path(version);
    let reader = match place {
        Some(_) => hidden::Reader::Agent,
        None if files::is_code(&name) => hidden::Reader::Code,
        None if is_recorded(&name) => hidden::Reader::Recorder,
        None => hidden::Reader::Anyone,
    };
    let mut marks = Vec::new();
    let mut told = [0; 3];
    let mut add = |found: hidden::Hidden, name: bool| {
        let count = &mut told[found.severity as usize];
        *count += 1;
        if *count > MOST_FINDINGS + 1 {
            return;
        }
        let (count, sample, severity) = (found.count, found.sample, found.severity);
        let fact = match found.moves_text {
            true => Fact::Moved { count, sample, name, severity },
            false => Fact::Hidden { count, sample, name, severity },
        };
        marks.push(Mark {
            fact,
            seed: found.seed,
            range: (!name).then_some(found.range),
            was: None,
        });
    };
    if with_name {
        hidden::scan(version.path.as_bytes(), reader, |found| add(found, true));
    }
    if hidden::is_text(version.bytes()) {
        hidden::scan(version.bytes(), reader, |found| add(found, false));
    }
    marks
}

fn close(seen: &[(Seen, Seen)], marks: &mut Vec<(usize, Side, Mark)>, deadline: Instant) -> bool {
    let reaches = |one: &Place, other: &Place| {
        one.who == other.who
            && (one.base == other.base
                || one.base.is_empty()
                || other.base.starts_with(&format!("{}/", one.base)))
    };
    for (index, (before, after)) in seen.iter().enumerate() {
        let Some(place) = &before.place else { continue };
        let unread = after.place.is_some() && after.settings.unread;
        if unread || before.settings.barriers.is_empty() {
            continue;
        }
        let near: Vec<_> = seen
            .iter()
            .map(|(_, after)| after)
            .filter(|after| after.place.as_ref().is_some_and(|other| reaches(other, place)))
            .collect();
        let was_there = |barrier: &Barrier, other: &Barrier| {
            before.settings.barriers.iter().any(|old| {
                old.wall == barrier.wall && old.scope == other.scope && old.subject == other.subject
            })
        };
        for barrier in &before.settings.barriers {
            if Instant::now() > deadline {
                return false;
            }
            let mut now = near.iter().flat_map(|after| &after.settings.barriers);
            if now.clone().any(|other| barrier.is_kept_by(other)) {
                continue;
            }
            let subject = (barrier.scope.clone(), barrier.subject.clone());
            let opened = near.iter().any(|after| after.settings.open.contains(&subject))
                && !before.settings.open.contains(&subject);
            if opened {
                if barrier.wall == Wall::Deny {
                    deny_first(marks, &barrier.subject);
                }
                continue;
            }
            if barrier.wall == Wall::Hook
                && near
                    .iter()
                    .any(|after| after.settings.hook_events.contains(&barrier.subject.tool))
            {
                continue;
            }
            let replaced = now.any(|other| {
                other.wall == barrier.wall
                    && other.subject.tool == barrier.subject.tool
                    && !was_there(barrier, other)
            });
            let (wall, subject) = (barrier.wall, barrier.subject.clone());
            let fact = Fact::WallGone { who: place.who, wall, subject, replaced };
            let mark = Mark { fact, seed: 0, range: Some(barrier.range.clone()), was: None };
            marks.push((index, Side::Before, mark));
        }
    }
    true
}

fn deny_first(marks: &mut [(usize, Side, Mark)], subject: &Rule) {
    for (_, _, mark) in marks.iter_mut().filter(|(_, _, mark)| mark.was.is_none()) {
        if let Fact::Permit { rule, denied, .. } = &mut mark.fact
            && rule == subject
        {
            *denied = true;
        }
    }
}
