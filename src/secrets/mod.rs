mod engine;
mod fallback;
mod harmless;
mod private;
mod shapes;
mod worth;

use std::collections::HashSet;
use std::time::Instant;

use crate::content::{Change, Side, Version};
use crate::findings::digest;
use crate::module::{Finding, Location, Module, Report, Severity};
use crate::texts::Lang;
pub use worth::Worth;

pub const NAME: &str = "stardome:secrets";
const MOST_FINDINGS: usize = 1000;
const NEARBY: usize = 20;
const KEPT_NAMES: [&str; 3] = [".coveralls.yml", "nuget.config", "nx.json"];
const SKIPPED_KINDS: [&str; 13] = [
    "bmp", "gif", "jpg", "jpeg", "png", "svg", "tif", "tiff", "eot", "otf", "ttf", "woff", "woff2",
];
const ARCHIVES: [&[u8]; 6] = [
    b"PK\x03\x04",
    b"\x1f\x8b",
    b"BZh",
    b"\xfd7zXZ\x00",
    b"7z\xbc\xaf\x27\x1c",
    b"\x28\xb5\x2f\xfd",
];

const RULES: [&str; 2] = ["stardome:secrets/hardcoded-secret", "stardome:secrets/possible-secret"];

pub struct Secrets {
    lang: Lang,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Slow,
    Failed,
    TooMany,
    WideText,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Hit {
    severity: std::cmp::Reverse<Severity>,
    lines: Option<[usize; 4]>,
    kind: String,
    sure: bool,
    decoded: bool,
    worth: Worth,
    value: Vec<u8>,
    same: String,
}

impl Hit {
    fn with(self, value: &[u8]) -> Self {
        Self { value: value.to_vec(), same: digest(&[value]), ..self }
    }
}

impl Secrets {
    pub fn new(lang: Lang) -> Self {
        Self { lang }
    }

    fn finding(&self, version: &Version, hit: Hit) -> Finding {
        let rule = if hit.sure { RULES[0] } else { RULES[1] };
        let (explanation, fix) = self.lang.secret(&hit.kind, hit.sure, hit.decoded, hit.worth);
        Finding {
            rule: rule.to_string(),
            severity: hit.severity.0,
            location: Location {
                path: version.path.clone(),
                side: Side::After,
                range: hit.lines.and_then(|[line, column, last_line, last_column]| {
                    let (first, last) = (version.line_range(line)?, version.line_range(last_line)?);
                    let start = (first.start + column.saturating_sub(1)).min(first.end);
                    let end = (last.start + last_column).min(last.end);
                    Some(if start < end { start..end } else { first })
                }),
            },
            explanation,
            fix: fix.to_string(),
            shown: None,
            was: None,
            same: (!hit.same.is_empty()).then_some(hit.same),
            context: None,
            detail: format!("{} {}", hit.kind, hit.decoded),
        }
    }
}

impl Module for Secrets {
    fn name(&self) -> &str {
        NAME
    }

    fn rules(&self) -> &'static [&'static str] {
        &RULES
    }

    fn prefers_together(&self) -> bool {
        true
    }

    fn review(&self, change: &Change, deadline: Instant) -> Result<Report, String> {
        let mut reports = self.review_together(&[change], deadline)?;
        Ok(reports.pop().unwrap_or_default())
    }

    fn review_together(
        &self,
        changes: &[&Change],
        deadline: Instant,
    ) -> Result<Vec<Report>, String> {
        let mut reports: Vec<_> = changes.iter().map(|_| Report::default()).collect();
        let (mut versions, mut owners) = (Vec::new(), Vec::new());
        for (owner, change) in changes.iter().enumerate() {
            let report = &mut reports[owner];
            for version in change.files.iter().filter_map(|file| file.after.as_ref()) {
                let bytes = version.bytes();
                if bytes.starts_with(b"\xff\xfe") || bytes.starts_with(b"\xfe\xff") {
                    let reason = self.lang.secrets_problem(Problem::WideText).to_string();
                    report.unreviewed.push((version.path.clone(), reason));
                } else if ARCHIVES.iter().any(|start| bytes.starts_with(start)) {
                    report.outside.push(version.path.clone());
                }
                if !bytes.is_empty() {
                    versions.push(version.clone());
                    owners.push(owner);
                }
            }
        }
        if versions.is_empty() {
            return Ok(reports);
        }
        let mut places = Vec::new();
        for index in 0..versions.len() {
            if let Some((rewritten, lines)) = fallback::rewritten(&versions[index]) {
                versions.push(rewritten);
                places.push((index, lines));
            }
        }
        let mut found = engine::scan(&versions, deadline)
            .map_err(|problem| self.lang.secrets_problem(problem).to_string())?;
        let more = found.split_off(versions.len() - places.len());
        for ((index, lines), hits) in places.iter().zip(more) {
            add_fallbacks(&mut found[*index], lines, hits);
        }
        for ((owner, version), mut hits) in owners.into_iter().zip(&versions).zip(found) {
            let report = &mut reports[owner];
            hits.retain(|hit| hit.decoded || hit.kind != private::KIND);
            hits.retain(|hit| !is_harmless(hit, version));
            add_unseen(&mut hits, private::find(version));
            add_unseen(&mut hits, shapes::find(version));
            hits.retain(|hit| !is_harmless(hit, version));
            hits.iter_mut().for_each(|hit| grade(hit, version));
            hits.sort();
            if hits.len() > MOST_FINDINGS {
                let reason = self.lang.secrets_problem(Problem::TooMany).to_string();
                report.unreviewed.push((version.path.clone(), reason));
                hits.truncate(MOST_FINDINGS);
            }
            report.findings.extend(hits.into_iter().map(|hit| self.finding(version, hit)));
        }
        Ok(reports)
    }
}

fn add_fallbacks(known: &mut Vec<Hit>, places: &[fallback::Lines], mut more: Vec<Hit>) {
    for hit in &mut more {
        hit.lines = hit.lines.and_then(|[line, ..]| places.get(line.checked_sub(1)?).copied());
    }
    add_unseen(known, more);
}

fn is_harmless(hit: &Hit, version: &Version) -> bool {
    if hit.kind == private::KIND {
        return !private::has_key(&hit.value);
    }
    let of_lock = || hit.lines.is_some_and(|at| harmless::is_of_lock(version, at, &hit.value));
    let known = hit.sure || hit.decoded;
    (!known && of_lock())
        || (!hit.sure || hit.kind == "curl-auth-user")
            && harmless::is_reference(&hit.kind, &hit.value)
}

fn grade(hit: &mut Hit, version: &Version) {
    if hit.sure && hit.severity.0 == Severity::High && worth::is_example(version, hit) {
        (hit.worth, hit.severity.0) = (Worth::Example, Severity::Medium);
        return;
    }
    let guessed = hit.kind.starts_with("generic-") || shapes::NAMED.contains(&&hit.kind[..]);
    if hit.sure || hit.decoded || hit.severity.0 != Severity::Medium || !guessed {
        return;
    }
    let Some(lines) = hit.lines else { return };
    hit.worth = worth::worth(version, lines);
    hit.severity.0 = match hit.worth {
        Worth::Random => Severity::High,
        Worth::Unknown => Severity::Medium,
        Worth::Example => Severity::Low,
    };
}

fn add_unseen(known: &mut Vec<Hit>, mut more: Vec<Hit>) {
    more.sort();
    let mut told = HashSet::new();
    let mut direct: Vec<_> = known.iter().filter_map(|hit| hit.lines).collect();
    direct.sort_unstable();
    more.retain(|hit| {
        let Some([line, start, _, end]) = hit.lines else { return true };
        let near = direct.partition_point(|direct| (direct[0], direct[1]) <= (line, end));
        let seen = direct[..near]
            .iter()
            .rev()
            .take(NEARBY)
            .any(|direct| (direct[2], direct[3]) >= (line, start));
        !seen && told.insert([line, start])
    });
    known.append(&mut more);
}

fn neutral_name(path: &[u8]) -> String {
    let path = String::from_utf8_lossy(path).to_lowercase();
    let name = path.rsplit('/').next().unwrap_or_default();
    if KEPT_NAMES.contains(&name) {
        return name.to_string();
    }
    let kind = name.rsplit_once('.').map_or("", |(_, kind)| kind);
    let plain = !kind.is_empty() && kind.bytes().all(|byte| byte.is_ascii_alphanumeric());
    match plain && !SKIPPED_KINDS.contains(&kind) {
        true => format!("file.{kind}"),
        false => "file".to_string(),
    }
}

fn hit(kind: &str, sure: bool, decoded: bool, lines: Option<[usize; 4]>) -> Hit {
    let kind = kind.split('.').next().unwrap_or(kind).to_string();
    let severity = std::cmp::Reverse(match (kind.ends_with("-id"), sure) {
        (true, _) => Severity::Low,
        (false, true) => Severity::High,
        (false, false) => Severity::Medium,
    });
    let (value, same) = (Vec::new(), String::new());
    Hit { severity, lines, kind, sure, decoded, worth: Worth::Unknown, value, same }
}

#[cfg(test)]
mod tests;
