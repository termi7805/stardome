mod decode;
mod expr;
mod pattern;
#[cfg(test)]
mod tests;
mod tokens;

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::thread;
use std::time::Instant;

use aho_corasick::{AhoCorasick, AhoCorasickBuilder, MatchKind};
use serde_json::Value;

use super::{Hit, Problem, hit, neutral_name};
use crate::content::Version;
use crate::findings::digest;
use decode::Decoded;
use expr::{Facts, Program};
use pattern::{Pattern, is_wide};

const RULES: &str = include_str!("../../../data/rules.json");
const DEEPEST: usize = 5;
const AROUND: usize = 20;
const THREADS: usize = 2;
const COMBINED: usize = 100;
const BLOCK: usize = 256;
const MANY_GROUPS: usize = 3;
const BETWEEN_CLOCKS: usize = 32;

struct Rule {
    id: String,
    pattern: Option<Pattern>,
    path: Option<Pattern>,
    filter: Option<String>,
    sure: bool,
    group: usize,
    weight: i64,
    hidden: bool,
    parts: Vec<Part>,
    program: OnceLock<Option<Program>>,
}

struct Part {
    rule: usize,
    optional: bool,
    lines: Option<usize>,
    columns: usize,
}

struct Engine {
    rules: Vec<Rule>,
    words: AhoCorasick,
    owners: Vec<Vec<usize>>,
    filter: Program,
}

#[derive(Clone, Debug)]
struct Match {
    rule: usize,
    value: Vec<u8>,
    same: String,
    place: [usize; 2],
    lines: [usize; 4],
    sure: bool,
    decoded: bool,
    fresh: bool,
    parts: Vec<Rc<Match>>,
}

#[derive(Default)]
struct Found {
    matches: Vec<Match>,
    blocks: HashMap<usize, Vec<usize>>,
}

struct Page<'a> {
    text: &'a [u8],
    size: usize,
    wide: bool,
    line: Cell<[usize; 2]>,
    original: &'a [u8],
    starts: &'a [usize],
    path: &'a [u8],
    passes: &'a [Decoded],
    deadline: Instant,
}

pub fn scan(versions: &[Arc<Version>], deadline: Instant) -> Result<Vec<Vec<Hit>>, Problem> {
    let engine = Engine::shared().ok_or(Problem::Failed)?;
    let mut order: Vec<_> = (0..versions.len()).collect();
    order.sort_by_key(|index| std::cmp::Reverse(versions[*index].bytes().len()));
    let (next, late) = (AtomicUsize::new(0), AtomicBool::new(false));
    let work = || {
        let mut done = Vec::new();
        while let Some(index) = order.get(next.fetch_add(1, Ordering::Relaxed)) {
            let hits = engine.hits(&versions[*index], deadline);
            if Instant::now() >= deadline {
                late.store(true, Ordering::Relaxed);
                break;
            }
            done.push((*index, hits));
        }
        done
    };
    let done: Vec<_> = thread::scope(|scope| {
        let workers: Vec<_> = (0..THREADS).map(|_| scope.spawn(work)).collect();
        workers.into_iter().map(|worker| worker.join().map_err(|_| Problem::Failed)).collect()
    });
    if pattern::is_broken() {
        return Err(Problem::Failed);
    }
    if late.into_inner() {
        return Err(Problem::Slow);
    }
    let mut found: Vec<_> = versions.iter().map(|_| Vec::new()).collect();
    for part in done {
        for (index, hits) in part? {
            found[index] = hits;
        }
    }
    Ok(found)
}

impl Engine {
    fn shared() -> Option<&'static Self> {
        static ENGINE: OnceLock<Option<Engine>> = OnceLock::new();
        ENGINE.get_or_init(|| Self::new(RULES)).as_ref()
    }

    fn new(source: &str) -> Option<Self> {
        let data: Value = serde_json::from_str(source).ok()?;
        let written = data["rules"].as_array()?;
        let mut order: Vec<_> = written.iter().collect();
        let weight = |rule: &Value| rule["specificity"].as_i64().unwrap_or(0);
        order.sort_by_key(|rule| std::cmp::Reverse(weight(rule)));
        let names: HashMap<_, _> = order
            .iter()
            .enumerate()
            .filter_map(|(at, rule)| Some((rule["id"].as_str()?, at)))
            .collect();
        let text = |rule: &Value, key: &str| rule[key].as_str().map(str::to_string);
        let (mut rules, mut words) = (Vec::new(), Vec::<String>::new());
        let mut owners: Vec<Vec<usize>> = Vec::new();
        for (index, rule) in order.iter().enumerate() {
            for word in rule["keywords"].as_array().into_iter().flatten() {
                let word = word.as_str()?.to_ascii_lowercase();
                let known = words.iter().position(|one| *one == word);
                let at = known.unwrap_or_else(|| {
                    words.push(word);
                    owners.push(Vec::new());
                    words.len() - 1
                });
                owners[at].push(index);
            }
            let parts = rule["components"].as_array().into_iter().flatten().map(|part| {
                let within = part["within"].as_str().unwrap_or_default();
                let amount = |unit: char| {
                    let mut amounts = within.split(',').filter_map(|one| one.strip_suffix(unit));
                    amounts.next().and_then(|amount| amount.parse::<usize>().ok())
                };
                Some(Part {
                    rule: *names.get(part["id"].as_str()?)?,
                    optional: part["optional"] == true,
                    lines: amount('L').map(|lines| lines.saturating_sub(1)),
                    columns: amount('C').unwrap_or(0),
                })
            });
            rules.push(Rule {
                id: text(rule, "id")?,
                pattern: rule["regex"].as_str().map(Pattern::new),
                path: rule["path"].as_str().map(Pattern::new),
                filter: text(rule, "filter"),
                sure: rule["confidence"] == "high",
                group: rule["valueGroup"].as_u64().unwrap_or(0) as usize,
                weight: weight(rule),
                hidden: rule["skipReport"] == true,
                parts: parts.collect::<Option<_>>()?,
                program: OnceLock::new(),
            });
        }
        let words = AhoCorasickBuilder::new()
            .ascii_case_insensitive(true)
            .match_kind(MatchKind::Standard)
            .build(&words)
            .ok()?;
        Some(Self { rules, words, owners, filter: Program::new(data["filter"].as_str()?)? })
    }

    fn hits(&self, version: &Version, deadline: Instant) -> Vec<Hit> {
        let path = format!("0/{}", neutral_name(version.path.as_bytes()));
        let named = self.rules.iter().filter(|rule| {
            rule.pattern.is_none() && rule.path.is_some() && rule.is_for(path.as_bytes())
        });
        let mut hits: Vec<_> = named.map(|rule| hit(&rule.id, rule.sure, false, None)).collect();
        hits.extend(self.find(version.bytes(), path.as_bytes(), deadline).into_iter().map(
            |found| {
                let id = &self.rules[found.rule].id;
                let parts = found.parts.iter().map(|part| part.same.as_bytes());
                let same: Vec<_> = std::iter::once(found.same.as_bytes()).chain(parts).collect();
                let same = digest(&same);
                let (sure, decoded, value) = (found.sure, found.decoded, found.value);
                Hit { value, same, ..hit(id, sure, decoded, Some(found.lines)) }
            },
        ));
        hits
    }

    fn find(&self, original: &[u8], path: &[u8], deadline: Instant) -> Vec<Match> {
        let mut starts = vec![0];
        starts.extend(memchr::memchr_iter(b'\n', original).map(|at| at + 1));
        starts.pop_if(|last| *last == original.len() && *last > 0);
        let mut passes: Vec<Decoded> = Vec::new();
        let mut found = Found::default();
        for depth in 0..=DEEPEST {
            if Instant::now() >= deadline {
                break;
            }
            if depth > 0 {
                let text = passes.last().map_or(original, |pass| &pass.text);
                let Some(decoded) = decode::decode(text) else { break };
                passes.push(decoded);
            }
            let text = passes.last().map_or(original, |pass| &pass.text);
            let page = Page {
                text,
                size: expr::characters(text),
                wide: is_wide(text),
                line: Cell::new([1, 0]),
                original,
                starts: &starts,
                path,
                passes: &passes,
                deadline,
            };
            self.pass(&page, &mut found);
        }
        let covered = |one: &Match| self.is_covered(one, &found);
        let keep: Vec<_> = found.matches.iter().map(|one| !covered(one)).collect();
        found.matches.into_iter().zip(keep).filter_map(|(one, keep)| keep.then_some(one)).collect()
    }

    fn pass(&self, page: &Page, found: &mut Found) {
        let windows = page.windows();
        let mut marked = vec![false; self.rules.len()];
        for [from, to] in &windows {
            let mut seen = vec![false; self.owners.len()];
            for word in self.words.find_overlapping_iter(&page.text[*from..*to]) {
                let word = word.pattern().as_usize();
                if !std::mem::replace(&mut seen[word], true) {
                    self.owners[word].iter().for_each(|owner| marked[*owner] = true);
                }
            }
        }
        for index in (0..self.rules.len()).filter(|index| marked[*index]) {
            let rule = &self.rules[index];
            if rule.hidden || rule.pattern.is_none() {
                continue;
            }
            if Instant::now() >= page.deadline {
                return;
            }
            let mut matches = self.matches(page, index, &windows, Some(found));
            if matches.is_empty() {
                continue;
            }
            if !rule.parts.is_empty() {
                let whole = [[0, page.text.len()]];
                let near = rule.parts.iter().map(|part| {
                    let near = self.matches(page, part.rule, &whole, None);
                    near.into_iter().map(Rc::new).collect()
                });
                let near: Vec<Vec<_>> = near.collect();
                matches.retain_mut(|one| compose(one, &rule.parts, &near, page));
            } else if !page.passes.is_empty() {
                matches.retain(|one| one.fresh);
            }
            matches.into_iter().for_each(|one| found.add(one));
        }
    }

    fn matches(
        &self,
        page: &Page,
        index: usize,
        windows: &[[usize; 2]],
        known: Option<&Found>,
    ) -> Vec<Match> {
        let rule = &self.rules[index];
        let mut matches = Vec::new();
        let Some(pattern) = rule.pattern.as_ref().filter(|_| rule.is_for(page.path)) else {
            return matches;
        };
        for [from, to] in windows {
            let text = &page.text[*from..*to];
            let Some(regex) = pattern.regex(page.wide) else { continue };
            for (count, groups) in regex.captures_iter(text).enumerate() {
                if count % BETWEEN_CLOCKS == 0 && Instant::now() >= page.deadline {
                    return matches;
                }
                let place = |group: regex::bytes::Match| [from + group.start(), from + group.end()];
                let Some(whole) = groups.get(0).map(place) else { continue };
                let value = match rule.group {
                    0 => groups.iter().skip(1).flatten().find(|group| !group.is_empty()),
                    group => groups.get(group),
                };
                let full = trimmed(page.text, whole);
                let value = value.map_or(full, place);
                let partial = rule.group == 0 && groups.len() > MANY_GROUPS;
                let same = if partial { full } else { value };
                let one = self.judge(page, index, whole, full, value, known);
                matches.extend(one.map(|one| {
                    let same = digest(&[&page.text[same[0]..same[1]]]);
                    Match { same, ..one }
                }));
            }
        }
        matches
    }

    fn judge(
        &self,
        page: &Page,
        index: usize,
        whole: [usize; 2],
        full: [usize; 2],
        value: [usize; 2],
        known: Option<&Found>,
    ) -> Option<Match> {
        let rule = &self.rules[index];
        let text = page.text;
        let fresh = page.passes.last().is_none_or(|pass| pass.touches(whole));
        let mut place = whole;
        if page.passes.is_empty() || !fresh {
            place[1] = whole[0] + full[1] - full[0];
        }
        let mut decoded = false;
        for pass in page.passes.iter().rev() {
            decoded |= pass.touches(place);
            place = pass.origin(place);
        }
        let mut one = Match {
            rule: index,
            value: text[value[0]..value[1]].to_vec(),
            same: String::new(),
            lines: page.lines(place),
            place,
            sure: rule.sure,
            decoded,
            fresh,
            parts: Vec::new(),
        };
        if known.is_some_and(|known| self.is_covered(&one, known)) {
            return None;
        }
        let [line_start, line_end] = page.line(whole);
        let facts = Facts {
            secret: &text[value[0]..value[1]],
            found: &text[full[0]..full[1]],
            line: &text[line_start..line_end],
            raw: text,
            raw_size: page.size,
            range: whole,
            line_range: [line_start, line_end],
            path: page.path,
            confidence: RefCell::new(None),
        };
        if self.filter.holds(&facts) == Some(true) {
            return None;
        }
        if let Some(filter) = &rule.filter {
            let program = rule.program.get_or_init(|| Program::new(filter)).as_ref();
            if program.and_then(|program| program.holds(&facts)) == Some(true) {
                return None;
            }
        }
        if let Some(level) = facts.confidence.into_inner() {
            one.sure = level == "high";
        }
        Some(one)
    }

    fn is_covered(&self, one: &Match, found: &Found) -> bool {
        let wins = |owner: &Match| {
            owner.rule != one.rule
                && self.rules[owner.rule].weight > self.rules[one.rule].weight
                && overlaps(owner.lines, one.lines)
                && memchr::memmem::find(&owner.value, &one.value).is_some()
        };
        found.near(one).any(|owner| wins(owner) || owner.parts.iter().any(|part| wins(part)))
    }
}

impl Rule {
    fn is_for(&self, path: &[u8]) -> bool {
        let is_known = |known: &Pattern| known.fits(path).is_some_and(|known| known.is_match(path));
        self.path.as_ref().is_none_or(is_known)
    }
}

impl Found {
    fn add(&mut self, one: Match) {
        let index = self.matches.len();
        for place in std::iter::once(one.place).chain(one.parts.iter().map(|part| part.place)) {
            for block in blocks(place) {
                let owners = self.blocks.entry(block).or_default();
                if owners.last() != Some(&index) {
                    owners.push(index);
                }
            }
        }
        self.matches.push(one);
    }

    fn near(&self, one: &Match) -> impl Iterator<Item = &Match> {
        let owners = blocks(one.place).filter_map(|block| self.blocks.get(&block)).flatten();
        owners.map(|index| &self.matches[*index])
    }
}

fn blocks([start, end]: [usize; 2]) -> std::ops::RangeInclusive<usize> {
    start / BLOCK..=end.max(start) / BLOCK
}

impl Page<'_> {
    fn line(&self, [start, end]: [usize; 2]) -> [usize; 2] {
        let [from, to] = self.line.get();
        if from <= start && end <= to {
            return [from, to];
        }
        let before = memchr::memrchr2(b'\n', b'\r', &self.text[..start]);
        let after = memchr::memchr2(b'\n', b'\r', &self.text[end..]);
        let line = [before.map_or(0, |at| at + 1), after.map_or(self.text.len(), |at| end + at)];
        if memchr::memchr2(b'\n', b'\r', &self.text[start..end]).is_none() {
            self.line.set(line);
        }
        line
    }

    fn windows(&self) -> Vec<[usize; 2]> {
        let Some(pass) = self.passes.last() else { return vec![[0, self.text.len()]] };
        let mut windows: Vec<[usize; 2]> = Vec::new();
        for segment in &pass.segments {
            let [start, end] = segment.decoded;
            let covered = windows.last().map_or(0, |last| last[1]);
            if end < covered && start >= windows.last().map_or(0, |last| last[0]) {
                continue;
            }
            let before = &self.text[..start];
            let from = memchr::memrchr_iter(b'\n', before).nth(AROUND).map_or(0, |at| at + 1);
            let after = memchr::memchr_iter(b'\n', &self.text[end..]).nth(AROUND);
            let to = after.map_or(self.text.len(), |at| end + at + 1);
            match windows.last_mut().filter(|last| last[1] >= from) {
                Some(last) => last[1] = last[1].max(to),
                None => windows.push([from, to]),
            }
        }
        windows
    }

    fn lines(&self, [start, end]: [usize; 2]) -> [usize; 4] {
        let end = end.min(self.original.len());
        let line = |at: usize| self.starts.partition_point(|start| *start <= at);
        let (first, last) = (line(start), line(end));
        [first, start - self.starts[first - 1] + 1, last, end - self.starts[last - 1]]
    }
}

fn trimmed(text: &[u8], [mut start, mut end]: [usize; 2]) -> [usize; 2] {
    while start < end && text[start] == b'\n' {
        start += 1;
    }
    while start < end && text[end - 1] == b'\n' {
        end -= 1;
    }
    [start, end]
}

fn overlaps(one: [usize; 4], other: [usize; 4]) -> bool {
    (one[0], one[1]) <= (other[2], other[3]) && (other[0], other[1]) <= (one[2], one[3])
}

fn compose(one: &mut Match, parts: &[Part], near: &[Vec<Rc<Match>>], page: &Page) -> bool {
    let mut fresh = page.passes.is_empty() || one.fresh;
    let mut close: Vec<Vec<Rc<Match>>> = Vec::new();
    for (part, found) in parts.iter().zip(near) {
        let mut kept = Vec::new();
        for other in found.iter().filter(|other| is_near(one, other, part)) {
            fresh |= other.fresh;
            if kept.len() < COMBINED {
                kept.push(other.clone());
            } else if fresh {
                break;
            }
        }
        if !part.optional && kept.is_empty() {
            return false;
        }
        close.push(kept);
    }
    let mut left = COMBINED;
    for kept in close.into_iter().rev() {
        let size = kept.len().max(1);
        one.parts.extend(kept.into_iter().take(left));
        left = left.div_ceil(size);
    }
    fresh
}

fn is_near(one: &Match, other: &Match, part: &Part) -> bool {
    let Some(lines) = part.lines else { return true };
    let line = other.lines[0];
    if line + lines < one.lines[0] || line > one.lines[2] + lines {
        return false;
    }
    if one.lines[0] != one.lines[2] || part.columns == 0 {
        return true;
    }
    let column = other.lines[1] - 1;
    column >= (one.lines[1] - 1).saturating_sub(part.columns)
        && column < one.lines[3] + part.columns
}
