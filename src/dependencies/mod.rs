pub mod declared;
pub mod download;
pub mod kinds;
mod place;
mod scanner;
mod texts;
pub mod toolbox;
mod versions;

use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::Arc;
use std::time::Instant;

use crate::content::{Change, File, RepoPath, Side, Version};
use crate::module::{Finding, Location, Module, Need, Report, Severity};
use crate::texts::Lang;
use declared::{Declared, Wanted};
use kinds::{Kind, Reader, Role};
use place::Finder;
use scanner::{Answer, Flaw, Package, Staged};
use toolbox::{Data, Missing, Toolbox};

pub use kinds::ECOSYSTEMS;
pub use scanner::same_name;

pub const NAME: &str = "stardome:dependencies";
const RULES: [&str; 2] =
    ["stardome:dependencies/vulnerable-version", "stardome:dependencies/malicious-package"];
const MOST_FILES: usize = 500;
const MOST_FINDINGS: usize = 1000;
const EMPTY: usize = 30;
pub const OLD: u64 = 30;

pub struct Dependencies {
    lang: Lang,
    toolbox: Toolbox,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Unread {
    Link,
    NotText,
    Broken,
    Empty,
    TooManyFiles,
    TooManyFindings,
    Unsupported,
    Loose(Vec<String>),
    OnlyDirect,
    OldGo,
    NoLock,
    NotInLock(Vec<String>),
    Scanner(scanner::Trouble),
    NoData(String, Missing),
    NoSource(String),
    OldData(String, u64),
}

struct Told<'a> {
    package: &'a Package,
    flaws: Vec<&'a Flaw>,
    was_there: bool,
    malicious: bool,
    range: Option<(&'a str, bool)>,
}

struct Lock {
    version: Arc<Version>,
    kind: Kind,
    after: usize,
    before: Option<usize>,
}

struct Manifest {
    path: RepoPath,
    kind: Kind,
    added: Declared,
}

struct Asked {
    version: Arc<Version>,
    ecosystem: &'static str,
    wanted: Vec<Wanted>,
    after: usize,
    before: Option<usize>,
}

#[derive(Default)]
struct View {
    locks: Vec<Lock>,
    asked: Vec<Asked>,
    gone: Vec<usize>,
    manifests: Vec<Manifest>,
}

type Known<'a> = HashMap<(&'a str, Cow<'a, str>), Vec<&'a Flaw>>;

impl Dependencies {
    pub fn new(lang: Lang) -> Self {
        Self { lang, toolbox: Toolbox::system() }
    }

    fn look<'a>(
        &self,
        change: &'a Change,
        staged: &mut Vec<Staged<'a>>,
        unread: &mut Vec<(RepoPath, Unread)>,
    ) -> View {
        let mut view = View::default();
        for File { before, after, .. } in &change.files {
            let known = |version: &'a Option<Arc<Version>>| {
                version.as_ref().and_then(|version| Some((version, kinds::of(&version.path)?)))
            };
            let mut old = known(before).filter(|(version, _)| !version.symlink);
            if let Some((version, kind)) = known(after) {
                let path = &version.path;
                if version.symlink {
                    unread.push((path.clone(), Unread::Link));
                    continue;
                }
                let previous = old.filter(|(_, old)| *old == kind).map(|(old, _)| old.bytes());
                if let Some(name) = kind.staged() {
                    if view.locks.len() == MOST_FILES {
                        unread.push((path.clone(), Unread::TooManyFiles));
                        continue;
                    }
                    let text = match kind.role {
                        Role::Pins => match pins(version.bytes(), previous) {
                            Some((text, loose)) => {
                                if !loose.is_empty() {
                                    unread.push((path.clone(), Unread::Loose(loose)));
                                }
                                Cow::Owned(text.into_bytes())
                            }
                            None => {
                                unread.push((path.clone(), Unread::NotText));
                                continue;
                            }
                        },
                        _ => Cow::Borrowed(version.bytes()),
                    };
                    staged.push(Staged { name, text });
                    let after = staged.len() - 1;
                    let before = old
                        .take_if(|(_, old)| {
                            old.staged().is_some() && old.ecosystem == kind.ecosystem
                        })
                        .and_then(|(old, kind)| stage(old, kind, staged));
                    if name == "go.mod" && is_old_go(version.bytes()) {
                        unread.push((path.clone(), Unread::OldGo));
                    }
                    view.locks.push(Lock { version: version.clone(), kind, after, before });
                }
                match kind.role {
                    Role::Unsupported => unread.push((path.clone(), Unread::Unsupported)),
                    Role::Manifest(reader) | Role::Direct(_, reader) => {
                        let declared = declared::read(reader, version.bytes());
                        let before = previous.map(|bytes| declared::read(reader, bytes));
                        let added = declared.added(&before.unwrap_or_default());
                        if reader == Reader::Npm && view.asked.len() < MOST_FILES {
                            view.asked.extend(ask(version, previous, &added, staged));
                        }
                        if !added.is_empty() {
                            view.manifests.push(Manifest { path: path.clone(), kind, added });
                        }
                    }
                    Role::Lock(_) | Role::Pins => {}
                }
            }
            if let Some((version, kind)) = old {
                view.gone.extend(stage(version, kind, staged));
            }
        }
        view
    }

    fn judge(
        &self,
        view: &View,
        answer: &Answer,
        data: &BTreeMap<String, Result<Data, Missing>>,
        deadline: Instant,
        (report, unread): (&mut Report, &mut Vec<(RepoPath, Unread)>),
    ) -> Result<(), String> {
        let packages = |number: usize| answer.files[number].as_deref().unwrap_or_default();
        for lock in &view.locks {
            let path = &lock.version.path;
            let Some(found) = &answer.files[lock.after] else {
                unread.push((path.clone(), Unread::Broken));
                continue;
            };
            let is_whole = matches!(lock.kind.role, Role::Lock(_));
            if is_whole && found.is_empty() && lines_with_text(&lock.version) > EMPTY {
                unread.push((path.clone(), Unread::Empty));
            }
            let used: BTreeSet<_> = found.iter().map(|package| &package.ecosystem).collect();
            unread
                .extend(used.into_iter().filter_map(|one| Some((path.clone(), state(one, data)?))));
            let mut known = Known::new();
            let previous = lock.before.iter().chain(&view.gone);
            for package in previous.flat_map(|number| packages(*number)) {
                known.entry(key(package)).or_default().extend(&package.flaws);
            }
            let finder = Finder::new(&lock.version, lock.kind.ecosystem);
            let mut findings = Vec::new();
            for package in found.iter().filter(|package| !package.flaws.is_empty()) {
                if Instant::now() > deadline {
                    return Err(self.lang.out_of_time().to_string());
                }
                let place = finder.find(package);
                if place.as_ref().is_some_and(|place| finder.is_local(place)) {
                    continue;
                }
                let before = known.get(&key(package)).map(Vec::as_slice);
                let location = Location { path: path.clone(), side: Side::After, range: place };
                findings.extend(self.finding(package, before, location, None));
            }
            findings.sort_by_key(|finding| std::cmp::Reverse(finding.severity));
            if findings.len() > MOST_FINDINGS {
                findings.truncate(MOST_FINDINGS);
                unread.push((path.clone(), Unread::TooManyFindings));
            }
            report.findings.append(&mut findings);
        }
        for asked in &view.asked {
            let path = &asked.version.path;
            let Some(found) = &answer.files[asked.after] else { continue };
            let used: BTreeSet<_> = found.iter().map(|package| &package.ecosystem).collect();
            unread
                .extend(used.into_iter().filter_map(|one| Some((path.clone(), state(one, data)?))));
            let locks = view.locks.iter().filter(|lock| covers(lock, path, asked.ecosystem));
            let listed: BTreeSet<_> =
                locks.flat_map(|lock| packages(lock.after)).map(|one| &one.name).collect();
            let mut known = Known::new();
            for number in asked.before.iter().chain(&view.gone) {
                for package in packages(*number) {
                    known.entry(key(package)).or_default().extend(&package.flaws);
                }
            }
            let finder = Finder::new(&asked.version, asked.ecosystem);
            for package in found.iter().filter(|one| !listed.contains(&one.name)) {
                let wanted = asked.wanted.iter().find(|one| one.name == package.name);
                let Some(wanted) = wanted.filter(|_| !package.flaws.is_empty()) else { continue };
                if Instant::now() > deadline {
                    return Err(self.lang.out_of_time().to_string());
                }
                let place = [&wanted.written[..], ""].into_iter().find_map(|version| {
                    finder.find(&Package { version: version.to_string(), ..package.clone() })
                });
                let before = known.get(&key(package)).map(Vec::as_slice);
                let location = Location { path: path.clone(), side: Side::After, range: place };
                report.findings.extend(self.finding(package, before, location, Some(wanted)));
            }
        }
        Ok(())
    }

    fn finding(
        &self,
        package: &Package,
        before: Option<&[&Flaw]>,
        location: Location,
        wanted: Option<&Wanted>,
    ) -> Option<Finding> {
        let known = before.unwrap_or_default();
        let same = |one: &Flaw, other: &Flaw| !one.ids.is_disjoint(&other.ids);
        let is_new = |flaw: &&Flaw| !known.iter().any(|old| same(old, flaw));
        let mut flaws: Vec<_> = package.flaws.iter().filter(is_new).collect();
        let always = |flaw: &&Flaw| {
            wanted.is_none_or(|wanted| {
                let ends = flaw.fix.as_deref().zip(wanted.below.as_deref());
                let covers = |(fix, below)| versions::compare(fix, below) != Ordering::Less;
                wanted.is_exact || flaw.never_ends || ends.is_some_and(covers)
            })
        };
        let is_sure = flaws.iter().any(always);
        flaws.retain(|flaw| !is_sure || always(flaw));
        let worst = |flaws: &[&Flaw]| flaws.iter().map(|flaw| flaw.severity).max();
        let mut severity = worst(&flaws)?;
        let malicious = flaws.iter().any(|flaw| flaw.malicious);
        let mut fixed: Vec<&Flaw> = Vec::new();
        for old in known {
            let stays =
                package.flaws.iter().chain(fixed.iter().copied()).any(|flaw| same(old, flaw));
            if !stays {
                fixed.push(old);
            }
        }
        let improves = fixed.len() >= flaws.len() && worst(&fixed) >= Some(severity);
        if malicious {
            flaws.retain(|flaw| flaw.malicious);
        } else if improves || package.only_development {
            severity = severity.min(Severity::Medium);
        }
        if !is_sure {
            severity = severity.min(if malicious { Severity::Medium } else { Severity::Low });
        }
        flaws.sort_by(|one, other| {
            other.severity.cmp(&one.severity).then_with(|| one.shown.cmp(&other.shown))
        });
        let ids: BTreeSet<_> = flaws.iter().flat_map(|flaw| &flaw.ids).cloned().collect();
        let range = wanted.filter(|one| !one.is_exact).map(|one| (&one.written[..], is_sure));
        let told = Told { package, flaws, was_there: before.is_some(), malicious, range };
        let (explanation, fix) = self.lang.dependency(&told);
        Some(Finding {
            rule: RULES[usize::from(malicious)].to_string(),
            severity,
            location,
            explanation,
            fix,
            shown: None,
            was: None,
            same: None,
            context: None,
            detail: ids.into_iter().collect::<Vec<_>>().join(" "),
        })
    }
}

impl Module for Dependencies {
    fn name(&self) -> &str {
        NAME
    }

    fn rules(&self) -> &'static [&'static str] {
        &RULES
    }

    fn is_asleep(&self) -> bool {
        !self.toolbox.is_set_up()
    }

    fn waits_for(&self, change: &Change) -> Vec<(RepoPath, &'static str)> {
        let view = self.look(change, &mut Vec::new(), &mut Vec::new());
        let locks = view.locks.into_iter().map(|lock| (lock.version.path.clone(), lock.kind));
        let manifests = view.manifests.into_iter().map(|one| (one.path, one.kind));
        locks.chain(manifests).map(|(path, kind)| (path, kind.ecosystem)).collect()
    }

    fn needs(&self, kinds: &BTreeSet<&'static str>) -> Need {
        let kinds: Vec<_> = kinds.iter().copied().collect();
        let size = self.toolbox.missing_size(&kinds);
        Need { text: self.lang.waiting(&kinds, size), size, from: &toolbox::HOSTS }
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
        let mut staged = Vec::new();
        let mut views = Vec::new();
        for change in changes {
            let mut unread = Vec::new();
            let view = match change.starting {
                true => View::default(),
                false => self.look(change, &mut staged, &mut unread),
            };
            views.push((view, unread));
        }
        let nothing = views.iter().all(|(view, _)| view.locks.is_empty() && view.asked.is_empty());
        let answer = match nothing {
            true => Ok(Answer::default()),
            false => scanner::scan(&self.toolbox, &staged, deadline),
        };
        let mut data = BTreeMap::new();
        if let Ok(answer) = &answer {
            let packages = answer.files.iter().flatten().flatten();
            let used: BTreeSet<_> = packages.map(|package| &package.ecosystem).collect();
            for ecosystem in used.into_iter().filter(|one| scanner::has_data(one)) {
                let mut state = self.toolbox.data(ecosystem);
                if answer.without_data.contains(ecosystem) && state.is_ok() {
                    state = Err(Missing::Altered);
                }
                data.insert(ecosystem.clone(), state);
            }
        }
        let ages: Vec<_> =
            data.iter().filter_map(|(name, data)| Some((&name[..], data.as_ref().ok()?))).collect();
        let mut reports = Vec::new();
        for (view, mut unread) in views {
            let mut report = Report::default();
            match &answer {
                Ok(answer) => {
                    self.judge(&view, answer, &data, deadline, (&mut report, &mut unread))?;
                }
                Err(trouble) => unread.extend(
                    (view.locks.iter().map(|lock| &lock.version))
                        .chain(view.asked.iter().map(|asked| &asked.version))
                        .map(|version| (version.path.clone(), Unread::Scanner(trouble.clone()))),
                ),
            }
            unread.extend(uncovered(&view, answer.as_ref().ok()));
            if !(view.locks.is_empty() && view.asked.is_empty()) && !ages.is_empty() {
                report.remarks.push(self.lang.data_ages(&ages));
            }
            let told = unread.into_iter().map(|(path, what)| (path, self.lang.unread(&what)));
            report.unreviewed.extend(told);
            reports.push(report);
        }
        Ok(reports)
    }
}

pub fn ecosystem(path: &RepoPath) -> Option<&'static str> {
    kinds::of(path).map(|kind| kind.ecosystem).filter(|name| !name.is_empty())
}

pub fn place(version: &Version, ecosystem: &str, name: &str, wanted: &str) -> Option<Range<usize>> {
    let finder = Finder::new(version, ecosystem);
    let quoted = finder.find(&Package::named(ecosystem, &format!("\"{name}\""), wanted));
    quoted.or_else(|| finder.find(&Package::named(ecosystem, name, wanted)))
}

fn pins(bytes: &[u8], before: Option<&[u8]>) -> Option<(String, Vec<String>)> {
    let declared::Pinned { text, mut loose } = declared::pinned(str::from_utf8(bytes).ok()?);
    let known = before.and_then(|before| str::from_utf8(before).ok()).map(declared::pinned);
    if let Some(known) = known {
        loose.retain(|one| !known.loose.contains(one));
    }
    Some((text, loose))
}

fn stage<'a>(version: &'a Version, kind: Kind, staged: &mut Vec<Staged<'a>>) -> Option<usize> {
    let name = kind.staged()?;
    let text = match kind.role {
        Role::Pins => Cow::Owned(pins(version.bytes(), None)?.0.into_bytes()),
        _ => Cow::Borrowed(version.bytes()),
    };
    staged.push(Staged { name, text });
    Some(staged.len() - 1)
}

fn ask<'a>(
    version: &Arc<Version>,
    previous: Option<&[u8]>,
    added: &Declared,
    staged: &mut Vec<Staged<'a>>,
) -> Option<Asked> {
    let mut wanted = declared::wanted_versions(version.bytes());
    wanted.retain(|one| added.named.contains_key(&one.name));
    if wanted.is_empty() {
        return None;
    }
    let mut stage = |wanted: &[Wanted]| {
        let text = Cow::Owned(declared::as_lock(wanted).into_bytes());
        staged.push(Staged { name: "package-lock.json", text });
        staged.len() - 1
    };
    let after = stage(&wanted);
    let mut old = previous.map(declared::wanted_versions).unwrap_or_default();
    old.retain(|one| wanted.iter().any(|other| other.name == one.name));
    let before = (!old.is_empty()).then(|| stage(&old));
    Some(Asked { version: version.clone(), ecosystem: "npm", wanted, after, before })
}

fn state(ecosystem: &str, data: &BTreeMap<String, Result<Data, Missing>>) -> Option<Unread> {
    let name = ecosystem.to_string();
    match data.get(ecosystem) {
        Some(Ok(data)) if data.days() > OLD => Some(Unread::OldData(name, data.days())),
        Some(Ok(_)) => None,
        Some(Err(missing)) => Some(Unread::NoData(name, missing.clone())),
        None => Some(Unread::NoSource(name)),
    }
}

fn covers(lock: &Lock, manifest: &RepoPath, ecosystem: &str) -> bool {
    let is_right = match lock.kind.role {
        Role::Lock(_) => true,
        Role::Pins => manifest.as_bytes().ends_with(b".in"),
        _ => false,
    };
    let home = folder(&lock.version.path);
    let home = home.strip_suffix(b"gradle/").unwrap_or(home);
    is_right && lock.kind.ecosystem == ecosystem && folder(manifest).starts_with(home)
}

fn uncovered(view: &View, answer: Option<&Answer>) -> Vec<(RepoPath, Unread)> {
    let mut unread = Vec::new();
    for Manifest { path, kind, added } in &view.manifests {
        let covers = |lock: &&Lock| covers(lock, path, kind.ecosystem);
        let locks: Vec<_> = view.locks.iter().filter(covers).collect();
        if locks.is_empty() {
            let is_direct = matches!(kind.role, Role::Direct(..));
            let what = if is_direct { Unread::OnlyDirect } else { Unread::NoLock };
            unread.push((path.clone(), what));
            continue;
        }
        let Some(answer) = answer else { continue };
        let read: Option<Vec<_>> =
            locks.iter().map(|lock| answer.files[lock.after].as_ref()).collect();
        let Some(read) = read else { continue };
        let listed: BTreeSet<_> = read
            .into_iter()
            .flatten()
            .map(|one| scanner::plain(kind.ecosystem, &one.name))
            .collect();
        let missing = added.named.keys().filter(|name| !listed.contains(&name[..]));
        let missing: Vec<_> = missing.cloned().collect();
        if !missing.is_empty() {
            unread.push((path.clone(), Unread::NotInLock(missing)));
        }
    }
    unread
}

fn folder(path: &RepoPath) -> &[u8] {
    let path = path.as_bytes();
    &path[..path.iter().rposition(|byte| *byte == b'/').map_or(0, |at| at + 1)]
}

fn key(package: &Package) -> (&str, Cow<'_, str>) {
    (&package.ecosystem, scanner::plain(&package.ecosystem, &package.name))
}

fn lines_with_text(version: &Version) -> usize {
    version.lines().filter(|(_, line)| !line.trim_ascii().is_empty()).count()
}

fn is_old_go(bytes: &[u8]) -> bool {
    let text = String::from_utf8_lossy(bytes);
    let version = text.lines().find_map(|line| line.trim().strip_prefix("go "));
    let version = version.map_or("1.16", str::trim);
    versions::compare(version, "1.17") == Ordering::Less
}

#[cfg(test)]
mod tests;
