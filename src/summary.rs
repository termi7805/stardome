use std::collections::HashMap;

use serde_json::{Value, json};

use crate::clean;
use crate::content::{RepoPath, Side};
use crate::earlier::Compared;
use crate::findings::Notice;
use crate::module::{Failure, Severity};
use crate::outcome::{Outcome, Pending, Verdict};
use crate::texts::Lang;

pub const FORMAT: u32 = 1;
const MOST_FINDINGS: usize = 100;
const LEAST_PLACES: usize = 20;
const MOST_PLACES: usize = 2000;
const MOST_NOTES: usize = 20;
const LONGEST: usize = 1000;
const SHORT: usize = 12;

struct Group<'a> {
    text: String,
    fix: String,
    notices: Vec<&'a Notice>,
}

pub fn render(outcome: &Outcome, compared: Option<&Compared>, lang: Lang) -> String {
    let mut groups: Vec<Group> = Vec::new();
    let mut known = HashMap::new();
    for notice in outcome.relevant() {
        let finding = &notice.finding;
        let (text, fix) = (short(&finding.explanation), short(&finding.fix));
        let key =
            (finding.rule.as_str(), finding.severity, notice.blocks(), text.clone(), fix.clone());
        let at = *known.entry(key).or_insert_with(|| {
            groups.push(Group { text, fix, notices: Vec::new() });
            groups.len() - 1
        });
        groups[at].notices.push(notice);
    }
    groups.sort_by_key(|group| {
        let first = group.notices[0];
        std::cmp::Reverse((first.blocks(), first.finding.severity))
    });
    let sure = groups.iter().take(MOST_FINDINGS).map(|group| group.notices.len().min(LEAST_PLACES));
    let mut left = MOST_PLACES - sure.sum::<usize>();
    let listed = groups.iter().take(MOST_FINDINGS).map(|group| {
        let more = group.notices.len().saturating_sub(LEAST_PLACES).min(left);
        left -= more;
        finding(group, LEAST_PLACES + more, compared, lang)
    });
    let findings: Vec<_> = listed.collect();
    let notes: Vec<_> = lang.missing(outcome).iter().map(|note| short(note)).collect();
    let settings = lang.default_remarks(&outcome.config);
    let remarks = outcome.modules.iter().flat_map(|module| &module.remarks);
    let remarks = remarks.chain(&settings).chain(&outcome.remarks);
    let pending = outcome.modules.iter().filter_map(|module| {
        module.pending.as_ref().map(|pending| pending_of(&module.name, pending, lang))
    });
    let verdict = outcome.verdict();
    let waits = |failure: &&Failure| matches!(failure, Failure::Held(refusal) if refusal.waits);
    let approvals = outcome.modules.iter().filter(|one| one.failures.iter().any(|one| waits(&one)));
    let mut summary = json!({
        "format": FORMAT,
        "version": env!("CARGO_PKG_VERSION"),
        "verdict": name(verdict),
        "complete": outcome.is_complete(),
        "base": outcome.base.as_ref().map(|base| &base.commit),
        "title": lang.result(outcome),
        "findings": findings,
        "moreFindings": groups.len().saturating_sub(MOST_FINDINGS),
        "notes": notes.iter().take(MOST_NOTES).collect::<Vec<_>>(),
        "approvals": approvals.map(|one| &one.name).collect::<Vec<_>>(),
        "pending": pending.collect::<Vec<_>>(),
        "remarks": remarks.map(|one| short(one)).collect::<Vec<_>>(),
        "moreNotes": notes.len().saturating_sub(MOST_NOTES),
    });
    if let Some(compared) = compared {
        summary["earlier"] = compared.told(lang);
    }
    format!("{summary}\n")
}

pub fn pending_of(module: &str, Pending { kinds, need }: &Pending, lang: Lang) -> Value {
    json!({
        "module": short(module),
        "title": lang.module_told(module).map(|[title, _]| title),
        "text": short(&need.text),
        "kinds": kinds,
        "size": need.size,
        "from": need.from,
    })
}

pub fn name(verdict: Verdict) -> &'static str {
    match verdict {
        Verdict::Clean => "clean",
        Verdict::Warnings => "warnings",
        Verdict::Blocking => "blocking",
        Verdict::Incomplete => "incomplete",
    }
}

pub fn id_of(notice: &Notice) -> &str {
    &notice.fingerprint[..SHORT]
}

pub fn shown(path: &RepoPath) -> String {
    short(&path.shown())
}

pub fn severity(severity: Severity) -> &'static str {
    match severity {
        Severity::High => "high",
        Severity::Medium => "medium",
        Severity::Low => "low",
    }
}

fn finding(
    Group { text, fix, notices }: &Group,
    most: usize,
    compared: Option<&Compared>,
    lang: Lang,
) -> Value {
    let first = notices[0];
    let place = |notice: &&Notice| {
        let location = &notice.finding.location;
        let mut told = json!({
            "id": id_of(notice),
            "path": shown(&location.path),
            "line": notice.place.map(|place| place.start.0),
            "column": notice.place.map(|place| place.start.1),
            "endLine": notice.place.map(|place| place.end.0),
            "endColumn": notice.place.map(|place| place.end.1),
            "removed": location.side == Side::Before,
        });
        if let Some(compared) = compared {
            told["earlier"] = compared.knows(notice).into();
        }
        told
    };
    json!({
        "rule": short(&first.finding.rule),
        "name": lang.short_name(&first.finding.rule),
        "severity": severity(first.finding.severity),
        "blocks": first.blocks(),
        "text": text,
        "fix": sentence(fix),
        "places": notices.iter().take(most).map(place).collect::<Vec<_>>(),
        "morePlaces": notices.len().saturating_sub(most),
    })
}

fn sentence(text: &str) -> String {
    let mut letters = text.chars();
    letters.next().map_or_else(String::new, |first| first.to_uppercase().chain(letters).collect())
}

pub fn short(text: &str) -> String {
    let text = clean::text(text);
    match text.char_indices().nth(LONGEST) {
        Some((end, _)) => format!("{}…", &text[..end]),
        None => text,
    }
}
