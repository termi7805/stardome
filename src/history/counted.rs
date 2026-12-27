use std::collections::BTreeSet;

use super::store::{Author, Project, Reviewed};
use crate::Severity;
use crate::config;

pub const REPEATS: usize = 3;
pub const RECENT: usize = 50;
pub const ENOUGH: usize = 10;
const SURE: f64 = 0.05;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Tally {
    pub changes: usize,
    pub of: usize,
    pub findings: usize,
}

impl Tally {
    pub fn is_few(self) -> bool {
        self.of < ENOUGH
    }

    fn share(self) -> f64 {
        self.changes as f64 / self.of.max(1) as f64
    }
}

pub struct Rule {
    pub rule: String,
    pub severity: Severity,
    pub total: Tally,
    pub authors: Vec<(Author, Tally)>,
}

fn looks_for(change: &Reviewed, rules: &[&str]) -> bool {
    rules.iter().any(|rule| change.modules.contains(config::owner(rule)))
}

pub fn tally<'a>(
    changes: impl Iterator<Item = &'a Reviewed>,
    rules: &[&str],
    author: Option<&Author>,
) -> Tally {
    let mut tally = Tally::default();
    for change in changes {
        let is_theirs = author.is_none_or(|author| change.authors.contains(author));
        if !is_theirs || !looks_for(change, rules) {
            continue;
        }
        let found = change.found.iter().filter(|one| {
            rules.contains(&&one.rule[..]) && author.is_none_or(|author| one.author == *author)
        });
        let findings = found.map(|one| one.count).sum::<usize>();
        tally.of += 1;
        tally.changes += usize::from(findings > 0);
        tally.findings += findings;
    }
    tally
}

pub fn rules(project: &Project) -> Vec<Rule> {
    let found = || project.changes.iter().flat_map(|change| &change.found);
    let names: BTreeSet<_> = found().map(|one| &one.rule[..]).collect();
    let mut rules: Vec<_> = names
        .into_iter()
        .map(|rule| {
            let count = |author| tally(project.changes.iter(), &[rule], author);
            let own = || found().filter(|one| one.rule == rule);
            let authors: BTreeSet<_> = own().map(|one| &one.author).collect();
            let mut authors: Vec<_> =
                authors.into_iter().map(|one| (one.clone(), count(Some(one)))).collect();
            authors.sort_by_key(|(_, tally)| std::cmp::Reverse(tally.changes));
            Rule {
                rule: rule.to_string(),
                severity: own().map(|one| one.severity).max().unwrap_or(Severity::Low),
                total: count(None),
                authors,
            }
        })
        .collect();
    rules.sort_by_key(|rule| std::cmp::Reverse((rule.total.changes, rule.severity)));
    rules
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Trend {
    Few,
    Unclear,
    Lower,
    Higher,
}

pub fn trend(before: Tally, after: Tally) -> Trend {
    if before.is_few() || after.is_few() {
        return Trend::Few;
    }
    let is_lower = after.share() < before.share();
    let (less, more) = if is_lower { (after, before) } else { (before, after) };
    match (chance(less, more) < SURE, is_lower) {
        (false, _) => Trend::Unclear,
        (true, true) => Trend::Lower,
        (true, false) => Trend::Higher,
    }
}

fn chance(less: Tally, more: Tally) -> f64 {
    let hits = less.changes + more.changes;
    let total = less.of + more.of;
    let logs: Vec<f64> = (0..=total)
        .scan(0.0, |sum, number| {
            *sum += (number.max(1) as f64).ln();
            Some(*sum)
        })
        .collect();
    let choose = |from: usize, taken: usize| logs[from] - logs[taken] - logs[from - taken];
    let least = hits.saturating_sub(more.of);
    let one = |count: usize| {
        (choose(less.of, count) + choose(more.of, hits - count) - choose(total, hits)).exp()
    };
    (least..=less.changes).map(one).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn of(changes: usize, of: usize) -> Tally {
        Tally { changes, of, findings: changes }
    }

    #[test]
    fn the_chance_is_that_of_the_exact_test() {
        let close = |one: f64, other: f64| assert!((one - other).abs() < 1e-6, "{one} {other}");
        close(chance(of(1, 10), of(9, 10)), 101.0 / 184_756.0);
        close(chance(of(3, 6), of(3, 6)), 1.0 - 262.0 / 924.0 + 0.0);
        close(chance(of(0, 10), of(0, 10)), 1.0);
    }

    #[test]
    fn it_only_goes_down_when_the_numbers_are_enough_to_say_so() {
        assert_eq!(trend(of(9, 9), of(0, 9)), Trend::Few);
        assert_eq!(trend(of(9, 30), of(0, 9)), Trend::Few);
        assert_eq!(trend(of(3, 10), of(1, 10)), Trend::Unclear);
        assert_eq!(trend(of(5, 10), of(5, 10)), Trend::Unclear);
        assert_eq!(trend(of(0, 20), of(0, 20)), Trend::Unclear);
        assert_eq!(trend(of(8, 20), of(1, 20)), Trend::Lower);
        assert_eq!(trend(of(1, 20), of(8, 20)), Trend::Higher);
        assert_eq!(trend(of(250, 500), of(10, 500)), Trend::Lower);
    }
}
