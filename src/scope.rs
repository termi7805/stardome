use std::collections::hash_map::DefaultHasher;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::fs;
use std::hash::{Hash, Hasher};
use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;

use sha1::Sha1;
use sha2::{Digest, Sha256};

use crate::config::personal::Personal;
use crate::config::{self, Applied, Source, Written, Wrong};
use crate::content::{Change, Content, File, RepoPath, Version};
use crate::dismissals::{self, Dismissals};
use crate::git::{Entry, Kind, Repo};
use crate::ignored;
use crate::module::Module;
use crate::temporary::Temporary;
use crate::texts::{Problem, Reason};
use crate::{Limits, clean};

const COMPARISONS: usize = 100_000_000;

type Tree = BTreeMap<RepoPath, Entry>;

pub enum Request {
    Everything,
    Changes { base: Option<OsString> },
}

pub struct Base {
    pub name: String,
    pub commit: String,
    tip: String,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Unreviewed {
    pub path: Option<RepoPath>,
    pub reason: Reason,
}

pub struct Scope {
    pub only_changes: bool,
    pub base: Option<Base>,
    pub worktree: Change,
    pub index: Option<Change>,
    pub now_ignored: Change,
    pub ignored: Change,
    pub unreviewed: BTreeSet<Unreviewed>,
}

impl Scope {
    pub fn files(&self) -> usize {
        self.worktree.files.len() + self.now_ignored.files.len() + self.ignored.files.len()
    }
}

enum Disk {
    Missing,
    Held { symlink: bool, content: Arc<Content> },
    Large { ids: [String; 2], sha256: String },
    Unread(Reason),
}

enum Now {
    Nothing,
    Read { symlink: bool, content: Arc<Content> },
    Stored(Entry),
    Large { sha256: String },
}

struct Pair {
    path: RepoPath,
    before: Option<Entry>,
    now: Now,
}

struct Collector<'a> {
    repo: &'a Repo,
    limits: &'a Limits,
    used: u64,
    unreviewed: BTreeSet<Unreviewed>,
}

pub struct Collected {
    pub scope: Scope,
    pub config: Applied,
    pub dismissals: Dismissals,
}

pub struct Kept {
    pub source: Source,
    pub accepted: Result<Option<Vec<u8>>, Wrong>,
    pub folder: Result<Option<Vec<u8>>, Wrong>,
    pub same: bool,
    pub tip: Option<String>,
}

impl Kept {
    pub fn base(&self) -> Option<String> {
        match &self.source {
            Source::Base(name) => Some(clean::text(name)),
            Source::Folder | Source::NoCommits => None,
        }
    }
}

pub fn in_folder(
    repo: &Repo,
    limits: &Limits,
    file: &str,
    largest: u64,
) -> Result<Option<Vec<u8>>, Wrong> {
    Collector::new(repo, limits).in_folder(file, largest)
}

pub fn kept(repo: &Repo, limits: &Limits, file: &str, largest: u64) -> Result<Kept, Problem> {
    let collector = Collector::new(repo, limits);
    let Written { source, text, other_in_folder, tip } =
        collector.written((file, largest), false, None)?;
    let folder = collector.in_folder(file, largest);
    Ok(Kept { source, accepted: text, folder, same: !other_in_folder, tip })
}

pub enum Obstacle {
    Problem(Problem),
    Link(RepoPath),
    Unread(RepoPath, Reason),
    TooMany(usize),
    TooLarge(u64),
}

type Pieces = Vec<(RepoPath, Vec<u8>)>;

pub fn pieces(
    repo: &Repo,
    limits: &Limits,
    tip: Option<&str>,
    (most, largest): (usize, u64),
    wants: impl Fn(&RepoPath) -> bool,
) -> Result<Pieces, Obstacle> {
    let too_many = |count: usize| if count > most { Err(Obstacle::TooMany(most)) } else { Ok(()) };
    let mut pieces = Vec::new();
    let Some(tip) = tip else {
        let known = repo.index().map_err(Obstacle::Problem)?.entries.into_keys();
        let more = repo.untracked().map_err(Obstacle::Problem)?.files;
        let paths: BTreeSet<_> = known.chain(more).filter(wants).collect();
        too_many(paths.len())?;
        let (collector, mut total) = (Collector::new(repo, limits), 0);
        for path in paths {
            match collector.read(&path, false) {
                Disk::Missing => {}
                Disk::Held { symlink: true, .. } => return Err(Obstacle::Link(path)),
                Disk::Held { content, .. } => {
                    total += content.bytes.len() as u64;
                    if total > largest {
                        return Err(Obstacle::TooLarge(largest));
                    }
                    pieces.push((path, content.bytes.clone()));
                }
                Disk::Large { .. } => return Err(Obstacle::TooLarge(limits.file)),
                Disk::Unread(reason) => return Err(Obstacle::Unread(path, reason)),
            }
        }
        return Ok(pieces);
    };
    let tree = repo.tree(tip).map_err(Obstacle::Problem)?;
    let wanted: Vec<_> = tree.into_iter().filter(|(path, _)| wants(path)).collect();
    too_many(wanted.len())?;
    let odd = wanted.iter().find(|(path, one)| one.kind != Kind::File || path.inside().is_none());
    if let Some((path, _)) = odd {
        return Err(Obstacle::Link(path.clone()));
    }
    let ids: BTreeSet<_> = wanted.iter().map(|(_, one)| one.id.clone()).collect();
    let sizes = repo.sizes(&ids).map_err(Obstacle::Problem)?;
    let size = |entry: &Entry| sizes.get(&entry.id).copied();
    if let Some((path, _)) = wanted.iter().find(|(_, one)| size(one).is_none()) {
        return Err(Obstacle::Unread(path.clone(), Reason::NotInClone));
    }
    if wanted.iter().filter_map(|(_, one)| size(one)).sum::<u64>() > largest {
        return Err(Obstacle::TooLarge(largest));
    }
    let blobs = repo.blobs(&ids.into_iter().collect::<Vec<_>>()).map_err(Obstacle::Problem)?;
    let read = wanted.into_iter().map(|(path, one)| {
        let bytes = blobs.get(&one.id).cloned();
        bytes.map(|bytes| (path.clone(), bytes)).ok_or(Obstacle::Unread(path, Reason::NotInClone))
    });
    read.collect()
}

pub fn collect(
    folder: &Path,
    request: &Request,
    modules: &[Arc<dyn Module>],
    limits: &Limits,
) -> Result<Collected, Problem> {
    let repo = Repo::find(folder, limits.git)?;
    let (only_changes, base) = match request {
        Request::Everything => (false, None),
        Request::Changes { base } => (true, find_base(&repo, base.as_deref())?),
    };
    let tree = match &base {
        Some(base) => repo.tree(&base.commit)?,
        None => Tree::new(),
    };
    let mut collector = Collector::new(&repo, limits);
    let mut scope = compare(&mut collector, &tree)?;
    let written = |file| collector.written(file, only_changes, base.as_ref());
    let personal = Personal::read(limits.defaults.as_deref(), modules);
    let config = Applied::new(written((config::FILE, config::LARGEST))?, personal, modules);
    let accepted = written((dismissals::FILE, dismissals::LARGEST))?;
    let proposed = collector.in_folder(dismissals::FILE, dismissals::LARGEST);
    let dismissals = Dismissals::new(accepted, proposed, &repo);
    let [now_ignored, ignored] = collector.ignored(only_changes.then_some(&tree))?;
    scope.now_ignored = now_ignored;
    scope.ignored = ignored;
    scope.ignored.undated = true;
    scope.unreviewed.append(&mut collector.unreviewed);
    scope.only_changes = only_changes;
    scope.base = base;
    Ok(Collected { scope, config, dismissals })
}

fn find_base(repo: &Repo, asked: Option<&OsStr>) -> Result<Option<Base>, Problem> {
    let head = repo.commit(OsStr::new("HEAD"))?;
    if head.is_none() && repo.target("HEAD")?.is_none() {
        return Err(Problem::BrokenHead);
    }
    let (name, tip) = match (asked, &head) {
        (Some(asked), _) => {
            let name = asked.to_string_lossy().into_owned();
            match repo.commit(asked)? {
                Some(tip) => (name, tip),
                None => return Err(Problem::UnknownBase(name)),
            }
        }
        (None, None) => return Ok(None),
        (None, Some(_)) => guess_base(repo)?,
    };
    let Some(head) = head else { return Ok(Some(Base { name, commit: tip.clone(), tip })) };
    match repo.common(&head, &tip)? {
        Some(commit) => Ok(Some(Base { name, commit, tip })),
        None => Err(Problem::NothingInCommon { base: name, shallow: repo.is_shallow()? }),
    }
}

pub fn guess_base(repo: &Repo) -> Result<(String, String), Problem> {
    let declared = repo.target("refs/remotes/origin/HEAD")?;
    let levels = [
        declared.into_iter().collect(),
        ["main", "master"].map(|name| format!("refs/remotes/origin/{name}")).to_vec(),
        ["main", "master"].map(|name| format!("refs/heads/{name}")).to_vec(),
    ];
    for level in levels {
        let mut found = Vec::new();
        for name in level {
            if let Some(commit) = repo.commit(OsStr::new(&name))? {
                let short = name.trim_start_matches("refs/").trim_start_matches("heads/");
                found.push((short.trim_start_matches("remotes/").to_string(), commit));
            }
        }
        match found.len() {
            0 => {}
            1 => return Ok(found.remove(0)),
            _ => return Err(Problem::SeveralBases(found.into_iter().map(|base| base.0).collect())),
        }
    }
    Err(Problem::NoBase)
}

fn compare(collector: &mut Collector, base: &Tree) -> Result<Scope, Problem> {
    let (repo, limits) = (collector.repo, collector.limits);
    let index = repo.index()?;
    let untracked = repo.untracked()?;
    collector.skip_repositories(untracked.repositories)?;
    for warning in untracked.warnings {
        collector.unreviewed.insert(Unreviewed { path: None, reason: Reason::Git(warning) });
    }

    let paths: BTreeSet<_> = base
        .keys()
        .chain(index.entries.keys())
        .chain(&index.conflicts)
        .chain(&untracked.files)
        .collect();
    let (mut worktree, mut staged, mut diverged) = (Vec::new(), Vec::new(), BTreeSet::new());
    for path in paths {
        let (before, indexed) = (base.get(path), index.entries.get(path));
        let submodule = |entry: &Option<&Entry>| entry.is_some_and(|e| e.kind == Kind::Submodule);
        let moved =
            || before != indexed || indexed.is_some_and(|entry| collector.has_moved(path, entry));
        if (submodule(&before) || submodule(&indexed)) && moved() {
            collector.skip(path.clone(), Reason::Submodule);
        }
        let before = before.filter(|entry| entry.kind != Kind::Submodule);
        let tracked = indexed.is_some() || index.conflicts.contains(path);
        let disk = match submodule(&indexed) {
            false if tracked || untracked.files.contains(path) => {
                collector.read(path, before.or(indexed).is_some())
            }
            _ => Disk::Missing,
        };
        let indexed = indexed.filter(|entry| entry.kind != Kind::Submodule);
        let absent_by_choice = matches!(disk, Disk::Missing) && index.sparse.contains(path);
        let is = |entry: Option<&Entry>| match entry {
            Some(entry) => disk.is(entry),
            None => matches!(disk, Disk::Missing),
        };
        if before != indexed && !index.conflicts.contains(path) {
            let now = indexed.cloned().map_or(Now::Nothing, Now::Stored);
            staged.push(Pair { path: path.clone(), before: before.cloned(), now });
            if !is(indexed) && !absent_by_choice {
                diverged.insert(path.clone());
            }
        }
        let unchanged = if absent_by_choice { before == indexed } else { is(before) };
        if unchanged {
            continue;
        }
        let now = match disk {
            Disk::Missing if absent_by_choice => indexed.cloned().map_or(Now::Nothing, Now::Stored),
            Disk::Missing => Now::Nothing,
            Disk::Held { symlink, content } => {
                if !collector.reserve(content.weight()) {
                    collector.skip(path.clone(), Reason::TotalLimit(limits.total));
                    continue;
                }
                Now::Read { symlink, content }
            }
            Disk::Large { sha256, .. } => Now::Large { sha256 },
            Disk::Unread(reason) => {
                collector.skip(path.clone(), reason);
                continue;
            }
        };
        worktree.push(Pair { path: path.clone(), before: before.cloned(), now });
    }
    if base.is_empty() {
        staged.retain(|pair| diverged.contains(&pair.path));
    }

    let staged = if diverged.is_empty() { Vec::new() } else { staged };
    let blobs = collector.load(worktree.iter().chain(&staged))?;
    let mut worktree = collector.change(worktree, &blobs);
    let mut index = collector.change(staged, &blobs);
    let skipped = collector.unreviewed.iter().filter_map(|item| item.path.clone());
    worktree.skipped = skipped.collect();
    index.skipped = worktree.skipped.clone();
    Ok(Scope {
        only_changes: false,
        base: None,
        worktree,
        index: (!index.files.is_empty()).then_some(index),
        now_ignored: Change::default(),
        ignored: Change::default(),
        unreviewed: std::mem::take(&mut collector.unreviewed),
    })
}

impl Disk {
    fn is(&self, entry: &Entry) -> bool {
        match self {
            Self::Held { symlink, content } => {
                let same_kind = *symlink == (entry.kind == Kind::Symlink) || cfg!(windows);
                same_kind && has_id(&content.bytes, &entry.id)
            }
            Self::Large { ids, .. } => ids.contains(&entry.id),
            Self::Missing | Self::Unread(_) => false,
        }
    }
}

impl<'a> Collector<'a> {
    fn new(repo: &'a Repo, limits: &'a Limits) -> Self {
        Self { repo, limits, used: 0, unreviewed: BTreeSet::new() }
    }

    fn written(
        &self,
        (file, largest): (&str, u64),
        only_changes: bool,
        base: Option<&Base>,
    ) -> Result<Written, Problem> {
        let (name, tip) = match base {
            Some(base) => (base.name.clone(), base.tip.clone()),
            None if only_changes => {
                return Ok(Written {
                    source: Source::NoCommits,
                    text: Ok(None),
                    other_in_folder: false,
                    tip: None,
                });
            }
            None => match guess_base(self.repo) {
                Ok(found) => found,
                Err(Problem::NoBase | Problem::SeveralBases(_)) => {
                    return Ok(Written {
                        source: Source::Folder,
                        text: self.in_folder(file, largest),
                        other_in_folder: false,
                        tip: None,
                    });
                }
                Err(problem) => return Err(problem),
            },
        };
        let entry = self.repo.entry(&tip, file)?;
        let disk = self.read(&RepoPath::new(file), true);
        let same = match &entry {
            Some(entry) => disk.is(entry),
            None => matches!(disk, Disk::Missing),
        };
        let text = match entry {
            None => Ok(None),
            Some(entry) => self.in_base(entry, largest)?.map(Some),
        };
        let other_in_folder = !only_changes && !same;
        Ok(Written { source: Source::Base(name), text, other_in_folder, tip: Some(tip) })
    }

    fn in_base(&self, entry: Entry, largest: u64) -> Result<Result<Vec<u8>, Wrong>, Problem> {
        let unread = |reason| Ok(Err(Wrong::Unread(Box::new(reason))));
        match entry.kind {
            Kind::File => {}
            Kind::Symlink => return Ok(Err(Wrong::Link)),
            Kind::Submodule | Kind::Folder => return unread(Reason::NotAFile),
        }
        match self.repo.sizes(&BTreeSet::from([entry.id.clone()]))?.get(&entry.id) {
            None => return unread(Reason::NotInClone),
            Some(size) if *size > largest => {
                return unread(Reason::TooLarge(largest));
            }
            Some(_) => {}
        }
        let mut blobs = self.repo.blobs(std::slice::from_ref(&entry.id))?;
        blobs.remove(&entry.id).map_or_else(|| unread(Reason::NotInClone), |bytes| Ok(Ok(bytes)))
    }

    fn in_folder(&self, file: &str, largest: u64) -> Result<Option<Vec<u8>>, Wrong> {
        match self.read(&RepoPath::new(file), false) {
            Disk::Missing => Ok(None),
            Disk::Held { symlink: true, .. } => Err(Wrong::Link),
            Disk::Held { content, .. } => Ok(Some(content.bytes.clone())),
            Disk::Large { .. } | Disk::Unread(Reason::TooLarge(_)) => {
                Err(Wrong::Unread(Box::new(Reason::TooLarge(largest))))
            }
            Disk::Unread(reason) => Err(Wrong::Unread(Box::new(reason))),
        }
    }

    fn skip_repositories(&mut self, repositories: Vec<RepoPath>) -> Result<(), Problem> {
        if repositories.is_empty() {
            return Ok(());
        }
        let worktrees = self.repo.worktrees()?;
        for path in repositories {
            let folder = path.inside().map(|path| self.repo.root.join(path).canonicalize());
            if !folder.is_some_and(|folder| folder.is_ok_and(|f| worktrees.contains(&f))) {
                self.skip(path, Reason::OtherRepository);
            }
        }
        Ok(())
    }

    fn ignored(&mut self, base: Option<&Tree>) -> Result<[Change; 2], Problem> {
        let found = ignored::find(self.repo, self.limits.ignored)?;
        self.skip_repositories(found.repositories)?;
        for (path, reason) in found.unread {
            self.skip(path, reason);
        }
        let hidden = match base {
            Some(base) => self.hidden_by_the_change(base, &found.files)?,
            None => BTreeSet::new(),
        };
        let (mut now_ignored, mut ignored) = (Vec::new(), Vec::new());
        for path in found.files {
            let before = base.and_then(|base| base.get(&path));
            let before = before.filter(|entry| entry.kind != Kind::Submodule).cloned();
            match self.read(&path, false) {
                Disk::Held { content, .. } if !self.reserve(content.weight()) => {
                    self.skip(path, Reason::TotalLimit(self.limits.total));
                }
                Disk::Held { symlink, content } => {
                    let is_new = before.is_some() || hidden.contains(&path);
                    let group = if is_new { &mut now_ignored } else { &mut ignored };
                    group.push(Pair { path, before, now: Now::Read { symlink, content } });
                }
                Disk::Unread(reason) => self.skip(path, reason),
                Disk::Missing | Disk::Large { .. } => {}
            }
        }
        let blobs = self.load(now_ignored.iter())?;
        Ok([self.change(now_ignored, &blobs), self.change(ignored, &blobs)])
    }

    fn hidden_by_the_change(
        &self,
        base: &Tree,
        paths: &BTreeSet<RepoPath>,
    ) -> Result<BTreeSet<RepoPath>, Problem> {
        let guides = ignored::guides(paths);
        let (kept, others): (BTreeSet<_>, BTreeSet<_>) =
            guides.into_iter().partition(|path| base.contains_key(path));
        let undated = self.repo.ignores(&others)?;
        let is_same = |path: &RepoPath| match (base.get(path), self.read(path, false)) {
            (None, disk) => matches!(disk, Disk::Missing) || undated.contains(path),
            (Some(entry), disk) => disk.is(entry),
        };
        if kept.iter().chain(&others).all(is_same) {
            return Ok(BTreeSet::new());
        }
        let ids: BTreeMap<_, _> =
            kept.iter().filter_map(|path| Some((path, &base.get(path)?.id))).collect();
        let mut sizes = self.repo.sizes(&ids.values().map(|id| id.to_string()).collect())?;
        sizes.retain(|_, size| *size <= self.limits.file);
        let texts = self.repo.blobs(&sizes.into_keys().collect::<Vec<_>>())?;
        let mut files: Vec<_> =
            ids.into_iter().filter_map(|(path, id)| Some((path, &texts.get(id)?[..]))).collect();
        let current: Vec<_> = undated.iter().map(|path| (path, self.read(path, false))).collect();
        for (path, disk) in &current {
            if let Disk::Held { symlink: false, content } = disk {
                files.push((path, &content.bytes));
            }
        }
        let rules =
            Temporary::write(&files).map_err(|error| Problem::Temporary(error.to_string()))?;
        let before = self.repo.ignores_with_rules_in(rules.folder(), paths)?;
        Ok(paths.difference(&before).cloned().collect())
    }

    fn skip(&mut self, path: RepoPath, reason: Reason) {
        self.unreviewed.insert(Unreviewed { path: Some(path), reason });
    }

    fn reserve(&mut self, weight: u64) -> bool {
        let fits = self.used + weight <= self.limits.total;
        if fits {
            self.used += weight;
        }
        fits
    }

    fn read(&self, path: &RepoPath, has_versions: bool) -> Disk {
        let Some(relative) = path.inside() else { return Disk::Unread(Reason::UnsafeName) };
        let mut folder = self.repo.root.clone();
        for part in relative.parent().into_iter().flat_map(Path::components) {
            folder.push(part);
            match folder.symlink_metadata() {
                Ok(data) if data.is_dir() => {}
                Err(error) if is_absent(&error) => return Disk::Missing,
                Err(error) => return Disk::Unread(Reason::Unreadable(error.to_string())),
                Ok(_) => return Disk::Missing,
            }
        }
        let full = self.repo.root.join(relative);
        let data = match full.symlink_metadata() {
            Ok(data) => data,
            Err(error) if is_absent(&error) => return Disk::Missing,
            Err(error) => return Disk::Unread(Reason::Unreadable(error.to_string())),
        };
        let read = if data.is_dir() {
            return Disk::Missing;
        } else if data.is_symlink() {
            fs::read_link(&full).map(|target| Disk::Held {
                symlink: true,
                content: Arc::new(Content::new(link_bytes(&target))),
            })
        } else if data.is_file() && data.len() > self.limits.file && !has_versions {
            return Disk::Unread(Reason::TooLarge(self.limits.file));
        } else if data.is_file() {
            self.read_file(&full, data.len())
        } else {
            return Disk::Unread(Reason::NotAFile);
        };
        read.unwrap_or_else(|error| Disk::Unread(Reason::Unreadable(error.to_string())))
    }

    fn read_file(&self, path: &Path, size: u64) -> io::Result<Disk> {
        let mut file = fs::File::open(path)?;
        if size > self.limits.file {
            return measure(&mut file, size);
        }
        let mut bytes = Vec::new();
        file.take(self.limits.file + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > self.limits.file {
            return Ok(Disk::Unread(Reason::TooLarge(self.limits.file)));
        }
        Ok(Disk::Held { symlink: false, content: Arc::new(Content::new(bytes)) })
    }

    fn has_moved(&self, path: &RepoPath, entry: &Entry) -> bool {
        let Some(relative) = path.inside() else { return true };
        let mut folder = self.repo.root.clone();
        for part in relative.components() {
            folder.push(part);
            match folder.symlink_metadata() {
                Ok(data) if data.is_dir() => {}
                Err(error) if is_absent(&error) => return false,
                _ => return true,
            }
        }
        let Some(inner) = self.repo.inner(&relative) else {
            return !fs::read_dir(&folder).is_ok_and(|mut files| files.next().is_none());
        };
        let clean = || {
            let head = inner.commit(OsStr::new("HEAD"))?;
            if head.as_ref() != Some(&entry.id) {
                return Ok(false);
            }
            let scope = compare(&mut Collector::new(&inner, self.limits), &inner.tree(&entry.id)?)?;
            let same = scope.worktree.files.is_empty() && scope.index.is_none();
            Ok::<bool, Problem>(same && scope.unreviewed.is_empty())
        };
        !clean().unwrap_or(false)
    }

    fn load<'b>(
        &mut self,
        pairs: impl Iterator<Item = &'b Pair>,
    ) -> Result<HashMap<String, Result<Arc<Content>, Reason>>, Problem> {
        let mut wanted = BTreeSet::new();
        for pair in pairs {
            wanted.extend(pair.before.iter().map(|entry| entry.id.clone()));
            if let Now::Stored(entry) = &pair.now {
                wanted.insert(entry.id.clone());
            }
        }
        let sizes = self.repo.sizes(&wanted)?;
        let mut blobs = HashMap::new();
        let mut chosen = Vec::new();
        for id in wanted {
            let reason = match sizes.get(&id) {
                None => Reason::NotInClone,
                Some(size) if *size > self.limits.file => Reason::TooLarge(self.limits.file),
                Some(size) if !self.reserve(*size) => Reason::TotalLimit(self.limits.total),
                Some(_) => {
                    chosen.push(id);
                    continue;
                }
            };
            blobs.insert(id, Err(reason));
        }
        for (id, bytes) in self.repo.blobs(&chosen)? {
            blobs.insert(id, Ok(Arc::new(Content::new(bytes))));
        }
        Ok(blobs)
    }

    fn change(
        &mut self,
        pairs: Vec<Pair>,
        blobs: &HashMap<String, Result<Arc<Content>, Reason>>,
    ) -> Change {
        let missing = Err(Reason::NotInClone);
        let stored = |path: &RepoPath, entry: &Entry| {
            let content = blobs.get(&entry.id).unwrap_or(&missing).clone()?;
            Ok(version(path, entry.kind == Kind::Symlink, content))
        };
        let mut files = Vec::new();
        for Pair { path, before, now } in pairs {
            let before = before.map(|entry| stored(&path, &entry)).transpose();
            let after = match now {
                Now::Nothing => Ok(None),
                Now::Read { symlink, content } => Ok(Some(version(&path, symlink, content))),
                Now::Stored(entry) => stored(&path, &entry).map(Some),
                Now::Large { sha256 } => match &before {
                    Ok(Some(before)) if is_large_file(before.bytes(), &sha256) => continue,
                    _ => Err(Reason::TooLarge(self.limits.file)),
                },
            };
            let after = match after {
                Ok(after) => after,
                Err(reason) => {
                    self.skip(path, reason);
                    continue;
                }
            };
            let before = before.unwrap_or_else(|reason: Reason| {
                self.skip(path.clone(), Reason::BeforeUnknown(Box::new(reason)));
                None
            });
            match (&before, &after) {
                (None, None) => {}
                (Some(before), Some(after)) if is_same(before, after) => {}
                _ => files.push((before, after)),
            }
        }
        let files = pair_renames(files);
        Change::new(files.into_iter().map(|(before, after)| File::new(before, after)).collect())
    }
}

type Versions = (Option<Arc<Version>>, Option<Arc<Version>>);

fn version(path: &RepoPath, symlink: bool, content: Arc<Content>) -> Arc<Version> {
    Arc::new(Version { path: path.clone(), symlink, content })
}

fn is_same(before: &Version, after: &Version) -> bool {
    let same_kind = before.symlink == after.symlink || cfg!(windows);
    let stored_apart = || is_large_file(before.bytes(), &hex(&Sha256::digest(after.bytes())));
    same_kind && (before.content.same_lines(&after.content) || stored_apart())
}

fn pair_renames(files: Vec<Versions>) -> Vec<Versions> {
    let (mut kept, mut removed, mut added) = (Vec::new(), Vec::new(), Vec::new());
    for file in files {
        match file {
            (Some(before), None) => removed.push(Some(before)),
            (None, Some(after)) => added.push(Some(after)),
            file => kept.push(file),
        }
    }
    let prints = |versions: &[Option<Arc<Version>>]| -> Vec<Vec<u64>> {
        versions.iter().flatten().map(|version| line_prints(version)).collect()
    };
    let (old, new) = (prints(&removed), prints(&added));
    let total = |prints: &[Vec<u64>]| prints.iter().map(Vec::len).sum::<usize>();
    let work = (total(&old).saturating_mul(new.len()))
        .saturating_add(total(&new).saturating_mul(old.len()))
        .saturating_add(old.len().saturating_mul(new.len()));
    let mut matches = Vec::new();
    if work <= COMPARISONS {
        for (from, before) in old.iter().enumerate() {
            for (to, after) in new.iter().enumerate() {
                let longest = before.len().max(after.len());
                let common = shared(before, after);
                if longest > 0 && common * 2 >= longest {
                    matches.push((common * 1000 / longest, from, to));
                }
            }
        }
        matches.sort_by_key(|(score, from, to)| (usize::MAX - score, *from, *to));
    } else {
        let mut exact: HashMap<&[u64], Vec<usize>> = HashMap::new();
        for (from, before) in old.iter().enumerate().rev() {
            exact.entry(before).or_default().push(from);
        }
        for (to, after) in new.iter().enumerate().filter(|(_, after)| !after.is_empty()) {
            if let Some(from) = exact.get_mut(&after[..]).and_then(Vec::pop) {
                matches.push((1000, from, to));
            }
        }
    }
    for (_, from, to) in matches {
        if removed[from].is_some() && added[to].is_some() {
            kept.push((removed[from].take(), added[to].take()));
        }
    }
    kept.extend(removed.into_iter().flatten().map(|before| (Some(before), None)));
    kept.extend(added.into_iter().flatten().map(|after| (None, Some(after))));
    let path = |(before, after): &Versions| {
        after.as_ref().or(before.as_ref()).map(|version| version.path.clone())
    };
    kept.sort_by_key(path);
    kept
}

fn line_prints(version: &Version) -> Vec<u64> {
    let mut prints: Vec<_> = version
        .lines()
        .map(|(_, line)| line.trim_ascii())
        .filter(|line| !line.is_empty())
        .map(|line| {
            let mut hasher = DefaultHasher::new();
            line.hash(&mut hasher);
            hasher.finish()
        })
        .collect();
    prints.sort_unstable();
    prints
}

pub fn shared(one: &[u64], other: &[u64]) -> usize {
    let (mut left, mut right, mut count) = (0, 0, 0);
    while left < one.len() && right < other.len() {
        match one[left].cmp(&other[right]) {
            std::cmp::Ordering::Less => left += 1,
            std::cmp::Ordering::Greater => right += 1,
            std::cmp::Ordering::Equal => {
                left += 1;
                right += 1;
                count += 1;
            }
        }
    }
    count
}

fn measure(file: &mut fs::File, size: u64) -> io::Result<Disk> {
    let header = format!("blob {size}\0");
    let mut sha1 = Sha1::new_with_prefix(&header);
    let mut sha256 = Sha256::new_with_prefix(&header);
    let mut plain = Sha256::new();
    let mut buffer = vec![0; 1 << 16];
    let mut file = file.take(size);
    loop {
        let read = file.read(&mut buffer)?;
        if read == 0 {
            break;
        }
        sha1.update(&buffer[..read]);
        sha256.update(&buffer[..read]);
        plain.update(&buffer[..read]);
    }
    let ids = [hex(&sha1.finalize()), hex(&sha256.finalize())];
    Ok(Disk::Large { ids, sha256: hex(&plain.finalize()) })
}

fn has_id(bytes: &[u8], id: &str) -> bool {
    let is = |bytes: &[u8]| {
        let header = format!("blob {}\0", bytes.len());
        if id.len() == 40 {
            hex(&Sha1::new_with_prefix(header).chain_update(bytes).finalize()) == id
        } else {
            hex(&Sha256::new_with_prefix(header).chain_update(bytes).finalize()) == id
        }
    };
    if is(bytes) {
        return true;
    }
    let mut unix = Vec::with_capacity(bytes.len());
    for (at, byte) in bytes.iter().enumerate() {
        if !(*byte == b'\r' && bytes.get(at + 1) == Some(&b'\n')) {
            unix.push(*byte);
        }
    }
    unix.len() != bytes.len() && is(&unix)
}

fn is_large_file(pointer: &[u8], sha256: &str) -> bool {
    pointer.starts_with(b"version https://git-lfs.github.com/spec/v1\n")
        && pointer
            .split(|byte| *byte == b'\n')
            .any(|line| line.strip_prefix(b"oid sha256:") == Some(sha256.as_bytes()))
}

pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

pub fn link_bytes(target: &Path) -> Vec<u8> {
    #[cfg(unix)]
    return std::os::unix::ffi::OsStrExt::as_bytes(target.as_os_str()).to_vec();
    #[cfg(not(unix))]
    target.to_string_lossy().replace('\\', "/").into_bytes()
}

fn is_absent(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
}
