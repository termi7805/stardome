use std::collections::{BTreeSet, HashMap};
use std::ops::Range;

use super::yaml::Entry;
use super::{Fact, Found};
use crate::content::Side;
use crate::weakened::{Mark, Pattern, quote};

static INJECTED: Pattern = Pattern::new(
    r"\$\{\{[^}\n]{0,200}\bgithub\.(head_ref\b|event\.(issue|pull_request|comment|review|review_comment|discussion|head_commit|commits|workflow_run|pages)\b[\w.\[\]*]{0,80}\.(title|body|message|ref|label|head_branch|display_title|email)\b)[^}\n]{0,200}\}\}",
);
static HEAD: Pattern = Pattern::new(
    r"\bgithub\.(head_ref\b|event\.(pull_request\.head\.|workflow_run\.head_|number\b|issue\.number\b|pull_request\.number\b))",
);
static FETCHED: Pattern = Pattern::new(r"\bgh\s+pr\s+checkout\b|\brefs/pull/\$");
const TRUSTED: [&str; 2] = ["pull_request_target", "workflow_run"];
const OUTSIDERS: [&str; 7] = [
    "issues",
    "issue_comment",
    "pull_request_target",
    "pull_request_review_comment",
    "discussion",
    "discussion_comment",
    "workflow_run",
];

struct Grant {
    job: Option<String>,
    scope: String,
    level: String,
    range: Range<usize>,
}

#[derive(Default)]
pub struct Workflow {
    triggers: Vec<(String, Range<usize>)>,
    grants: Vec<Grant>,
    top: Option<Range<usize>>,
    jobs: BTreeSet<String>,
    limited: BTreeSet<String>,
    heads: Vec<Range<usize>>,
    exists: bool,
}

pub fn read(text: &str, entries: &[Entry], marks: &mut Vec<Mark<Fact>>) -> Workflow {
    let mut flow = Workflow { exists: true, ..Workflow::default() };
    for entry in entries {
        let names = entry.names();
        match names[..] {
            ["on" | "true"] => {
                let items = entry.items().map(|item| (item.to_string(), entry.range.clone()));
                flow.triggers.extend(items);
            }
            ["on", name] => flow.triggers.push((name.to_string(), entry.range.clone())),
            ["permissions"] => flow.top = Some(entry.range.clone()),
            ["jobs", job, ..] => {
                flow.jobs.insert(job.to_string());
                if let ["permissions"] = names[2..] {
                    flow.limited.insert(job.to_string());
                }
            }
            _ => {}
        }
        let grant = match names[..] {
            ["permissions"] => Some((None, "*")),
            ["permissions", scope] => Some((None, scope)),
            ["jobs", job, "permissions"] => Some((Some(job.to_string()), "*")),
            ["jobs", job, "permissions", scope] => Some((Some(job.to_string()), scope)),
            _ => None,
        };
        if let Some((job, scope)) = grant {
            let level = entry.plain().trim_end_matches("-all").to_string();
            if matches!(&level[..], "read" | "write" | "none") {
                let (scope, range) = (scope.to_string(), entry.range.clone());
                flow.grants.push(Grant { job, scope, level, range });
            }
        }
        let is_script = names.last().is_some_and(|name| matches!(*name, "run" | "script"));
        let whole = [entry.range.clone()];
        let places = if entry.lines.is_empty() { &whole[..] } else { &entry.lines };
        for place in places {
            let line = &text.as_bytes()[place.clone()];
            if is_script {
                let escaped = |found: &Range<usize>| {
                    names.last() == Some(&"script")
                        && memchr::memmem::find(&line[found.clone()], b"toJSON(").is_some()
                };
                for found in INJECTED.all(line).filter(|found| !escaped(found)) {
                    let what = quote(&line[found.clone()]);
                    let range = place.start + found.start..place.start + found.end;
                    let fact = Fact::Injected { what, serious: false };
                    marks.push(Mark::new(fact, "injected", &line[found], range));
                }
                if FETCHED.is_in(line) {
                    flow.heads.push(place.clone());
                }
            } else if names.ends_with(&["with", "ref"]) && HEAD.is_in(line) {
                flow.heads.push(place.clone());
            }
        }
    }
    let serious = flow.triggers.iter().any(|(name, _)| OUTSIDERS.contains(&&name[..]));
    for mark in marks {
        if let Fact::Injected { serious: is, .. } = &mut mark.fact {
            *is = serious;
        }
    }
    flow
}

pub fn compare(before: &Workflow, after: &Workflow) -> Vec<Found> {
    let mut found = Vec::new();
    if !after.exists {
        return found;
    }
    let mut told = BTreeSet::new();
    let known = !before.grants.is_empty() || before.top.is_some();
    for grant in after.grants.iter().filter(|grant| grant.level == "write") {
        let had = before
            .grants
            .iter()
            .any(|old| old.level == "write" && (old.scope == grant.scope || old.scope == "*"));
        let is_all = grant.scope == "*";
        if had || !(known || is_all) || !told.insert(&grant.scope) {
            continue;
        }
        let old = before.grants.iter().filter(|old| old.scope == grant.scope);
        let old = old.map(|old| old.level.clone()).next();
        let new_job = grant.job.as_ref().is_some_and(|job| !before.jobs.contains(job));
        let fact = Fact::Permission {
            scope: grant.scope.clone(),
            before: old,
            minor: new_job && !is_all,
            limited: known,
        };
        found.push(Found { side: Side::After, fact, range: grant.range.clone() });
    }
    if let (Some(top), None) = (&before.top, &after.top) {
        let wide = before
            .grants
            .iter()
            .any(|one| one.job.is_none() && one.scope == "*" && one.level == "write");
        if !wide && after.jobs.iter().any(|job| !after.limited.contains(job)) {
            let (side, range) = (Side::Before, top.clone());
            found.push(Found { side, fact: Fact::PermissionsGone, range });
        }
    }
    let trusted = |flow: &Workflow| -> Vec<(String, Range<usize>)> {
        let all = flow.triggers.iter().filter(|(name, _)| TRUSTED.contains(&&name[..]));
        all.cloned().collect()
    };
    let (old, new) = (trusted(before), trusted(after));
    let was_mixed = !old.is_empty() && !before.heads.is_empty();
    if let (Some((name, _)), Some(head), false) = (new.first(), after.heads.first(), was_mixed) {
        let fact = Fact::Trigger { name: name.clone(), runs: true };
        found.push(Found { side: Side::After, fact, range: head.clone() });
    } else if let Some((name, range)) = new
        .iter()
        .find(|(name, _)| name == "pull_request_target" && !old.iter().any(|(old, _)| old == name))
        && !was_mixed
    {
        let fact = Fact::Trigger { name: name.clone(), runs: false };
        found.push(Found { side: Side::After, fact, range: range.clone() });
    }
    found
}

pub struct Pin {
    pub name: String,
    pub fixed: bool,
    pub shown: String,
    pub range: Range<usize>,
}

pub fn action(value: &str, range: &Range<usize>) -> Option<Pin> {
    let (name, version) = value.trim_matches(['"', '\'']).split_once('@')?;
    if name.starts_with('.') || name.contains(char::is_whitespace) {
        return None;
    }
    let version = version.split_whitespace().next().unwrap_or_default();
    let fixed = version.len() >= 40 && version.bytes().all(|byte| byte.is_ascii_hexdigit());
    let short: String = version.chars().take(12).collect();
    let shown = quote(format!("{name}@{short}").as_bytes());
    Some(Pin { name: name.to_string(), fixed, shown, range: range.clone() })
}

pub fn image(value: &str, range: &Range<usize>) -> Option<Pin> {
    let value = value.trim_matches(['"', '\'']);
    let (name, digest) = match value.split_once("@sha256:") {
        Some((name, digest)) => (name, Some(digest)),
        None => (value, None),
    };
    let last = name.rsplit('/').next().unwrap_or(name);
    let bare = &name[..name.len() - last.len() + last.find(':').unwrap_or(last.len())];
    if bare.is_empty() || bare.contains(['$', '{', ' ']) || bare == "scratch" {
        return None;
    }
    let short = digest.map(|digest| digest.chars().take(8).collect::<String>());
    let short = short.map(|digest| format!("@sha256:{digest}…")).unwrap_or_default();
    let shown = quote(format!("{name}{short}").as_bytes());
    Some(Pin { name: bare.to_string(), fixed: digest.is_some(), shown, range: range.clone() })
}

pub fn loosened(before: &[Pin], after: &[Pin]) -> Vec<Found> {
    let count = |pins: &[Pin], fixed: bool| {
        let mut counts: HashMap<String, usize> = HashMap::new();
        for pin in pins.iter().filter(|pin| pin.fixed == fixed) {
            *counts.entry(pin.name.clone()).or_default() += 1;
        }
        counts
    };
    let (fixed_before, loose_before) = (count(before, true), count(before, false));
    let fixed_after = count(after, true);
    let mut found = Vec::new();
    let mut seen: HashMap<&str, usize> = HashMap::new();
    for pin in after.iter().filter(|pin| !pin.fixed) {
        let number = seen.entry(&pin.name).or_default();
        *number += 1;
        let get = |counts: &HashMap<String, usize>| counts.get(&pin.name).copied().unwrap_or(0);
        if *number > get(&loose_before) && get(&fixed_before) > get(&fixed_after) {
            let old = before.iter().find(|old| old.fixed && old.name == pin.name);
            let old = old.map(|old| old.shown.clone()).unwrap_or_default();
            let fact = Fact::Unpinned { before: old, now: pin.shown.clone() };
            found.push(Found { side: Side::After, fact, range: pin.range.clone() });
        }
    }
    found
}
