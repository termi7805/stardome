mod calendar;
mod locks;
mod registry;
mod requirements;
mod setup;
mod similar;
mod sources;
mod texts;

use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::Limits;
use crate::content::{Change, RepoPath, Side, Version};
use crate::dependencies::declared::{self, Declared};
use crate::dependencies::kinds::{self, Kind, Reader, Role};
use crate::git::Repo;
use crate::module::{Finding, Location, Module, Report, Severity};
use crate::programs;
use crate::texts::{Lang, Problem};
use registry::{Asked, Client, Found, Mark, Trouble};
use requirements::Read;
use sources::Sources;

pub const NAME: &str = "stardome:packages";
const NPM: &str = "npm";
const PYPI: &str = "PyPI";
const CRATES: &str = "crates.io";
const PACKAGIST: &str = "Packagist";
const RULES: [&str; 3] = [
    "stardome:packages/nonexistent-package",
    "stardome:packages/recent-package",
    "stardome:packages/similar-name",
];
const RECENT: u64 = 30;
const SETTLED: u64 = 365;
const MOST_MANIFESTS: usize = 5000;

#[derive(Clone, Debug)]
pub struct Registries {
    pub address: String,
    pub home: PathBuf,
}

pub struct Packages {
    lang: Lang,
    place: Option<Place>,
}

struct Place {
    folder: PathBuf,
    git: Duration,
    registries: Option<Registries>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Kept {
    Elsewhere,
    OtherRegistry,
    MaybePrivate,
    Unclear,
    Unread,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Unread {
    NotUnderstood,
    OddName,
    NotAsked(Trouble),
}

enum Told<'a> {
    Absent { near: Option<&'a str> },
    Recent { days: u64, date: String },
    Similar { near: &'a str, since: Option<(u64, String)>, mark: Option<Mark> },
}

struct New {
    version: Arc<Version>,
    ecosystem: &'static str,
    name: String,
    wanted: Vec<String>,
}

#[derive(Default)]
struct View {
    new: Vec<New>,
    unread: BTreeMap<(RepoPath, Unread), BTreeSet<String>>,
    outside: BTreeSet<RepoPath>,
    texts: BTreeSet<RepoPath>,
}

#[derive(Default)]
struct Surroundings {
    sources: Sources,
    used: BTreeMap<&'static str, BTreeSet<String>>,
}

pub fn placed(
    modules: &[Arc<dyn Module>],
    folder: &Path,
    limits: &Limits,
    lang: Lang,
) -> Vec<Arc<dyn Module>> {
    let place = || Place {
        folder: folder.to_path_buf(),
        git: limits.git,
        registries: limits.registries.clone(),
    };
    let placed = |module: &Arc<dyn Module>| -> Arc<dyn Module> {
        match module.name() {
            NAME => Arc::new(Packages { lang, place: Some(place()) }),
            _ => module.clone(),
        }
    };
    modules.iter().map(placed).collect()
}

fn supported(path: &RepoPath) -> Option<(&'static str, Option<Reader>)> {
    let Kind { ecosystem, role } = kinds::of(path)?;
    match (ecosystem, role) {
        (NPM | PYPI | CRATES | PACKAGIST, Role::Manifest(Reader::Lines(_))) => {
            path.as_bytes().ends_with(b".in").then_some((ecosystem, None))
        }
        (NPM | PYPI | CRATES | PACKAGIST, Role::Manifest(reader)) => {
            Some((ecosystem, Some(reader)))
        }
        (PYPI, Role::Pins) => Some((ecosystem, None)),
        _ => None,
    }
}

fn read(path: &RepoPath, reader: Option<Reader>, bytes: &[u8]) -> Option<Read> {
    match reader {
        Some(reader) => declared::understood(reader, bytes).map(Read::List),
        None => requirements::read(path, bytes),
    }
}

fn list(path: &RepoPath, reader: Option<Reader>, bytes: &[u8]) -> Declared {
    match read(path, reader, bytes) {
        Some(Read::List(declared)) => declared,
        _ => Declared::default(),
    }
}

fn is_from_registry(ecosystem: &str, wanted: &str) -> bool {
    let wanted = match wanted.strip_prefix("npm:") {
        Some(real) => real.rfind('@').filter(|at| *at > 0).map_or("", |at| &real[at + 1..]),
        None => wanted,
    };
    let version = match ecosystem {
        PYPI => wanted.split(';').next().unwrap_or_default().split(" --").next(),
        _ => Some(wanted),
    };
    let version = version.unwrap_or_default();
    let is_place =
        version.contains([':', '/', '\\']) || ecosystem != PACKAGIST && version.contains('@');
    let is_file = [".tgz", ".tar", ".gz", ".whl", ".zip"].iter().any(|end| version.ends_with(end));
    version.is_ascii() && !is_place && !is_file
}

impl Packages {
    pub fn new(lang: Lang) -> Self {
        Self { lang, place: None }
    }

    fn look(&self, change: &Change) -> View {
        let mut view = View::default();
        let (mut old, mut gone) = (BTreeMap::new(), BTreeMap::new());
        for file in &change.files {
            let Some(version) = file.before.as_ref().filter(|version| !version.symlink) else {
                continue;
            };
            let Some((ecosystem, reader)) = supported(&version.path) else { continue };
            let declared = list(&version.path, reader, version.bytes());
            let names: &mut BTreeSet<String> = gone.entry(ecosystem).or_default();
            names.extend(declared.named.into_keys());
            old.insert(&version.path, declared.lines);
        }
        for file in &change.files {
            let Some(version) = &file.after else { continue };
            let path = &version.path;
            let Some((ecosystem, reader)) = supported(path) else {
                if asks_for_more(file.before.as_deref(), version) {
                    view.outside.insert(path.clone());
                }
                continue;
            };
            let declared = match read(path, reader, version.bytes()) {
                Some(Read::List(declared)) if !version.symlink => declared,
                Some(Read::Text { usual_name: false }) => {
                    view.texts.insert(path.clone());
                    continue;
                }
                _ => {
                    view.unread.entry((path.clone(), Unread::NotUnderstood)).or_default();
                    continue;
                }
            };
            if reader.is_none() {
                let known = old.get(path);
                let is_new = |line: &&String| known.is_none_or(|old| !old.contains_key(*line));
                let lines: BTreeSet<_> = declared.lines.keys().filter(is_new).cloned().collect();
                if !lines.is_empty() {
                    view.unread.insert((path.clone(), Unread::NotUnderstood), lines);
                }
            }
            for (name, wanted) in declared.named {
                if gone.get(ecosystem).is_some_and(|names| names.contains(&name)) {
                    continue;
                }
                view.new.push(New { version: version.clone(), ecosystem, name, wanted });
            }
        }
        view
    }

    fn surroundings(&self, place: &Place, changes: &[&Change]) -> Result<Surroundings, Problem> {
        let repo = Repo::find(&place.folder, place.git)?;
        let mut around = Surroundings::default();
        let sources = &mut around.sources;
        match &place.registries {
            Some(registries) => sources.look_at_home(&registries.home),
            None => {
                env::home_dir().iter().for_each(|home| sources.look_at_home(home));
                sources.look_at_system();
            }
        }
        let files = || changes.iter().flat_map(|change| &change.files);
        let (mut changed, mut touched) = (BTreeSet::new(), BTreeSet::new());
        for (version, is_before) in files().flat_map(|file| {
            let before = file.before.iter().map(|version| (version, true));
            before.chain(file.after.iter().map(|version| (version, false)))
        }) {
            touched.insert(version.path.clone());
            if let Some(path) = version.path.inside().filter(|path| sources::matters(path)) {
                sources.look_at_text(&repo.root.join(path), version.bytes(), is_before);
            }
            if let Some((ecosystem, reader)) = supported(&version.path) {
                let names = list(&version.path, reader, version.bytes()).elsewhere;
                names.iter().for_each(|name| sources.add(ecosystem, name));
                changed.insert(version.path.clone());
            }
        }
        for path in changes.iter().flat_map(|change| &change.skipped) {
            path.inside().iter().for_each(|path| sources.is_missing(path));
        }
        let folders: BTreeSet<_> =
            [repo.root.clone()]
                .into_iter()
                .chain(changed.iter().filter_map(|path| {
                    Some(repo.root.join(path.inside()?).parent()?.to_path_buf())
                }))
                .collect();
        folders.iter().for_each(|folder| sources.look_around(folder));
        let index = repo.index()?;
        let known = index.entries.into_keys().chain(index.conflicts);
        let known: BTreeSet<_> = known.chain(repo.untracked()?.files).collect();
        let mut count = 0;
        for path in known {
            let Some(place) = path.inside() else { continue };
            let kind = supported(&path).filter(|_| !changed.contains(&path));
            if kind.is_none() && !sources::matters(&place) {
                continue;
            }
            count += 1;
            if count > MOST_MANIFESTS {
                sources.unread.extend([NPM, PYPI, CRATES, PACKAGIST]);
                break;
            }
            let place = repo.root.join(place);
            if index.sparse.contains(&path) && place.symlink_metadata().is_err() {
                sources.is_missing(&place);
                continue;
            }
            sources.look_at_known(&place, !touched.contains(&path));
            let Some((ecosystem, reader)) = kind else { continue };
            let Some(bytes) = sources::bytes(&place) else { continue };
            let declared = list(&path, reader, &bytes);
            declared.elsewhere.iter().for_each(|name| sources.add(ecosystem, name));
            around.used.entry(ecosystem).or_default().extend(declared.named.into_keys());
        }
        let inside = folders.iter().flat_map(|folder| folder.ancestors());
        let inside: BTreeSet<_> = inside.filter(|folder| folder.starts_with(&repo.root)).collect();
        inside.into_iter().for_each(|folder| sources.look_at_locks(folder));
        sources.settle();
        Ok(around)
    }

    fn finding(&self, new: &New, near: Option<&str>, found: Option<&Found>) -> Option<Finding> {
        let since = match found {
            Some(Found::Since(day, _)) => {
                let days = calendar::today().saturating_sub(*day);
                Some((days, crate::dismissals::day(*day).to_string()))
            }
            _ => None,
        };
        let days = since.as_ref().map(|(days, _)| *days);
        let mark = match found {
            Some(Found::Since(_, mark)) => *mark,
            _ => None,
        };
        let (rule, severity, told) = match (found, near) {
            (Some(Found::Nothing), near) => (0, Severity::High, Told::Absent { near }),
            (_, Some(near)) => {
                let severity = match (days, mark) {
                    (Some(..RECENT), _) | (_, Some(Mark::Withdrawn)) => Severity::High,
                    (Some(SETTLED..), None) => Severity::Low,
                    _ => Severity::Medium,
                };
                (2, severity, Told::Similar { near, since, mark })
            }
            (_, None) => {
                let (days, date) = since.filter(|(days, _)| *days < RECENT)?;
                (1, Severity::Medium, Told::Recent { days, date })
            }
        };
        let (explanation, fix) = self.lang.package(new.ecosystem, &new.name, &told);
        let range = new.wanted.iter().map(String::as_str).chain([""]).find_map(|wanted| {
            crate::dependencies::place(&new.version, new.ecosystem, &new.name, wanted)
        });
        Some(Finding {
            rule: RULES[rule].to_string(),
            severity,
            location: Location { path: new.version.path.clone(), side: Side::After, range },
            explanation,
            fix,
            shown: None,
            was: None,
            same: None,
            context: None,
            detail: format!("{} {}", new.ecosystem, new.name),
        })
    }
}

fn asks_for_more(before: Option<&Version>, after: &Version) -> bool {
    let Some(kind) = kinds::of(&after.path) else { return false };
    match kind.role {
        Role::Manifest(reader) | Role::Direct(_, reader) => {
            let before = before.map(|before| declared::read(reader, before.bytes()));
            let after = declared::read(reader, after.bytes());
            !after.added(&before.unwrap_or_default()).is_empty()
        }
        Role::Lock(name) => name == "go.mod",
        Role::Unsupported => true,
        Role::Pins => false,
    }
}

impl Surroundings {
    fn why_kept(&self, new: &New) -> Option<Kept> {
        let New { ecosystem, name, wanted, .. } = new;
        let sources = &self.sources;
        let scope = name.split_once('/').map(|(scope, _)| scope.to_lowercase());
        let scope = scope.filter(|_| *ecosystem == NPM);
        let (listed, written): (Vec<_>, Vec<_>) =
            wanted.iter().partition(|wanted| *ecosystem == NPM && wanted.starts_with("catalog:"));
        let listed = listed.iter().flat_map(|_| match sources.catalogs.get(name) {
            Some(several) => several.iter().map(String::as_str).collect(),
            None => vec![""],
        });
        let listed: Vec<_> = listed.collect();
        let is_odd = |one: &&str| one.is_empty() || one.starts_with(['&', '*', '{', '|', '>']);
        let is_usual = |wanted: &str| is_from_registry(ecosystem, wanted);
        let is_alias = |one: &&str| one.starts_with("npm:");
        let has_own_registry = sources.closed.contains(ecosystem)
            || *ecosystem == PACKAGIST && sources.may_provide(name)
            || scope.as_ref().is_some_and(|scope| sources.scopes.contains(scope));
        if !written.iter().all(|one| is_usual(one)) || sources.has_elsewhere(ecosystem, name) {
            Some(Kept::Elsewhere)
        } else if listed.iter().any(|one| is_odd(one) && *one != "*" || is_alias(one)) {
            Some(Kept::Unclear)
        } else if !listed.iter().all(|one| is_usual(one)) {
            Some(Kept::Elsewhere)
        } else if has_own_registry {
            Some(Kept::OtherRegistry)
        } else if sources.unread.contains(ecosystem) {
            Some(Kept::Unread)
        } else if scope.is_some_and(|scope| !similar::is_public_scope(&scope)) {
            Some(Kept::MaybePrivate)
        } else {
            None
        }
    }
}

impl Module for Packages {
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
        let mut views: Vec<_> = changes
            .iter()
            .map(|change| if change.starting { View::default() } else { self.look(change) })
            .collect();
        let mut around = Surroundings::default();
        if views.iter().any(|view| !view.new.is_empty()) {
            let place = self.place.as_ref().ok_or_else(|| self.lang.no_place_to_ask())?;
            let read = self.surroundings(place, changes);
            around = read.map_err(|problem| self.lang.problem(&problem))?;
        }
        for view in &mut views {
            view.new.retain(|new| {
                let used = around.used.get(new.ecosystem);
                used.is_none_or(|used| !used.contains(&new.name))
            });
        }
        let mut asked = BTreeSet::<Asked>::new();
        for new in views.iter().flat_map(|view| &view.new) {
            let is_private = around.why_kept(new).is_some();
            let is_known = similar::is_known(new.ecosystem, &new.name);
            if !is_private && !is_known && registry::is_name(new.ecosystem, &new.name) {
                asked.insert((new.ecosystem, new.name.clone()));
            }
        }
        let asked: Vec<_> = asked.into_iter().collect();
        let mut found = BTreeMap::new();
        if let Some(place) = self.place.as_ref().filter(|_| !asked.is_empty()) {
            let root = crate::git::root(&place.folder).unwrap_or(&place.folder);
            let curl = programs::find("curl", root);
            let address = place.registries.as_ref().map(|registries| &registries.address[..]);
            found = Client { curl: curl.as_deref(), address }.ask(&asked, deadline);
        }
        Ok(views.into_iter().map(|view| self.report(view, &around, &found)).collect())
    }
}

impl Packages {
    fn report(
        &self,
        View { new, mut unread, outside, texts }: View,
        around: &Surroundings,
        found: &BTreeMap<Asked, Found>,
    ) -> Report {
        let mut report = Report::default();
        let mut kept = BTreeMap::<(Kept, &str), BTreeSet<String>>::new();
        for new in &new {
            let New { version, ecosystem, name, .. } = new;
            if similar::is_known(ecosystem, name) {
                continue;
            }
            let why = around.why_kept(new);
            if let Some(why) = why {
                kept.entry((why, ecosystem)).or_default().insert(name.clone());
            }
            if matches!(why, Some(Kept::Elsewhere | Kept::Unclear)) {
                continue;
            }
            let answer = found.get(&(*ecosystem, name.clone())).filter(|_| why.is_none());
            let trouble = match answer {
                Some(Found::Unknown(trouble)) => Some(Unread::NotAsked(trouble.clone())),
                None if why.is_none() => Some(Unread::OddName),
                _ => None,
            };
            if let Some(trouble) = trouble {
                let place = (version.path.clone(), trouble);
                unread.entry(place).or_default().insert(name.clone());
            }
            report.findings.extend(self.finding(new, similar::near(ecosystem, name), answer));
        }
        let unread = unread.into_iter();
        let told = unread.map(|((path, what), names)| (path, self.lang.not_asked(&what, &names)));
        report.unreviewed.extend(told);
        let told = kept
            .iter()
            .map(|((why, ecosystem), names)| self.lang.kept_private(*why, ecosystem, names));
        report.remarks.extend(told);
        if !outside.is_empty() {
            report.remarks.push(self.lang.other_kinds(&outside));
        }
        if !texts.is_empty() {
            report.remarks.push(self.lang.not_lists(&texts));
        }
        let mut asked = BTreeMap::<&str, usize>::new();
        for ((ecosystem, _), _) in found.iter().filter(|(_, found)| found.is_told()) {
            *asked.entry(registry::host(ecosystem)).or_default() += 1;
        }
        if !asked.is_empty() && !new.is_empty() {
            report.remarks.push(self.lang.were_asked(&asked));
        }
        report
    }
}
