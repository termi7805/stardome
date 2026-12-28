pub mod manage;
mod texts;
mod trial;

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use crate::config::Settings;
use crate::config::rules::{NAME, Rule, When};
use crate::content::{Change, File, Hunk, Side, Version};
use crate::module::{Finding, Location, Module, Report};
use crate::texts::Lang;
pub use trial::trial;

const MOST_IN_FILE: usize = 1000;
const MOST: usize = 20_000;

type Match = Range<usize>;

pub struct Rules {
    rules: Vec<Rule>,
    lang: Lang,
}

pub fn with_own(
    modules: &[Arc<dyn Module>],
    settings: &Settings,
    lang: Lang,
) -> Vec<Arc<dyn Module>> {
    let rules = settings.rules().to_vec();
    let own = (!rules.is_empty()).then(|| Arc::new(Rules { rules, lang }) as Arc<dyn Module>);
    modules.iter().cloned().chain(own).collect()
}

struct Search<'a> {
    rule: &'a Rule,
    lang: Lang,
    deadline: Instant,
    left: usize,
    report: &'a mut Report,
}

impl Module for Rules {
    fn name(&self) -> &str {
        NAME
    }

    fn review(&self, change: &Change, deadline: Instant) -> Result<Report, String> {
        let mut report = Report::default();
        for rule in &self.rules {
            let left = MOST.saturating_sub(report.findings.len());
            let mut search = Search { rule, lang: self.lang, deadline, left, report: &mut report };
            match rule.when {
                When::Added => search.added(change)?,
                When::Removed => search.removed(change)?,
                When::Missing => search.missing(change)?,
            }
        }
        Ok(report)
    }
}

impl Search<'_> {
    fn covered<'a>(&self, file: &'a File, side: Side) -> Option<&'a Arc<Version>> {
        file.side(side).filter(|version| self.rule.covers(&version.path))
    }

    fn on_time(&self) -> Result<(), String> {
        match Instant::now() < self.deadline {
            true => Ok(()),
            false => Err(self.lang.slow_rule(&self.rule.name())),
        }
    }

    fn matches(&mut self, version: &Version) -> Result<Vec<Match>, String> {
        let most = MOST_IN_FILE.min(self.left);
        let mut found = Vec::new();
        for one in self.rule.search.regex.find_iter(version.bytes()) {
            self.on_time()?;
            if found.len() == most {
                let reason = self.lang.too_many_matches(&self.rule.name(), most);
                self.report.unreviewed.push((version.path.clone(), reason));
                break;
            }
            found.push(one.range());
        }
        self.on_time()?;
        Ok(found)
    }

    fn has(&self, version: &Version) -> Result<bool, String> {
        let found = self.rule.search.regex.is_match(version.bytes());
        self.on_time().map(|()| found)
    }

    fn tell(&mut self, version: &Version, side: Side, range: Option<Match>, was: Option<usize>) {
        let Rule { search, when, severity, message, fix, .. } = self.rule;
        let kind = if search.is_expression { "pattern" } else { "text" };
        let fix = fix.clone().unwrap_or_else(|| self.lang.usual_fix(*when).to_string());
        self.left = self.left.saturating_sub(1);
        self.report.findings.push(Finding {
            rule: self.rule.name(),
            severity: *severity,
            location: Location { path: version.path.clone(), side, range },
            explanation: self.lang.own_finding(*when, message),
            fix,
            shown: None,
            was,
            same: None,
            context: None,
            detail: format!("{} {kind} {}", when.word(), search.written),
        });
    }

    fn added(&mut self, change: &Change) -> Result<(), String> {
        for file in &change.files {
            let Some(after) = self.covered(file, Side::After) else { continue };
            let found = self.matches(after)?;
            let mut were: HashMap<(usize, &[u8]), Vec<usize>> = HashMap::new();
            if let Some(before) = self.covered(file, Side::Before).filter(|_| !found.is_empty()) {
                for one in self.matches(before)?.into_iter().rev() {
                    if let Some(hunk) = hunk_at(file, before, &one, Side::Before) {
                        let text = &before.bytes()[one.clone()];
                        were.entry((hunk, text)).or_default().push(one.start);
                    }
                }
            }
            for one in found {
                let hunk = hunk_at(file, after, &one, Side::After);
                let was =
                    hunk.and_then(|hunk| were.get_mut(&(hunk, &after.bytes()[one.clone()]))?.pop());
                self.tell(after, Side::After, Some(one), was);
            }
        }
        Ok(())
    }

    fn missing(&mut self, change: &Change) -> Result<(), String> {
        for file in change.files.iter().filter(|_| !change.starting) {
            let Some(after) = self.covered(file, Side::After) else { continue };
            if after.symlink || after.is_binary() || self.has(after)? {
                continue;
            }
            let before = self.covered(file, Side::Before).filter(|before| !before.symlink);
            let already = before.map_or(Ok(false), |before| self.has(before).map(|has| !has))?;
            if already {
                continue;
            }
            if self.left == 0 {
                let reason = self.lang.too_many_matches(&self.rule.name(), MOST);
                self.report.unreviewed.push((after.path.clone(), reason));
                return Ok(());
            }
            self.tell(after, Side::After, after.line_range(1), None);
        }
        Ok(())
    }

    fn removed(&mut self, change: &Change) -> Result<(), String> {
        let mut lost: Vec<(&Version, Match)> = Vec::new();
        let mut gained: HashMap<&[u8], usize> = HashMap::new();
        for file in &change.files {
            let Some(before) = self.covered(file, Side::Before) else {
                if let Some(after) = self.covered(file, Side::After) {
                    for one in self.matches(after)? {
                        *gained.entry(line(after, &one)).or_default() += 1;
                    }
                }
                continue;
            };
            let mut gone: HashMap<usize, Vec<Match>> = HashMap::new();
            for one in self.matches(before)? {
                if let Some(hunk) = hunk_at(file, before, &one, Side::Before) {
                    gone.entry(hunk).or_default().push(one);
                }
            }
            let mut come: HashMap<usize, Vec<Match>> = HashMap::new();
            if let Some(after) = self.covered(file, Side::After) {
                for one in self.matches(after)? {
                    if let Some(hunk) = hunk_at(file, after, &one, Side::After) {
                        come.entry(hunk).or_default().push(one);
                    }
                }
                for (hunk, new) in &mut come {
                    if let Some(old) = gone.get_mut(hunk) {
                        settle(old, new, |one| line(before, one), |one| line(after, one));
                        settle(
                            old,
                            new,
                            |one| &before.bytes()[one.clone()],
                            |one| &after.bytes()[one.clone()],
                        );
                        settle(old, new, |_| b"", |_| b"");
                    }
                }
                for one in come.values().flatten() {
                    *gained.entry(line(after, one)).or_default() += 1;
                }
            }
            lost.extend(gone.into_values().flatten().map(|one| (&**before, one)));
        }
        lost.sort_by(|(one, at), (other, place)| {
            (&one.path, at.start).cmp(&(&other.path, place.start))
        });
        for (version, one) in lost {
            match gained.get_mut(line(version, &one)).filter(|left| **left > 0) {
                Some(left) => *left -= 1,
                None => self.tell(version, Side::Before, Some(one), None),
            }
        }
        Ok(())
    }
}

fn settle<'a>(
    old: &mut Vec<Match>,
    new: &mut Vec<Match>,
    key_of_old: impl Fn(&Match) -> &'a [u8],
    key_of_new: impl Fn(&Match) -> &'a [u8],
) {
    let mut left: HashMap<&[u8], usize> = HashMap::new();
    for one in new.iter() {
        *left.entry(key_of_new(one)).or_default() += 1;
    }
    let mut met: HashMap<&[u8], usize> = HashMap::new();
    old.retain(|one| {
        let key = key_of_old(one);
        let Some(count) = left.get_mut(key).filter(|count| **count > 0) else { return true };
        *count -= 1;
        *met.entry(key).or_default() += 1;
        false
    });
    new.retain(|one| match met.get_mut(key_of_new(one)).filter(|count| **count > 0) {
        Some(count) => {
            *count -= 1;
            false
        }
        None => true,
    });
}

fn line<'a>(version: &'a Version, one: &Match) -> &'a [u8] {
    let range = version.line_range(version.line_of(one.start)).unwrap_or_default();
    version.bytes()[range].trim_ascii()
}

fn hunk_at(file: &File, version: &Version, one: &Match, side: Side) -> Option<usize> {
    let lines = |hunk: &Hunk| match side {
        Side::Before => hunk.removed.clone(),
        Side::After => hunk.added.clone(),
    };
    let first = version.line_of(one.start);
    let last = version.line_of(one.end.saturating_sub(1).max(one.start));
    let hunk = file.hunks.partition_point(|hunk| lines(hunk).end <= first);
    file.hunks.get(hunk).filter(|hunk| lines(hunk).start <= last).map(|_| hunk)
}
