use std::collections::{HashMap, HashSet};
use std::hash::Hash;

use super::code::{Analysis, Check, Condition, Function};
use super::lexer::digest;
use super::{Fact, Mark, Off};
use crate::content::Side;

const COMPARISONS: usize = 50_000_000;
const MOST_ALIKE: usize = 100;

pub struct Facts {
    pub before: Option<Analysis>,
    pub after: Option<Analysis>,
}

#[derive(Clone, Copy)]
struct Test<'a> {
    file: usize,
    function: &'a Function,
}

type Sample = (usize, Vec<u64>, Vec<u64>);

struct Pairs<'a> {
    before: Vec<Test<'a>>,
    after: Vec<Test<'a>>,
    partner: Vec<Option<usize>>,
    taken: Vec<bool>,
}

pub fn compare(files: &[Facts], explained: bool) -> Vec<(usize, Side, Mark)> {
    let analyses = |side: Side| {
        files.iter().enumerate().filter_map(move |(file, facts)| {
            let analysis = if side == Side::Before { &facts.before } else { &facts.after };
            analysis.as_ref().map(|analysis| (file, analysis))
        })
    };
    let functions = |side: Side, is_test: bool| -> Vec<Test> {
        let all = analyses(side).flat_map(|(file, found)| {
            found.functions.iter().map(move |f| Test { file, function: f })
        });
        all.filter(|test| test.function.is_test == is_test).collect()
    };
    let defined = |side: Side| -> HashSet<u64> {
        analyses(side).flat_map(|(_, found)| found.defined.iter().copied()).collect()
    };
    let (known, kept) = (defined(Side::Before), defined(Side::After));
    let is_renamed = |old: u64, new: u64| {
        known.contains(&old) && !kept.contains(&old) && kept.contains(&new) && !known.contains(&new)
    };
    let mut tests = Pairs::new(functions(Side::Before, true), functions(Side::After, true));
    tests.pair_tests(&is_renamed);
    let mut helpers = Pairs::new(functions(Side::Before, false), functions(Side::After, false));
    helpers.pair_by(|test| Some((test.file, &test.function.name)));

    let checks = |side: Side| {
        let mut counts: HashMap<u64, usize> = HashMap::new();
        let functions = analyses(side).flat_map(|(_, found)| &found.functions);
        for check in functions.flat_map(|function| &function.checks) {
            *counts.entry(check.text).or_default() += 1;
        }
        counts
    };
    let (had, has) = (checks(Side::Before), checks(Side::After));
    let is_lost = |text: &u64| has.get(text).copied().unwrap_or(0) < had[text];
    let mut plain: HashMap<(usize, u64), &Function> = HashMap::new();
    for test in &helpers.after {
        for key in [digest(&test.function.name), test.function.body] {
            plain.entry((test.file, key)).or_insert(test.function);
        }
    }

    let bodies: HashSet<_> = tests.after.iter().map(|test| test.function.body).collect();
    let mut marks = Vec::new();
    let mut replaced = tests.replaced();
    for (index, (test, partner)) in tests.before.iter().zip(&tests.partner).enumerate() {
        let Test { file, function } = *test;
        let copied = bodies.contains(&function.body);
        if partner.is_some() || copied || function.empty || function.off.is_some() {
            continue;
        }
        let name = function.name.clone();
        let mark = |fact, range: std::ops::Range<usize>| Mark {
            fact,
            text: function.body,
            at: range.start,
            range,
            was: None,
        };
        let idle = [digest(&function.name), function.body].map(|key| plain.get(&(file, key)));
        if let Some(idle) = idle.into_iter().flatten().next() {
            let fact = Fact::TestOff { name, how: Off::NotATest };
            marks.push((file, Side::After, mark(fact, idle.start..idle.head)));
        } else if function.checks.is_empty() || function.checks.iter().any(|c| is_lost(&c.text)) {
            let gone = |word: &u64| known.contains(word) && !kept.contains(word);
            let with_code = function.words.iter().any(gone);
            let fact = Fact::TestRemoved { name, with_code, other: replaced.remove(&index) };
            marks.push((file, Side::Before, mark(fact, function.start..function.end)));
        }
    }
    for (one, other) in tests.matched().chain(helpers.matched()) {
        let (before, after) = (one.function, other.function);
        if after.empty || !(before.is_test || before.in_tests) {
            continue;
        }
        let count = |function: &Function| {
            let mut counts: HashMap<u64, usize> = HashMap::new();
            for check in function.checks.iter().filter(|check| check.is_real()) {
                *counts.entry(check.text).or_default() += 1;
            }
            counts
        };
        let mut kept = count(after);
        let mut lost: Vec<&Check> = Vec::new();
        for check in before.checks.iter().filter(|check| check.is_real()) {
            match kept.get_mut(&check.text).filter(|left| **left > 0) {
                Some(left) => *left -= 1,
                None if is_lost(&check.text) => lost.push(check),
                None => {}
            }
        }
        let exact = |function: &Function| function.checks.iter().filter(|c| c.exact).count();
        let had = before.real_checks();
        let has = after.real_checks() + exact(after).saturating_sub(exact(before));
        let fewer = had.saturating_sub(has).min(lost.len());
        let lines: HashSet<_> = before.lines.iter().collect();
        let only_removed = after.lines.iter().all(|line| lines.contains(line));
        if fewer > 0 && (only_removed || has * 2 <= had) {
            let fact =
                Fact::ChecksRemoved { name: before.name.clone(), count: fewer, only_removed };
            let end = lost.iter().map(|check| check.range.end).max().unwrap_or(before.end);
            let range = before.start..end;
            let mark = Mark { fact, text: before.body, at: range.start, range, was: None };
            marks.push((one.file, Side::Before, mark));
        } else if before.is_test && before.off.is_none() && after.off.is_none() {
            let gained = |check: &&Check| check.is_real() && !had_texts(before, check.text);
            let gained: Vec<_> = after.checks.iter().filter(gained).collect();
            if let Some((check, loose)) = weaker(one.function, after, &lost, &gained)
                && (loose || !explained)
            {
                let name = after.name.clone();
                let text = digest((&name, check.text));
                let fact = Fact::CheckWeaker { name, loose, sure: loose && !explained };
                let (at, range) = (check.range.start, after.start..check.range.end);
                let mark = Mark { fact, text, at, range, was: None };
                marks.push((other.file, Side::After, mark));
            }
        }
    }
    let mut origin: Vec<Option<&Function>> = vec![None; tests.after.len()];
    for (index, partner) in tests.partner.iter().enumerate() {
        if let Some(partner) = partner {
            origin[*partner] = Some(tests.before[index].function);
        }
    }
    for (test, before) in tests.after.iter().zip(origin) {
        let function = test.function;
        let name = &function.name;
        let mut add = |fact, text, at, range, was| {
            marks.push((test.file, Side::After, Mark { fact, text, at, range, was }));
        };
        let known = before.map_or(0, |before| before.conditions.len());
        if let Some(before) = before.filter(|before| {
            before.off.is_none() && function.off.is_none() && function.conditions.len() > known
        }) {
            let is_new = |condition: &&Condition| {
                before.conditions.iter().all(|other| other.text != condition.text)
            };
            let new: Vec<_> = function.conditions.iter().filter(is_new).collect();
            let worst = new.iter().find(|condition| condition.in_ci).or(new.first());
            if let Some(condition) = worst {
                let how = if condition.in_ci { Off::InCi } else { Off::Sometimes };
                let fact = Fact::TestOff { name: name.clone(), how };
                let range = condition.range.clone();
                add(fact, digest((name, condition.text)), range.start, range, None);
            }
        }
        if let Some(off) = &function.off {
            let was = before.and_then(|before| before.off.as_ref());
            let how = match before {
                Some(before) if before.off.is_none() && !off.reasoned => Off::Existing,
                Some(before) if before.off.is_none() => Off::ExistingWithReason,
                _ => Off::New,
            };
            if !off.pending || how != Off::New {
                let was = was.map(|off| off.range.start);
                let name = name.clone();
                let text = digest(&name);
                let fact = match off.cut {
                    true => Fact::TestCut { name, how },
                    false => Fact::TestOff { name, how },
                };
                add(fact, text, off.range.start, off.range.clone(), was);
            }
        } else if function.empty {
            let had = before.is_some_and(|before| !before.empty);
            let was = before.filter(|before| before.empty).map(|before| before.start);
            let fact = Fact::TestEmpty { name: name.clone(), had };
            add(fact, digest(name), function.start, function.start..function.end, was);
        }
        let trivial = |function: &'_ Function| -> HashSet<u64> {
            function.checks.iter().filter(|check| check.trivial).map(|check| check.text).collect()
        };
        let known = before.map(trivial).unwrap_or_default();
        for check in function.checks.iter().filter(|check| check.trivial) {
            let was = before.filter(|_| known.contains(&check.text)).map(|before| before.start);
            let range = function.start..check.range.end;
            let fact = Fact::TrivialCheck(name.clone());
            add(fact, digest((name, check.text)), check.range.start, range, was);
        }
    }
    for (index, facts) in files.iter().enumerate() {
        let (Some(before), Some(after)) = (&facts.before, &facts.after) else { continue };
        for (name, range) in &after.unloaded {
            let path = digest(name);
            if before.loaded.contains(&path) && !after.loaded.contains(&path) {
                let fact = Fact::GroupOff { name: name.clone(), reasoned: false };
                let mark =
                    Mark { fact, text: path, at: range.start, range: range.clone(), was: None };
                marks.push((index, Side::After, mark));
            }
        }
    }
    marks
}

fn had_texts(function: &Function, text: u64) -> bool {
    function.checks.iter().any(|check| check.text == text)
}

fn weaker<'a>(
    before: &Function,
    after: &Function,
    lost: &[&Check],
    gained: &[&'a Check],
) -> Option<(&'a Check, bool)> {
    if lost.len() > MOST_ALIKE || gained.len() > MOST_ALIKE {
        return None;
    }
    let mut left: Vec<_> = lost.iter().filter_map(|check| check.form.as_ref()).collect();
    let mut looser = Vec::new();
    for check in gained {
        let Some(form) = &check.form else { continue };
        let replaced = left.iter().position(|old| form.is_looser_than(old));
        if let Some(place) = replaced {
            left.remove(place);
            looser.push(*check);
        }
    }
    let grown = after.checks.len() > before.checks.len();
    if let Some(check) = looser.first().filter(|_| !grown) {
        return Some((check, true));
    }
    let only_values = before.frame == after.frame
        && before.checks.len() == after.checks.len()
        && lost.len() == gained.len()
        && lost.iter().zip(gained).all(|(old, new)| match (&old.form, &new.form) {
            (Some(old), Some(new)) => new.expects_other_than(old),
            _ => false,
        });
    only_values.then(|| gained.first().map(|check| (*check, false)))?
}

impl<'a> Pairs<'a> {
    fn new(before: Vec<Test<'a>>, after: Vec<Test<'a>>) -> Self {
        let (partner, taken) = (vec![None; before.len()], vec![false; after.len()]);
        Self { before, after, partner, taken }
    }

    fn matched(&self) -> impl Iterator<Item = (Test<'a>, Test<'a>)> {
        let pairs = self.before.iter().zip(&self.partner);
        pairs.filter_map(|(before, partner)| partner.map(|partner| (*before, self.after[partner])))
    }

    fn pair_by<K: Hash + Eq>(&mut self, key: impl Fn(&Test<'a>) -> Option<K>) {
        let mut places: HashMap<K, Vec<usize>> = HashMap::new();
        for (index, test) in self.after.iter().enumerate().rev() {
            if let Some(key) = key(test).filter(|_| !self.taken[index]) {
                places.entry(key).or_default().push(index);
            }
        }
        for (index, test) in self.before.iter().enumerate() {
            if self.partner[index].is_none()
                && let Some(found) = key(test).and_then(|key| places.get_mut(&key)?.pop())
            {
                self.partner[index] = Some(found);
                self.taken[found] = true;
            }
        }
    }

    fn pair_tests(&mut self, is_renamed: &dyn Fn(u64, u64) -> bool) {
        let body = |test: &Test| (!test.function.empty).then_some(test.function.body);
        self.pair_by(|test| Some((test.file, test.function.name.as_str(), test.function.body)));
        self.pair_by(|test| Some((test.file, body(test)?)));
        self.pair_by(body);
        self.pair_by(|test| Some((test.file, test.function.name.as_str())));
        self.pair_renamed(is_renamed);
        if !self.pair_similar() {
            self.pair_by(|test| Some(test.function.name.as_str()));
        }
    }

    fn pair_renamed(&mut self, is_renamed: &dyn Fn(u64, u64) -> bool) {
        let mut shapes: HashMap<(u64, usize), Vec<usize>> = HashMap::new();
        for (index, test) in self.after.iter().enumerate().filter(|(index, _)| !self.taken[*index])
        {
            let Function { shape, words, empty, .. } = test.function;
            if !empty {
                shapes.entry((*shape, words.len())).or_default().push(index);
            }
        }
        for (from, before) in self.before.iter().enumerate() {
            let Function { shape, words, .. } = before.function;
            let Some(alike) = shapes.get_mut(&(*shape, words.len())) else { continue };
            if self.partner[from].is_some() {
                continue;
            }
            let found = alike.iter().take(MOST_ALIKE).position(|to| {
                let after = self.after[*to];
                let mut pairs = words.iter().zip(&after.function.words);
                after.file == before.file
                    && pairs.all(|(old, new)| old == new || is_renamed(*old, *new))
            });
            if let Some(to) = found.map(|at| alike.remove(at)) {
                self.partner[from] = Some(to);
                self.taken[to] = true;
            }
        }
    }

    fn pair_similar(&mut self) -> bool {
        let sorted = |tests: &[Test], used: &dyn Fn(usize) -> bool| -> Vec<Sample> {
            let free = tests.iter().enumerate().filter(|(index, _)| !used(*index));
            free.map(|(index, test)| {
                let mut lines = test.function.lines.clone();
                lines.sort_unstable();
                (index, lines, words(&test.function.name))
            })
            .collect()
        };
        let old = sorted(&self.before, &|index| self.partner[index].is_some());
        let new = sorted(&self.after, &|index| self.taken[index]);
        let total = |tests: &[Sample]| {
            tests.iter().map(|(_, lines, words)| lines.len() + words.len() + 1).sum::<usize>()
        };
        let work = total(&old)
            .saturating_mul(new.len())
            .saturating_add(total(&new).saturating_mul(old.len()));
        if work > COMPARISONS {
            return false;
        }
        let mut matches = Vec::new();
        for (from, before, before_words) in &old {
            for (to, after, after_words) in &new {
                let apart = self.before[*from].file != self.after[*to].file;
                let longest = before.len().max(after.len()).max(1);
                let score = crate::scope::shared(before, after) * 1000 / longest;
                let words = crate::scope::shared(before_words, after_words) * 3;
                let alike = words >= before_words.len().max(after_words.len()) * 2;
                let needed = if alike { 250 } else { 500 };
                if score >= needed {
                    matches.push((1000 - score, apart, *from, *to));
                }
            }
        }
        matches.sort_unstable();
        for (_, _, from, to) in matches {
            if self.partner[from].is_none() && !self.taken[to] {
                self.partner[from] = Some(to);
                self.taken[to] = true;
            }
        }
        true
    }

    fn replaced(&self) -> HashMap<usize, String> {
        let mut new: HashMap<usize, Vec<_>> = HashMap::new();
        for (index, test) in self.after.iter().enumerate().filter(|(index, _)| !self.taken[*index])
        {
            let function = test.function;
            if !function.empty && function.off.is_none() && function.real_checks() > 0 {
                new.entry(test.file).or_default().push((index, terms(&function.name)));
            }
        }
        let mut matches = Vec::new();
        let mut left = COMPARISONS;
        for (from, test) in self.before.iter().enumerate() {
            let Some(new) = new.get(&test.file).filter(|_| self.partner[from].is_none()) else {
                continue;
            };
            let old = terms(&test.function.name);
            for (to, terms) in new {
                let work = old.len() + terms.len() + 1;
                if work > left {
                    return HashMap::new();
                }
                left -= work;
                let score = crate::scope::shared(&old, terms) * 1000;
                let score = score / old.len().max(terms.len()).max(1);
                let enough = self.after[*to].function.real_checks() >= test.function.real_checks();
                if score >= 333 && enough {
                    matches.push((1000 - score, from, *to));
                }
            }
        }
        matches.sort_unstable();
        let (mut replaced, mut used) = (HashMap::new(), HashSet::new());
        for (_, from, to) in matches {
            if !replaced.contains_key(&from) && used.insert(to) {
                replaced.insert(from, self.after[to].function.name.clone());
            }
        }
        replaced
    }
}

fn terms(name: &str) -> Vec<u64> {
    let mut parted = String::new();
    let mut small = false;
    for character in name.chars() {
        if small && character.is_uppercase() {
            parted.push(' ');
        }
        small = character.is_lowercase();
        parted.extend(character.to_lowercase());
    }
    let mut terms: Vec<_> = parted
        .split(|c: char| !c.is_alphanumeric())
        .filter(|term| !matches!(*term, "" | "test" | "tests" | "should"))
        .map(digest)
        .collect();
    terms.sort_unstable();
    terms
}

fn words(name: &str) -> Vec<u64> {
    let mut words: Vec<_> = name
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .map(digest)
        .collect();
    words.sort_unstable();
    words
}
