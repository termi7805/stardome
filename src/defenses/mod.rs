mod access;
mod patterns;
mod texts;

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::time::Instant;

use crate::content::{Change, File, Side};
use crate::module::{Module, Report, Severity};
use crate::texts::Lang;
use crate::weakened::{self, Language, Mark, Pattern, Text, Told, path, quote};
use access::{Lost, View};
use patterns::RULES as PATTERNS;

const NAME: &str = "stardome:defenses";
const RULES: [&str; 5] = [
    "stardome:defenses/unverified-certificate",
    "stardome:defenses/open-cors",
    "stardome:defenses/removed-access-check",
    "stardome:defenses/disabled-protection",
    "stardome:defenses/widened-file-mode",
];
const NEAR: usize = 600;
const MOST_COMPARED: usize = 400;

static CREDENTIALS: Pattern = Pattern::new(
    r"(?i)\b(allow_?credentials|supports_credentials|credentials)['\x22]?\s*(:|=|\()\s*['\x22]?true\b|Allow-Credentials['\x22]?\s*[,:=]+>?\s*['\x22]?true|\ballow_credentials\(\s*true|\ballowCredentials\(\s*\)|\bAllowCredentials\(\s*\)",
);

static CHOSEN: Pattern = Pattern::new(r"(?i)origin|\.\.\.");

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Weak {
    Certificate,
    Origin,
    Forgery,
    Signature,
    Cookie,
    Transport,
    Debug,
    Headers,
    Mode,
}

#[derive(Debug)]
pub struct Fact {
    rule: usize,
    pub weak: Weak,
    pub now: String,
    pub before: Option<String>,
    pub credentials: bool,
}

pub struct Defenses {
    pub lang: Lang,
}

impl Weak {
    fn rule(self) -> &'static str {
        match self {
            Self::Certificate => "stardome:defenses/unverified-certificate",
            Self::Origin => "stardome:defenses/open-cors",
            Self::Mode => "stardome:defenses/widened-file-mode",
            _ => "stardome:defenses/disabled-protection",
        }
    }
}

impl Fact {
    fn severity(&self, aside: bool) -> Severity {
        match self.weak {
            _ if aside => Severity::Low,
            Weak::Certificate => Severity::High,
            Weak::Origin if self.credentials => Severity::High,
            Weak::Headers => Severity::Low,
            _ => Severity::Medium,
        }
    }
}

impl Module for Defenses {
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
        let (mut before, mut after, mut views) = (Vec::new(), Vec::new(), Vec::new());
        for file in &change.files {
            if Instant::now() > deadline {
                return Err(self.lang.out_of_time().to_string());
            }
            let ((old, old_view), _) = self.read(file, Side::Before, &mut report);
            let ((new, new_view), is_own) = self.read(file, Side::After, &mut report);
            if let Some(version) = file.after.as_ref().or(file.before.as_ref()).filter(|_| !is_own)
            {
                report.outside.push(version.path.clone());
            }
            before.push(old);
            after.push(new);
            views.push((old_view, new_view));
        }
        let mut told = Vec::new();
        let mut counts = vec![0; change.files.len()];
        for (index, mark) in weakened::surplus(&before, after) {
            let (file, mut fact) = (&change.files[index], mark.fact);
            let Some(version) = &file.after else { continue };
            let path = path(version);
            let is_aside = weakened::is_aside(&path);
            if weakened::is_test(&path) || (is_aside && fact.weak == Weak::Origin) {
                continue;
            }
            counts[index] += 1;
            if counts[index] <= MOST_COMPARED {
                fact.before = was(file, &fact, mark.range.start);
            }
            if PATTERNS[fact.rule].only_changed && fact.before.is_none() {
                continue;
            }
            let (explanation, fix) = self.lang.defense(&fact);
            told.push(Told {
                file: index,
                side: Side::After,
                range: mark.range,
                rule: fact.weak.rule(),
                severity: fact.severity(is_aside),
                explanation,
                fix: fix.to_string(),
                detail: fact.now,
            });
        }
        for loss in access::compare(&views) {
            told.extend(self.loss(change, loss));
        }
        weakened::finish(change, told, self.lang, &mut report);
        Ok(report)
    }
}

impl Defenses {
    fn read(
        &self,
        file: &File,
        side: Side,
        report: &mut Report,
    ) -> ((Vec<Mark<Fact>>, View), bool) {
        let nothing = (Vec::new(), View::default());
        let Some(version) = file.side(side).filter(|version| !version.symlink) else {
            return (nothing, false);
        };
        let path = path(version);
        let Some(language) = Language::of(&path) else { return (nothing, false) };
        let told = side == Side::After;
        let bytes = weakened::readable(version, &mut report.unreviewed, self.lang, told);
        let Some(bytes) = bytes else { return (nothing, true) };
        let Some(text) = Text::read(&path, bytes, language) else {
            if told {
                let reason = self.lang.trap_problem(&crate::traps::Problem::TooComplex);
                report.unreviewed.push((version.path.clone(), reason.to_string()));
            }
            return (nothing, true);
        };
        let view = match weakened::is_aside(&path) {
            true => View::default(),
            false => access::read(&text, language),
        };
        ((marks(&text, language), view), true)
    }

    fn loss(&self, change: &Change, loss: access::Loss) -> Option<Told> {
        let side = if loss.in_before { Side::Before } else { Side::After };
        change.files[loss.file].side(side)?;
        let severity = match &loss.what {
            Lost::Broad { access: false, .. } => Severity::Medium,
            _ if loss.softer => Severity::Medium,
            _ => Severity::High,
        };
        let rule = match &loss.what {
            Lost::Broad { access: false, .. } => "stardome:defenses/disabled-protection",
            _ => "stardome:defenses/removed-access-check",
        };
        let (explanation, fix) = self.lang.access(&loss.what, loss.softer);
        let detail = match &loss.what {
            Lost::Unit { shown, guard, .. } => format!("{shown} {guard}"),
            Lost::Broad { name, .. } => name.clone(),
        };
        let (file, range, fix) = (loss.file, loss.range, fix.to_string());
        Some(Told { file, side, range, rule, severity, explanation, fix, detail })
    }
}

fn marks(text: &Text, language: Language) -> Vec<Mark<Fact>> {
    let bytes = &text.bytes[..];
    let mut marks: Vec<Mark<Fact>> = Vec::new();
    let mut taken: HashMap<Weak, BTreeMap<usize, usize>> = HashMap::new();
    for (index, rule) in PATTERNS.iter().enumerate() {
        if !rule.languages.contains(&language) {
            continue;
        }
        let mut needed = None;
        for range in rule.bad.all(bytes) {
            let has = || rule.needs.as_ref().is_none_or(|needs| needs.is_in(bytes));
            if text.is_quoted(&range) || !*needed.get_or_insert_with(has) {
                continue;
            }
            let taken = taken.entry(rule.weak).or_default();
            if taken.range(..range.end).next_back().is_some_and(|(_, end)| *end > range.start) {
                continue;
            }
            let found = &bytes[range.clone()];
            if rule.by_default && CHOSEN.is_in(found) {
                continue;
            }
            taken.insert(range.start, range.end);
            let near = range.start.saturating_sub(NEAR)..bytes.len().min(range.end + NEAR);
            let fact = Fact {
                rule: index,
                weak: rule.weak,
                now: quote(found),
                before: None,
                credentials: rule.weak == Weak::Origin
                    && !rule.by_default
                    && CREDENTIALS.is_in(&bytes[near]),
            };
            let kind = format!("{:?} {}", rule.weak, subject(rule.weak, found));
            marks.push(Mark::new(fact, &kind, found, range));
        }
    }
    marks
}

fn subject(weak: Weak, text: &[u8]) -> String {
    if !matches!(weak, Weak::Cookie | Weak::Headers) {
        return String::new();
    }
    let name =
        text.trim_ascii_start().split(|byte| !(byte.is_ascii_alphanumeric() || *byte == b'_'));
    let name = name.map(<[u8]>::to_ascii_lowercase).find(|name| !name.is_empty());
    String::from_utf8(name.unwrap_or_default()).unwrap_or_default()
}

fn was(file: &File, fact: &Fact, at: usize) -> Option<String> {
    let rule = &PATTERNS[fact.rule];
    let good = rule.good.as_ref()?;
    let (lines, _) = weakened::removed(file, at)?;
    let own = subject(fact.weak, fact.now.as_bytes());
    let fits = |range: &Range<usize>| {
        let text = &lines[range.clone()];
        !rule.bad.is_in(text) && subject(fact.weak, text) == own
    };
    good.all(lines).find(fits).map(|range| quote(&lines[range]))
}
