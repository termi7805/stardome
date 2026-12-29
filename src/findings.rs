use std::cmp::Reverse;
use std::collections::{BTreeSet, HashMap, HashSet};
use std::ops::Range;

use sha2::{Digest, Sha256};

use crate::content::{Change, RepoPath, Side, Version};
use crate::dismissals::Dismissal;
use crate::module::{Finding, Location, Severity};
use crate::scope::hex;

const NEARBY: usize = 2048;
const WIDEST: usize = 16 << 10;

#[derive(Clone, Debug)]
pub struct Notice {
    pub module: String,
    pub finding: Finding,
    pub place: Option<Place>,
    pub fingerprint: String,
    pub new: Option<bool>,
    pub blocks_from: Option<Severity>,
    pub origin: Origin,
    pub seal: String,
    pub content: String,
    pub dismissal: Option<Dismissal>,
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
    pub fn is_dismissed(&self) -> bool {
        self.dismissal.as_ref().is_some_and(Dismissal::is_applied)
    }

    pub fn blocks(&self) -> bool {
        self.blocks_from.is_some_and(|least| self.finding.severity >= least)
            && self.new != Some(false)
            && !self.is_dismissed()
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
            let place = version.zip(range).map(|(version, range)| {
                let shown = finding.shown.filter(|at| range.contains(at)).unwrap_or(range.start);
                place(version, &(shown..range.end))
            });
            let anchor = anchor(&finding, version.map(|version| &**version));
            let (fingerprint, origin) = (String::new(), Origin::Current);
            let blocks_from = Some(Severity::High);
            Notice {
                module,
                finding,
                place,
                fingerprint,
                new: None,
                blocks_from,
                origin,
                seal: String::new(),
                content: String::new(),
                dismissal: None,
                anchor,
            }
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
    seal(&mut notices, change);
    notices
}

fn seal(notices: &mut [Notice], change: &Change) {
    let mut contents: HashMap<(Side, RepoPath), String> = HashMap::new();
    let mut twins: HashMap<(RepoPath, String, String), usize> = HashMap::new();
    let twin = |notice: &Notice| {
        let Finding { rule, location, .. } = &notice.finding;
        (location.path.clone(), rule.clone(), notice.seal.clone())
    };
    for notice in notices.iter_mut() {
        let Location { side, path, .. } = &notice.finding.location;
        let version = change.file(*side, path).and_then(|file| file.side(*side));
        let Some(version) = version else { continue };
        let content = contents.entry((*side, path.clone())).or_insert_with(|| content(version));
        notice.content = content.clone();
        notice.seal = own_seal(&notice.finding, version, content);
        *twins.entry(twin(notice)).or_default() += 1;
    }
    let mut seen: HashMap<_, usize> = HashMap::new();
    for notice in notices.iter_mut().filter(|notice| !notice.seal.is_empty()) {
        let key = twin(notice);
        let total = twins[&key];
        let number = seen.entry(key).or_default();
        *number += 1;
        notice.seal = digest(&[notice.seal.as_bytes(), format!("{number}/{total}").as_bytes()]);
    }
}

pub fn content(version: &Version) -> String {
    digest(&version.lines().map(|(_, line)| line).collect::<Vec<_>>())
}

fn own_seal(finding: &Finding, version: &Version, content: &str) -> String {
    let kind = format!("{:?} {}", finding.location.side, version.symlink);
    let mut parts = vec![kind.as_bytes(), finding.detail.as_bytes()];
    let length = version.bytes().len();
    let ranges = [(&finding.location.range, usize::MAX), (&finding.context, WIDEST)];
    for (range, widest) in ranges {
        match range {
            Some(range) if range.len() <= widest && range.end <= length => {
                parts.push(b"lines");
                parts.extend(lines(version, range).filter(|line| !line.is_empty()));
            }
            Some(_) => parts.push(content.as_bytes()),
            None => {}
        }
    }
    if finding.location.range.is_none() {
        parts.push(content.as_bytes());
    }
    digest(&parts)
}

fn lines<'a>(version: &'a Version, range: &Range<usize>) -> impl Iterator<Item = &'a [u8]> {
    let last = range.end.saturating_sub(1).max(range.start);
    let near = range.start.saturating_sub(NEARBY)..range.end + NEARBY;
    let lines = version.position(range.start).0..=version.position(last).0;
    lines.filter_map(|line| version.line_range(line)).map(move |line| {
        let start = line.start.max(near.start);
        let end = line.end.min(near.end).max(start);
        version.bytes()[start..end].trim_ascii()
    })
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
    let mut values: HashMap<_, Vec<_>> = HashMap::new();
    for old in known.into_iter().rev() {
        let Finding { rule, location, same: Some(same), severity, .. } = &old.finding else {
            continue;
        };
        values.entry((&location.path, rule, same)).or_default().push(*severity);
    }
    for notice in notices.iter_mut().filter(|notice| notice.new == Some(true)) {
        let Finding { rule, location, same: Some(same), severity, .. } = &notice.finding else {
            continue;
        };
        let file = change.file(location.side, &location.path);
        let origin = file.and_then(|file| file.before.as_ref()).map(|before| &before.path);
        let left = origin.and_then(|path| values.get_mut(&(path, rule, same)));
        let alike = left.and_then(|left| {
            let at = left.iter().position(|old| old >= severity)?;
            Some(left.remove(at))
        });
        if alike.is_some() {
            notice.new = Some(false);
        }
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
        let Notice { finding, fingerprint, new, .. } = notice;
        (finding.location.path.clone(), fingerprint.clone(), *new)
    };
    let mut known: HashMap<_, bool> = HashMap::new();
    for notice in notices.iter() {
        *known.entry(identity(notice)).or_insert(true) &= notice.is_dismissed();
    }
    let more = more.into_iter().filter(|notice| match known.get(&identity(notice)) {
        Some(only_dismissed) => *only_dismissed && !notice.is_dismissed(),
        None => true,
    });
    notices.extend(more.map(|notice| Notice { origin, ..notice }));
    notices.sort_by(|one, other| order(one).cmp(&order(other)));
}

pub fn group(
    notices: &mut Vec<Notice>,
    module: &str,
    also: impl Fn(&BTreeSet<RepoPath>) -> String,
) {
    let key = |notice: &Notice| (notice.finding.rule.clone(), notice.finding.detail.clone());
    let is_one = |notice: &Notice| notice.module == module && notice.new != Some(false);
    let worth =
        |notice: &Notice| (notice.is_dismissed(), notice.blocks(), notice.blocks_from.is_some());
    let mut groups: HashMap<_, Vec<usize>> = HashMap::new();
    for (index, notice) in notices.iter().enumerate().filter(|(_, notice)| is_one(notice)) {
        groups.entry(key(notice)).or_default().push(index);
    }
    let mut gone = HashSet::new();
    for group in groups.into_values().filter(|group| group.len() > 1) {
        let best = group.iter().copied().max_by_key(|at| (worth(&notices[*at]), Reverse(*at)));
        let Some(best) = best else { continue };
        let mine = notices[best].finding.location.path.clone();
        let others = group.iter().map(|at| notices[*at].finding.location.path.clone());
        let others: BTreeSet<_> = others.filter(|path| *path != mine).collect();
        if !others.is_empty() {
            notices[best].finding.explanation += &also(&others);
        }
        gone.extend(group.into_iter().filter(|at| *at != best));
    }
    let mut index = 0..;
    notices.retain(|_| index.next().is_none_or(|index| !gone.contains(&index)));
}

type Order<'a> = (&'a RepoPath, Side, Option<Place>, &'a str, &'a str, &'a str);

fn order(notice: &Notice) -> Order<'_> {
    let Finding { rule, location, explanation, .. } = &notice.finding;
    let whole_file = if location.range.is_none() { &explanation[..] } else { "" };
    (&location.path, location.side, notice.place, rule, whole_file, &notice.module)
}

pub fn place(version: &Version, range: &Range<usize>) -> Place {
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
            parts.extend(lines(version, range).filter(|line| !line.is_empty()));
        }
        (Some(version), None) => parts.push(version.bytes()),
        (None, _) => parts.push(finding.explanation.as_bytes()),
    }
    digest(&parts)
}

pub fn digest(parts: &[&[u8]]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    hex(&hasher.finalize()[..16])
}
