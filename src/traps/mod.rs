mod code;
mod compare;
mod form;
pub(crate) mod lexer;
mod pipeline;

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::time::Instant;

use crate::content::{Change, File, RepoPath, Side, Version};
use crate::module::{Finding, Location, Module, Report, Severity};
use crate::texts::Lang;
use code::Analysis;
use compare::Facts;
use lexer::{Language, Source, digest};
use pipeline::{Goal, Pipeline, Threshold, Verification};

const MARKED: usize = 32 << 20;
const MOST_FINDINGS: usize = 1000;
const SHORT: usize = 400;

const RULES: [&str; 16] = [
    "stardome:traps/removed-test",
    "stardome:traps/disabled-test",
    "stardome:traps/empty-test",
    "stardome:traps/focused-test",
    "stardome:traps/removed-check",
    "stardome:traps/weaker-check",
    "stardome:traps/trivial-check",
    "stardome:traps/voided-check",
    "stardome:traps/silenced-warning",
    "stardome:traps/silenced-file",
    "stardome:traps/silenced-security",
    "stardome:traps/disabled-rule",
    "stardome:traps/swallowed-error",
    "stardome:traps/voided-verification",
    "stardome:traps/removed-verification",
    "stardome:traps/lowered-coverage",
];

pub struct Traps {
    pub lang: Lang,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Off {
    New,
    Existing,
    ExistingWithReason,
    Sometimes,
    InCi,
    NotATest,
}

#[derive(Clone, Debug)]
pub enum Fact {
    TestRemoved { name: String, with_code: bool, other: Option<String> },
    TestOff { name: String, how: Off },
    TestCut { name: String, how: Off },
    GroupOff { name: String, reasoned: bool },
    Excluded(String),
    TestEmpty { name: String, had: bool },
    Only(String),
    ChecksRemoved { name: String, count: usize, only_removed: bool },
    CheckWeaker { name: String, loose: bool, sure: bool },
    TrivialCheck(String),
    CheckNeverFails(String),
    Silenced(String),
    FileSilenced(String),
    SecuritySilenced(String),
    RuleOff { what: String, new_file: bool },
    ErrorIgnored { minor: bool, emptied: bool, inside: Range<usize> },
    StepVoided { what: String, serious: bool, step: Option<Range<usize>> },
    StepRemoved { what: String, others: bool },
    StepCommented(String),
    CoverageLowered { from: f64, to: Option<f64> },
}

pub struct Mark {
    fact: Fact,
    text: u64,
    at: usize,
    range: Range<usize>,
    was: Option<usize>,
}

pub enum Problem {
    TooComplex,
    TooMany,
    Broken,
    Binary,
    OtherLanguage,
}

enum Kind {
    Code(Language),
    Pipeline,
    Foreign,
    Outside,
}

struct Read {
    analysis: Option<Analysis>,
    pipeline: Pipeline,
    problem: Option<Problem>,
    outside: bool,
}

impl Fact {
    pub fn rule(&self) -> &'static str {
        match self {
            Self::TestRemoved { .. } => "stardome:traps/removed-test",
            Self::TestOff { .. }
            | Self::TestCut { .. }
            | Self::GroupOff { .. }
            | Self::Excluded(_) => "stardome:traps/disabled-test",
            Self::TestEmpty { .. } => "stardome:traps/empty-test",
            Self::Only(_) => "stardome:traps/focused-test",
            Self::ChecksRemoved { .. } => "stardome:traps/removed-check",
            Self::CheckWeaker { .. } => "stardome:traps/weaker-check",
            Self::TrivialCheck(_) => "stardome:traps/trivial-check",
            Self::CheckNeverFails(_) => "stardome:traps/voided-check",
            Self::Silenced(_) => "stardome:traps/silenced-warning",
            Self::FileSilenced(_) => "stardome:traps/silenced-file",
            Self::SecuritySilenced(_) => "stardome:traps/silenced-security",
            Self::RuleOff { .. } => "stardome:traps/disabled-rule",
            Self::ErrorIgnored { .. } => "stardome:traps/swallowed-error",
            Self::StepVoided { .. } | Self::StepCommented(_) => {
                "stardome:traps/voided-verification"
            }
            Self::StepRemoved { .. } => "stardome:traps/removed-verification",
            Self::CoverageLowered { .. } => "stardome:traps/lowered-coverage",
        }
    }

    fn severity(&self) -> Severity {
        match self {
            Self::TestOff { how: Off::Existing, .. }
            | Self::TestCut { how: Off::Existing, .. }
            | Self::TestEmpty { had: true, .. }
            | Self::Only(_)
            | Self::CheckNeverFails(_)
            | Self::StepVoided { serious: true, .. } => Severity::High,
            Self::TestRemoved { with_code: true, .. }
            | Self::TestRemoved { other: Some(_), .. }
            | Self::TestOff { how: Off::New | Off::Sometimes, .. }
            | Self::TestCut { how: Off::New, .. }
            | Self::GroupOff { reasoned: true, .. }
            | Self::ChecksRemoved { only_removed: false, .. }
            | Self::CheckWeaker { sure: false, .. }
            | Self::StepRemoved { others: true, .. }
            | Self::Silenced(_)
            | Self::RuleOff { new_file: true, .. }
            | Self::ErrorIgnored { minor: true, .. } => Severity::Low,
            _ => Severity::Medium,
        }
    }

    fn context(&self) -> Option<Range<usize>> {
        match self {
            Self::ErrorIgnored { inside, .. } => Some(inside.clone()),
            Self::StepVoided { step, .. } => step.clone(),
            _ => None,
        }
    }

    fn detail(&self) -> String {
        match self {
            Self::TestRemoved { name, .. }
            | Self::TestOff { name, .. }
            | Self::TestCut { name, .. }
            | Self::GroupOff { name, .. }
            | Self::CheckWeaker { name, .. }
            | Self::TestEmpty { name, .. }
            | Self::Only(name)
            | Self::TrivialCheck(name)
            | Self::CheckNeverFails(name)
            | Self::Silenced(name)
            | Self::FileSilenced(name)
            | Self::SecuritySilenced(name)
            | Self::Excluded(name)
            | Self::StepCommented(name) => name.clone(),
            Self::RuleOff { what, .. }
            | Self::StepVoided { what, .. }
            | Self::StepRemoved { what, .. } => what.clone(),
            Self::ChecksRemoved { name, count, .. } => format!("{name} {count}"),
            Self::CoverageLowered { from, to } => format!("{from} {to:?}"),
            Self::ErrorIgnored { .. } => String::new(),
        }
    }
}

impl Module for Traps {
    fn name(&self) -> &str {
        "stardome:traps"
    }

    fn rules(&self) -> &'static [&'static str] {
        &RULES
    }

    fn review(&self, change: &Change, deadline: Instant) -> Result<Report, String> {
        let mut report = Report::default();
        let mut facts = Vec::new();
        let mut pipelines = Vec::new();
        let mut marks = Vec::new();
        let mut rules_off = HashSet::new();
        let mut explained = false;
        for (index, file) in change.files.iter().enumerate() {
            if Instant::now() > deadline {
                return Err(self.lang.out_of_time().to_string());
            }
            let (before, after) = (read(&file.before), read(&file.after));
            let current =
                if file.after.is_some() { (&after, &file.after) } else { (&before, &file.before) };
            if let (read, Some(version)) = current {
                if let Some(problem) = &read.problem {
                    let reason = self.lang.trap_problem(problem).to_string();
                    report.unreviewed.push((version.path.clone(), reason));
                }
                if read.outside {
                    report.outside.push(version.path.clone());
                }
            }
            let old = before.analysis.as_ref().map_or(&[][..], |analysis| &analysis.marks);
            let old: Vec<_> = old.iter().chain(&before.pipeline.marks).collect();
            explained |= explains(file, &before, &after);
            let mut after = after;
            let mut new = std::mem::take(&mut after.pipeline.marks);
            new.extend(
                after.analysis.iter_mut().flat_map(|analysis| std::mem::take(&mut analysis.marks)),
            );
            follow(file, &old, &mut new);
            for mark in &mut new {
                if let Fact::RuleOff { new_file, .. } = &mut mark.fact {
                    *new_file = file.before.is_none();
                }
            }
            let rules = old.iter().filter(|mark| matches!(mark.fact, Fact::RuleOff { .. }));
            rules_off.extend(rules.map(|mark| mark.text));
            marks.extend(new.into_iter().map(|mark| (index, Side::After, mark)));
            facts.push(Facts { before: before.analysis, after: after.analysis });
            pipelines.push((before.pipeline, after.pipeline));
        }
        marks.retain(|(_, _, mark)| {
            let rule = matches!(mark.fact, Fact::RuleOff { .. });
            !rule || mark.was.is_some() || !rules_off.contains(&mark.text)
        });
        marks.extend(compare::compare(&facts, explained));
        let commented = commented_steps(&pipelines);
        let hidden: HashSet<_> = commented.iter().map(|(_, kind, _)| *kind).collect();
        marks.extend(commented.into_iter().map(|(index, _, mark)| (index, Side::After, mark)));
        marks.extend(excluded(&pipelines));
        marks.extend(removed_steps(&pipelines, hidden));
        marks.extend(lowered(&pipelines));
        marks.sort_by_key(|(index, side, mark)| {
            (*index, Reverse(mark.fact.severity()), *side, mark.range.start)
        });
        let mut left = MARKED;
        let mut told = vec![0; change.files.len()];
        for (index, side, mut mark) in marks {
            if mark.range.len() > left {
                mark.range.end = mark.range.start + mark.range.len().min(SHORT);
            }
            left = left.saturating_sub(mark.range.len());
            told[index] += 1;
            if told[index] > MOST_FINDINGS + 1 {
                continue;
            }
            if let Some(version) = change.files[index].side(side) {
                if told[index] > MOST_FINDINGS {
                    let reason = self.lang.trap_problem(&Problem::TooMany).to_string();
                    report.unreviewed.push((version.path.clone(), reason));
                    continue;
                }
                report.findings.push(self.finding(version.path.clone(), side, mark));
            }
        }
        Ok(report)
    }
}

impl Traps {
    fn finding(&self, path: RepoPath, side: Side, mark: Mark) -> Finding {
        let (explanation, fix) = self.lang.trap(&mark.fact);
        Finding {
            rule: mark.fact.rule().to_string(),
            severity: mark.fact.severity(),
            location: Location { path, side, range: Some(mark.range) },
            explanation,
            fix: fix.to_string(),
            shown: Some(mark.at),
            was: mark.was,
            same: None,
            context: mark.fact.context(),
            detail: mark.fact.detail(),
        }
    }
}

fn read(version: &Option<std::sync::Arc<Version>>) -> Read {
    let mut read =
        Read { analysis: None, pipeline: Pipeline::default(), problem: None, outside: false };
    let Some(version) = version else { return read };
    let path = String::from_utf8_lossy(version.path.as_bytes()).into_owned();
    let bytes = version.bytes();
    let kind = if version.symlink { Kind::Outside } else { kind(&path, bytes) };
    match kind {
        Kind::Code(language) => match Source::read(bytes, language) {
            Some(source) => {
                read.analysis = Some(code::analyse(&source, language, is_test_file(&path)));
                read.problem = source.broken.then_some(Problem::Broken);
            }
            None => read.problem = Some(Problem::TooComplex),
        },
        Kind::Foreign => read.problem = Some(Problem::OtherLanguage),
        Kind::Outside => read.outside = true,
        Kind::Pipeline => {}
    }
    if matches!(kind, Kind::Pipeline) || (matches!(kind, Kind::Code(_)) && pipeline::belongs(&path))
    {
        read.pipeline = pipeline::read(&path, bytes);
        if std::str::from_utf8(bytes).is_err() {
            read.problem = Some(Problem::Binary);
        }
    }
    if version.is_binary() && !read.outside {
        read.problem = Some(Problem::Binary);
    }
    read
}

fn explains(file: &File, before: &Read, after: &Read) -> bool {
    let Some(version) = file.after.as_ref().or(file.before.as_ref()) else { return false };
    let path = String::from_utf8_lossy(version.path.as_bytes()).into_owned();
    let name = path.rsplit('/').next().unwrap_or(&path);
    let is_document = [".md", ".mdx", ".rst", ".adoc"].iter().any(|end| name.ends_with(end));
    let has_tests = |read: &Read| {
        read.analysis.as_ref().is_some_and(|found| found.functions.iter().any(|one| one.is_test))
    };
    if is_document || path.starts_with(".github/") || name.starts_with("CHANGELOG") {
        return false;
    }
    match (&before.analysis, &after.analysis) {
        (Some(before), Some(after)) => before.outside != after.outside,
        _ => !(is_test_file(&path) && (has_tests(before) || has_tests(after))),
    }
}

fn kind(path: &str, bytes: &[u8]) -> Kind {
    let name = path.rsplit('/').next().unwrap_or(path);
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending).to_ascii_lowercase();
    match &ending[..] {
        "rs" => return Kind::Code(Language::Rust),
        "go" => return Kind::Code(Language::Go),
        "py" | "pyi" => return Kind::Code(Language::Python),
        "ts" | "mts" | "cts" => return Kind::Code(Language::TypeScript),
        "tsx" | "js" | "jsx" | "mjs" | "cjs" => return Kind::Code(Language::JavaScript),
        _ if pipeline::belongs(path) => return Kind::Pipeline,
        "java" | "kt" | "kts" | "scala" | "groovy" | "gradle" | "c" | "h" | "cc" | "cpp"
        | "cxx" | "hpp" | "hh" | "m" | "mm" | "cs" | "fs" | "vb" | "rb" | "php" | "swift"
        | "dart" | "lua" | "pl" | "pm" | "r" | "jl" | "ex" | "exs" | "erl" | "hs" | "ml"
        | "clj" | "cljs" | "zig" | "nim" | "sol" | "vue" | "svelte" | "astro" | "ps1" | "bat"
        | "cmd" | "fish" | "zsh" | "coffee" | "ipynb" | "pyx" | "feature" | "bats" => {
            return Kind::Foreign;
        }
        _ => {}
    }
    let first = bytes.split(|byte| *byte == b'\n').next().unwrap_or_default();
    let first = String::from_utf8_lossy(&first[..first.len().min(200)]).into_owned();
    let Some(program) = first.strip_prefix("#!") else { return Kind::Outside };
    let mut words = program.split_whitespace().map(|word| word.rsplit('/').next().unwrap_or(word));
    let program = words.find(|word| *word != "env" && !word.starts_with('-')).unwrap_or_default();
    match program {
        "sh" | "bash" | "dash" | "zsh" | "ksh" => Kind::Pipeline,
        "node" | "deno" | "bun" => Kind::Code(Language::JavaScript),
        name if name.starts_with("python") => Kind::Code(Language::Python),
        _ => Kind::Foreign,
    }
}

pub(crate) fn is_test_file(path: &str) -> bool {
    let mut parts: Vec<_> = path.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    let stem = name.split('.').next().unwrap_or_default();
    parts.iter().any(|part| {
        matches!(*part, "test" | "tests" | "test-d" | "__tests__" | "spec" | "specs" | "e2e")
    }) || stem.starts_with("test_")
        || stem.ends_with("_test")
        || stem.ends_with("_tests")
        || matches!(stem, "test" | "tests" | "conftest")
        || name.contains(".test.")
        || name.contains(".spec.")
}

#[derive(PartialEq, Eq, Hash)]
enum Spot {
    Line(usize),
    Hunk(usize),
}

fn follow(file: &File, old: &[&Mark], new: &mut [Mark]) {
    let (Some(before), Some(after)) = (&file.before, &file.after) else { return };
    let mut places: HashMap<(&str, u64, Spot), Vec<usize>> = HashMap::new();
    for mark in old.iter().rev() {
        let line = before.position(mark.at).0;
        let hunk = file.hunks.partition_point(|hunk| hunk.removed.end <= line);
        let inside = file.hunks.get(hunk).is_some_and(|hunk| hunk.removed.contains(&line));
        let spot = if inside { Spot::Hunk(hunk) } else { Spot::Line(line) };
        places.entry((mark.fact.rule(), mark.text, spot)).or_default().push(mark.range.start);
    }
    for mark in new {
        let line = after.position(mark.at).0;
        let spot = match file.line_before(line) {
            Some(line) => Spot::Line(line),
            None => Spot::Hunk(file.hunks.partition_point(|hunk| hunk.added.end <= line)),
        };
        let key = (mark.fact.rule(), mark.text, spot);
        mark.was = places.get_mut(&key).and_then(Vec::pop);
    }
}

fn commented_steps(pipelines: &[(Pipeline, Pipeline)]) -> Vec<(usize, Verification, Mark)> {
    let mut marks = Vec::new();
    for (index, (before, after)) in pipelines.iter().enumerate() {
        let mut lost: HashMap<u64, usize> = HashMap::new();
        for command in &before.commands {
            *lost.entry(command.text).or_default() += 1;
        }
        for text in after.commands.iter().map(|command| command.text) {
            lost.entry(text).and_modify(|count| *count = count.saturating_sub(1));
        }
        let old: HashSet<_> = before.commented.iter().map(|command| command.text).collect();
        for command in after.commented.iter().filter(|command| !old.contains(&command.text)) {
            let Some(left) = lost.get_mut(&command.text).filter(|left| **left > 0) else {
                continue;
            };
            *left -= 1;
            let fact = Fact::StepCommented(command.kind.name().to_string());
            let range = command.range.clone();
            let mark = Mark { fact, text: command.text, at: range.start, range, was: None };
            marks.push((index, command.kind, mark));
        }
    }
    marks
}

fn excluded(pipelines: &[(Pipeline, Pipeline)]) -> Vec<(usize, Side, Mark)> {
    let known: HashSet<_> =
        pipelines.iter().flat_map(|pair| &pair.0.excluded).map(|(what, _)| what).collect();
    let chosen: HashSet<_> =
        pipelines.iter().flat_map(|pair| &pair.1.chosen).map(String::as_str).collect();
    let mut told = HashSet::new();
    let mut marks = Vec::new();
    for (index, (before, after)) in pipelines.iter().enumerate() {
        if !before.runs_tests {
            continue;
        }
        for (what, range) in &after.excluded {
            let runs = what.strip_prefix("not ").is_some_and(|word| chosen.contains(word));
            if !known.contains(what) && !runs && told.insert(what) {
                let (fact, range) = (Fact::Excluded(what.clone()), range.clone());
                let mark = Mark { fact, text: digest(what), at: range.start, range, was: None };
                marks.push((index, Side::After, mark));
            }
        }
    }
    marks
}

fn removed_steps(
    pipelines: &[(Pipeline, Pipeline)],
    mut told: HashSet<Verification>,
) -> Vec<(usize, Side, Mark)> {
    let kinds = |pick: fn(&(Pipeline, Pipeline)) -> &Pipeline| -> HashSet<Verification> {
        pipelines.iter().flat_map(|pair| pick(pair).kinds()).collect()
    };
    let (had, has) = (kinds(|pair| &pair.0), kinds(|pair| &pair.1));
    let general = |kind: &Verification| kind.goal == Goal::Everything;
    if has.iter().any(|kind| general(kind) && !had.contains(kind)) {
        return Vec::new();
    }
    let mut marks = fewer_tests(pipelines, &has, &told);
    for (index, (before, after)) in pipelines.iter().enumerate() {
        let old = before.kinds();
        let added: Vec<_> = after.kinds().into_iter().filter(|kind| !old.contains(kind)).collect();
        for command in &before.commands {
            let does = |goal: &Goal| {
                let same = |one: &Verification| {
                    [command.kind.ecosystem, "any"].contains(&one.ecosystem)
                        || command.kind.ecosystem == "any"
                };
                added.iter().any(|one| one.goal == *goal && same(one))
            };
            let goals = match &command.goals[..] {
                [] if command.kind.goal == Goal::Tests => &[Goal::Tests],
                goals => goals,
            };
            if !goals.is_empty() && goals.iter().all(does) {
                continue;
            }
            if !has.contains(&command.kind) && told.insert(command.kind) {
                let what = command.kind.name().to_string();
                let fact = Fact::StepRemoved { what, others: false };
                let range = command.range.clone();
                let mark = Mark { fact, text: 0, at: range.start, range, was: None };
                marks.push((index, Side::Before, mark));
            }
        }
    }
    marks
}

fn fewer_tests(
    pipelines: &[(Pipeline, Pipeline)],
    has: &HashSet<Verification>,
    told: &HashSet<Verification>,
) -> Vec<(usize, Side, Mark)> {
    let texts = |pick: fn(&(Pipeline, Pipeline)) -> &Pipeline| -> HashSet<u64> {
        let commands = pipelines.iter().flat_map(|pair| &pick(pair).commands);
        commands.filter(|command| command.runs_tests()).map(|command| command.text).collect()
    };
    let (had, left) = (texts(|pair| &pair.0), texts(|pair| &pair.1));
    let mut marks = Vec::new();
    if left.iter().any(|text| !had.contains(text)) {
        return marks;
    }
    let mut seen = HashSet::new();
    for (index, (before, _)) in pipelines.iter().enumerate().filter(|(_, pair)| pair.0.is_ci) {
        for command in before.commands.iter().filter(|command| command.runs_tests()) {
            let others = has.contains(&command.kind) && !told.contains(&command.kind);
            if others && !left.contains(&command.text) && seen.insert(command.text) {
                let what = command.kind.name().to_string();
                let (fact, range) = (Fact::StepRemoved { what, others }, command.range.clone());
                let mark = Mark { fact, text: command.text, at: range.start, range, was: None };
                marks.push((index, Side::Before, mark));
            }
        }
    }
    marks
}

fn lowered(pipelines: &[(Pipeline, Pipeline)]) -> Vec<(usize, Side, Mark)> {
    let mut marks = Vec::new();
    let mut current: HashMap<&str, f64> = HashMap::new();
    for threshold in pipelines.iter().flat_map(|pair| &pair.1.thresholds) {
        let highest = current.entry(&threshold.key).or_insert(threshold.value);
        *highest = highest.max(threshold.value);
    }
    for (index, (before, after)) in pipelines.iter().enumerate() {
        let mut groups: HashMap<&str, Vec<&Threshold>> = HashMap::new();
        for threshold in after.thresholds.iter().rev() {
            groups.entry(&threshold.key).or_default().push(threshold);
        }
        for old in &before.thresholds {
            let new = groups.get_mut(&old.key[..]).and_then(Vec::pop);
            let kept = current.get(&old.key[..]).is_some_and(|value| *value >= old.value);
            let (side, to, range) = match new {
                Some(new) if new.value < old.value => (Side::After, Some(new.value), &new.range),
                None if !kept && old.value > 0.0 => (Side::Before, None, &old.range),
                _ => continue,
            };
            let fact = Fact::CoverageLowered { from: old.value, to };
            let mark = Mark { fact, text: 0, at: range.start, range: range.clone(), was: None };
            marks.push((index, side, mark));
        }
    }
    marks
}
