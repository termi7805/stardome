use std::collections::{HashMap, HashSet};
use std::ops::Range;

use sha2::{Digest, Sha256};

use crate::content::{Change, RepoPath, Side, Version};
use crate::module::{Finding, Location, Severity};
use crate::scope::hex;

const NEARBY: usize = 2048;

#[derive(Clone, Debug)]
pub struct Notice {
    pub module: String,
    pub finding: Finding,
    pub place: Option<Place>,
    pub fingerprint: String,
    pub new: Option<bool>,
    pub blocks_from: Option<Severity>,
    pub origin: Origin,
    anchor: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Current,
    Staged,
    NowIgnored,
    Ignored,
}

impl Notice {
    pub fn blocks(&self) -> bool {
        self.blocks_from.is_some_and(|least| self.finding.severity >= least)
            && self.new != Some(false)
            && self.origin != Origin::Ignored
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Place {
    pub start: (usize, usize),
    pub end: (usize, usize),
}

pub fn prepare(found: Vec<(String, Finding)>, change: &Change) -> Vec<Notice> {
    let mut notices: Vec<_> = found
        .into_iter()
        .map(|(module, mut finding)| {
            let location = &mut finding.location;
            let file = change.file(location.side, &location.path);
            let version = file.and_then(|file| file.side(location.side));
            location.range = location.range.take().filter(|range| {
                let length = version.map(|version| version.bytes().len());
                range.start <= range.end && length.is_some_and(|length| range.end <= length)
            });
            let range = location.range.clone();
            let place = version.zip(range).map(|(version, range)| place(version, &range));
            let anchor = anchor(&finding, version.map(|version| &**version));
            let (fingerprint, origin) = (String::new(), Origin::Current);
            let blocks_from = Some(Severity::High);
            Notice { module, finding, place, fingerprint, new: None, blocks_from, origin, anchor }
        })
        .collect();
    notices.sort_by(|one, other| {
        order(one).cmp(&order(other)).then(other.finding.severity.cmp(&one.finding.severity))
    });
    notices.dedup_by(|one, other| {
        let detail = |notice: &Notice| {
            let whole_file = notice.finding.location.range.is_none();
            whole_file.then(|| notice.finding.explanation.clone())
        };
        let spot = |notice: &Notice| {
            let Finding { rule, location, .. } = &notice.finding;
            (location.path.clone(), location.side, location.range.clone(), rule.clone())
        };
        spot(one) == spot(other) && detail(one) == detail(other)
    });
    let mut seen: HashMap<(RepoPath, String), usize> = HashMap::new();
    for notice in &mut notices {
        let key = (notice.finding.location.path.clone(), notice.anchor.clone());
        let count = seen.entry(key).or_default();
        notice.fingerprint = digest(&[notice.anchor.as_bytes(), count.to_string().as_bytes()]);
        *count += 1;
    }
    notices
}

pub fn mark_new(notices: &mut [Notice], before: &[Notice], change: &Change) {
    let mut known: Vec<_> = before.iter().collect();
    for notice in notices.iter_mut() {
        notice.new = Some(true);
    }
    let mut places: HashMap<_, Vec<usize>> = HashMap::new();
    for (index, old) in known.iter().enumerate().rev() {
        let Finding { rule, location, .. } = &old.finding;
        let start = location.range.as_ref().map(|range| range.start);
        places.entry((&location.path, rule, start)).or_default().push(index);
    }
    let mut followed = HashSet::new();
    for notice in notices.iter_mut().filter(|notice| notice.finding.was.is_some()) {
        let Finding { rule, location, was, .. } = &notice.finding;
        let file = change.file(location.side, &location.path);
        let origin = file.and_then(|file| file.before.as_ref()).map(|before| &before.path);
        let old = origin.and_then(|path| places.get_mut(&(path, rule, *was))?.pop());
        if let Some(old) = old {
            followed.insert(old);
            notice.new = Some(false);
        }
    }
    let mut index = 0..;
    known.retain(|_| index.next().is_none_or(|index| !followed.contains(&index)));
    for closeness in [Closeness::Line, Closeness::File, Closeness::Anywhere] {
        let mut places: HashMap<_, Vec<_>> = HashMap::new();
        for old in known.drain(..).rev() {
            let line = old.place.map(|place| place.start.0);
            let origin = Some((&old.finding.location.path, line));
            places.entry(closeness.key(&old.anchor, origin)).or_default().push(old);
        }
        for notice in notices.iter_mut().filter(|notice| notice.new == Some(true)) {
            let Location { side, path, .. } = &notice.finding.location;
            let file = change.file(*side, path);
            let origin = file.and_then(|file| {
                let line = notice.place.and_then(|place| file.line_before(place.start.0));
                file.before.as_ref().map(|before| (&before.path, line))
            });
            let key = closeness.key(&notice.anchor, origin);
            if key.is_some() && places.get_mut(&key).and_then(Vec::pop).is_some() {
                notice.new = Some(false);
            }
        }
        known = places.into_values().flatten().collect();
        known.sort_by(|one, other| order(one).cmp(&order(other)));
    }
}

#[derive(Clone, Copy)]
enum Closeness {
    Line,
    File,
    Anywhere,
}

type Key<'a> = (&'a str, Option<&'a RepoPath>, Option<usize>);

impl Closeness {
    fn key<'a>(
        self,
        anchor: &'a str,
        origin: Option<(&'a RepoPath, Option<usize>)>,
    ) -> Option<Key<'a>> {
        match (self, origin) {
            (Self::Line, Some((path, Some(line)))) => Some((anchor, Some(path), Some(line))),
            (Self::File, Some((path, _))) => Some((anchor, Some(path), None)),
            (Self::Anywhere, _) => Some((anchor, None, None)),
            _ => None,
        }
    }
}

pub fn add(notices: &mut Vec<Notice>, more: Vec<Notice>, origin: Origin) {
    let identity = |notice: &Notice| {
        (notice.finding.location.path.clone(), notice.fingerprint.clone(), notice.new)
    };
    let known: HashSet<_> = notices.iter().map(identity).collect();
    let more = more.into_iter().filter(|notice| !known.contains(&identity(notice)));
    notices.extend(more.map(|notice| Notice { origin, ..notice }));
    notices.sort_by(|one, other| order(one).cmp(&order(other)));
}

type Order<'a> = (&'a RepoPath, Side, Option<Place>, &'a str, &'a str, &'a str);

fn order(notice: &Notice) -> Order<'_> {
    let Finding { rule, location, explanation, .. } = &notice.finding;
    let whole_file = if location.range.is_none() { &explanation[..] } else { "" };
    (&location.path, location.side, notice.place, rule, whole_file, &notice.module)
}

fn place(version: &Version, range: &Range<usize>) -> Place {
    Place { start: version.position(range.start), end: version.position(range.end) }
}

fn anchor(finding: &Finding, version: Option<&Version>) -> String {
    let side = match finding.location.side {
        Side::Before => "before",
        Side::After => "after",
    };
    let mut parts = vec![finding.rule.as_bytes(), side.as_bytes()];
    match (version, &finding.location.range) {
        (Some(version), Some(range)) => {
            let last = range.end.saturating_sub(1).max(range.start);
            let lines = version.position(range.start).0..=version.position(last).0;
            let lines = lines.filter_map(|line| version.line_range(line)).map(|line| {
                let start = line.start.max(range.start.saturating_sub(NEARBY));
                let end = line.end.min(range.end + NEARBY).max(start);
                version.bytes()[start..end].trim_ascii()
            });
            parts.extend(lines.filter(|line| !line.is_empty()));
        }
        (Some(version), None) => parts.push(version.bytes()),
        (None, _) => parts.push(finding.explanation.as_bytes()),
    }
    digest(&parts)
}

fn digest(parts: &[&[u8]]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    hex(&hasher.finalize()[..16])
}
