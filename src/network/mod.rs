mod disk;
mod place;
mod syntax;
#[cfg(test)]
mod tests;

use std::collections::HashSet;
use std::env;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::texts::Problem;
use disk::{Disk, Kind, Real};
use place::{Place, is_network};
use syntax::Setting;

const LINKS: usize = 64;
const INCLUDES: usize = 10;
const PATHS: [&str; 5] = [
    "core.attributesfile",
    "core.excludesfile",
    "core.fsmonitor",
    "core.hookspath",
    "core.worktree",
];
const NAMES_ONLY: [&str; 5] = ["branch", "diff", "remote", "submodule", "url"];

static CLEAR: Mutex<Option<HashSet<PathBuf>>> = Mutex::new(None);

#[derive(Debug, PartialEq, Eq)]
pub enum Stop {
    Network { cause: String, target: String },
    Unclear(String),
    Slow,
}

pub fn check(root: &Path, limit: Duration) -> Result<(), Problem> {
    let known = || CLEAR.lock().unwrap_or_else(PoisonError::into_inner);
    if known().as_ref().is_some_and(|known| known.contains(root)) {
        return Ok(());
    }
    let unclear = || Problem::UnclearPlace(root.display().to_string());
    let homes = homes(|name| env::var(name).ok().filter(|value| !value.is_empty()));
    let real = root.canonicalize().map_err(|_| unclear())?;
    let texts = [&real, root].map(|root| root.to_str().and_then(Place::chosen));
    let [Some(real), Some(named)] = texts else { return Err(unclear()) };
    let deadline = Instant::now() + limit;
    examine(&Real, &[real, named], &homes, deadline).map_err(|stop| match stop {
        Stop::Network { cause, target } => Problem::NetworkPlace { cause, target },
        Stop::Unclear(cause) => Problem::UnclearPlace(cause),
        Stop::Slow => Problem::GitTooSlow(limit),
    })?;
    known().get_or_insert_default().insert(root.to_path_buf());
    Ok(())
}

fn homes(variable: impl Fn(&str) -> Option<String>) -> Vec<Place> {
    let parts = variable("HOMEDRIVE").zip(variable("HOMEPATH"));
    let joined = parts.map(|(drive, path)| format!("{drive}{path}"));
    let homes = [variable("HOME"), joined, variable("USERPROFILE")];
    homes.into_iter().flatten().filter_map(|home| Place::chosen(&home)).collect()
}

fn examine(
    disk: &dyn Disk,
    roots: &[Place],
    homes: &[Place],
    deadline: Instant,
) -> Result<(), Stop> {
    let chosen: Vec<_> = roots.iter().filter_map(Place::share).map(str::to_string).collect();
    let mut guard = Guard {
        disk,
        homes,
        deadline,
        chosen,
        root: roots[0].clone(),
        safe: HashSet::new(),
        repositories: HashSet::new(),
        stores: HashSet::new(),
        walked: HashSet::new(),
    };
    for root in roots {
        guard.root = root.clone();
        guard.repositories.clear();
        guard.stores.clear();
        guard.repository(root)?;
        guard.folders(root)?;
    }
    Ok(())
}

struct Guard<'a> {
    disk: &'a dyn Disk,
    homes: &'a [Place],
    deadline: Instant,
    chosen: Vec<String>,
    root: Place,
    safe: HashSet<Place>,
    repositories: HashSet<Place>,
    stores: HashSet<Place>,
    walked: HashSet<Place>,
}

struct Reached {
    named: Place,
    place: Place,
    kind: Kind,
    by_link: bool,
}

impl Reached {
    fn places(self) -> Vec<Place> {
        if self.named == self.place { vec![self.place] } else { vec![self.named, self.place] }
    }
}

impl Guard<'_> {
    fn repository(&mut self, root: &Place) -> Result<(), Stop> {
        let mark = root.join(".git");
        let cause = self.shown(&mark);
        let Some(found) = self.reach(&mark, &cause)? else { return Ok(()) };
        if found.kind == Kind::Folder {
            return found.places().iter().try_for_each(|folder| self.data(folder, root));
        }
        let bytes = self.read(&found.place)?;
        let Some(target) = bytes.strip_prefix(b"gitdir: ") else {
            return Err(Stop::Unclear(cause));
        };
        let folder = self.follow(&syntax::line(target), root, &cause)?;
        let folders = folder.map(Reached::places).unwrap_or_default();
        folders.iter().try_for_each(|folder| self.data(folder, root))
    }

    fn data(&mut self, folder: &Place, root: &Place) -> Result<(), Stop> {
        if !self.repositories.insert(folder.clone()) {
            return Ok(());
        }
        let mut folders = vec![folder.clone()];
        let mark = folder.join("commondir");
        if let Some(found) = self.file(&mark)? {
            let target = syntax::line(&self.read(&found)?);
            let common = self.follow(&target, folder, &self.shown(&mark))?;
            folders.extend(common.into_iter().flat_map(Reached::places));
        }
        for place in &folders {
            self.inside(place)?;
            for name in ["config", "config.worktree"] {
                self.config(&place.join(name), folder, root, 0)?;
            }
            self.alternates(&place.join("objects"))?;
            self.worktrees(&place.join("worktrees"), root)?;
        }
        Ok(())
    }

    fn worktrees(&mut self, folder: &Place, root: &Place) -> Result<(), Stop> {
        let cause = self.shown(folder);
        let Some(found) = self.reach(folder, &cause)? else { return Ok(()) };
        if found.kind != Kind::Folder {
            return Ok(());
        }
        for (name, _) in self.list(&found.place)? {
            let place = found.place.join(&name);
            for name in ["gitdir", "commondir"] {
                let mark = place.join(name);
                if let Some(file) = self.file(&mark)? {
                    let target = syntax::line(&self.read(&file)?);
                    self.follow(&target, &place, &self.shown(&mark))?;
                }
            }
            self.config(&place.join("config.worktree"), &place, root, 0)?;
        }
        Ok(())
    }

    fn alternates(&mut self, objects: &Place) -> Result<(), Stop> {
        let Some(found) = self.reach(objects, &self.shown(objects))? else { return Ok(()) };
        found.places().iter().try_for_each(|objects| self.store(objects))
    }

    fn store(&mut self, objects: &Place) -> Result<(), Stop> {
        if !self.stores.insert(objects.clone()) {
            return Ok(());
        }
        let mark = objects.join("info/alternates");
        let Some(file) = self.file(&mark)? else { return Ok(()) };
        let cause = self.shown(&mark);
        let targets = syntax::alternates(&self.read(&file)?);
        for target in targets.ok_or_else(|| Stop::Unclear(cause.clone()))? {
            let Some(found) = self.follow(&target, objects, &cause)? else { continue };
            if found.kind == Kind::Folder {
                self.inside(&found.place)?;
                found.places().iter().try_for_each(|objects| self.store(objects))?;
            }
        }
        Ok(())
    }

    fn config(
        &mut self,
        place: &Place,
        data: &Place,
        root: &Place,
        depth: usize,
    ) -> Result<(), Stop> {
        let Some(file) = self.file(place)? else { return Ok(()) };
        let shown = self.shown(place);
        let settings = syntax::settings(&self.read(&file)?);
        for Setting { key, value } in settings.ok_or_else(|| Stop::Unclear(shown.clone()))? {
            let Some(value) = value else { continue };
            let cause = format!("{key} ({shown})");
            let (value, by_program) = plain(&value);
            if key == "include.path" || key.starts_with("includeif.") && key.ends_with(".path") {
                if by_program || depth == INCLUDES {
                    return Err(self.refused(value, &cause));
                }
                for start in self.starts(value, &[&place.parent()], &cause)? {
                    let found = self.follow(&start.1, &start.0, &cause)?;
                    for place in found.into_iter().flat_map(Reached::places) {
                        self.config(&place, data, root, depth + 1)?;
                    }
                }
            } else if PATHS.contains(&&key[..]) {
                if by_program {
                    return Err(self.refused(value, &cause));
                }
                for start in self.starts(value, &[root, data], &cause)? {
                    self.follow(&start.1, &start.0, &cause)?;
                }
            } else if key == "extensions.refstorage" {
                if let Some((_, target)) = value.split_once("://") {
                    self.follow(target, data, &cause)?;
                }
            } else {
                let section = key.split('.').next().unwrap_or_default();
                let is_name = NAMES_ONLY.contains(&section) && !key.ends_with(".gitdir");
                if !is_name && is_network(value, &self.chosen) {
                    return Err(Stop::Network { cause, target: value.to_string() });
                }
            }
        }
        Ok(())
    }

    fn starts(
        &self,
        value: &str,
        folders: &[&Place],
        cause: &str,
    ) -> Result<Vec<(Place, String)>, Stop> {
        let Some(rest) = value.strip_prefix('~') else {
            return Ok(folders.iter().map(|one| ((*one).clone(), value.to_string())).collect());
        };
        if !rest.is_empty() && !rest.starts_with(['/', '\\']) || self.homes.is_empty() {
            return Err(Stop::Unclear(cause.to_string()));
        }
        let rest = rest.trim_start_matches(['/', '\\']);
        Ok(self.homes.iter().map(|home| (home.clone(), rest.to_string())).collect())
    }

    fn inside(&mut self, folder: &Place) -> Result<(), Stop> {
        let mut pending = vec![folder.clone()];
        while let Some(place) = pending.pop() {
            if !self.walked.insert(place.clone()) {
                continue;
            }
            for (name, kind) in self.list(&place)? {
                let entry = place.join(&name);
                match kind {
                    Kind::File => {}
                    Kind::Folder if name.eq_ignore_ascii_case("modules") && place == *folder => {}
                    Kind::Folder => pending.push(entry),
                    Kind::Link => {
                        let found = self.reach(&entry, &self.shown(&entry))?;
                        let folder = found.filter(|found| found.kind == Kind::Folder);
                        pending.extend(folder.map(|found| found.place));
                    }
                }
            }
        }
        Ok(())
    }

    fn folders(&mut self, root: &Place) -> Result<(), Stop> {
        let mut pending = vec![root.clone()];
        while let Some(place) = pending.pop() {
            self.in_time()?;
            let Ok(entries) = self.disk.list(&place.shown()) else { continue };
            self.readable(&place, &entries)?;
            for (name, kind) in entries {
                let entry = place.join(&name);
                if name.eq_ignore_ascii_case(".git") {
                    if place != *root {
                        self.repository(&place)?;
                    }
                } else if kind == Kind::Folder {
                    pending.push(entry);
                } else if kind == Kind::Link && self.disk.link(&entry.shown()).is_ok() {
                    self.reach(&entry, &self.shown(&entry))?;
                }
            }
        }
        Ok(())
    }

    fn file(&mut self, place: &Place) -> Result<Option<Place>, Stop> {
        let found = self.reach(place, &self.shown(place))?;
        Ok(found.filter(|found| found.kind == Kind::File).map(|found| found.place))
    }

    fn follow(&mut self, target: &str, from: &Place, cause: &str) -> Result<Option<Reached>, Stop> {
        self.walk(target, from, cause, 0)
    }

    fn walk(
        &mut self,
        target: &str,
        from: &Place,
        cause: &str,
        links: usize,
    ) -> Result<Option<Reached>, Stop> {
        let way = from.to(target, &self.root.top, &self.chosen);
        let way = way.ok_or_else(|| self.refused(target, cause))?;
        for place in &way.left {
            if self.step(place, cause, links)?.is_some_and(|found| found.by_link) {
                return Err(Stop::Unclear(cause.to_string()));
            }
        }
        self.step(&way.place, cause, links)
    }

    fn reach(&mut self, place: &Place, cause: &str) -> Result<Option<Reached>, Stop> {
        self.step(place, cause, 0)
    }

    fn step(&mut self, place: &Place, cause: &str, links: usize) -> Result<Option<Reached>, Stop> {
        let unclear = || Stop::Unclear(cause.to_string());
        let mut current = Place { top: place.top.clone(), parts: Vec::new() };
        let mut kind = Kind::Folder;
        for (index, part) in place.parts.iter().enumerate() {
            self.in_time()?;
            current.parts.push(part.clone());
            if self.safe.contains(&current) {
                continue;
            }
            kind = match self.disk.kind(&current.shown()) {
                Ok(kind) => kind,
                Err(error) if disk::is_absent(&error) => return Ok(None),
                Err(_) => return Err(unclear()),
            };
            match kind {
                Kind::Folder => _ = self.safe.insert(current.clone()),
                Kind::File => {}
                Kind::Link if links == LINKS => return Err(unclear()),
                Kind::Link => {
                    let target = self.disk.link(&current.shown()).map_err(|_| unclear())?;
                    let found = self.walk(&target, &current.parent(), cause, links + 1)?;
                    let Some(found) = found else { return Ok(None) };
                    let mut rest = found.place;
                    rest.parts.extend_from_slice(&place.parts[index + 1..]);
                    let found = self.step(&rest, cause, links + 1)?;
                    return Ok(found.map(|found| Reached {
                        named: place.clone(),
                        by_link: true,
                        ..found
                    }));
                }
            }
        }
        if self.safe.contains(place) {
            kind = Kind::Folder;
        }
        Ok(Some(Reached { named: place.clone(), place: current, kind, by_link: false }))
    }

    fn read(&self, place: &Place) -> Result<Vec<u8>, Stop> {
        self.in_time()?;
        self.disk.read(&place.shown()).map_err(|_| Stop::Unclear(self.shown(place)))
    }

    fn list(&self, place: &Place) -> Result<Vec<(String, Kind)>, Stop> {
        self.in_time()?;
        let entries = self.disk.list(&place.shown());
        let entries = entries.map_err(|_| Stop::Unclear(self.shown(place)))?;
        self.readable(place, &entries)?;
        Ok(entries)
    }

    fn readable(&self, place: &Place, entries: &[(String, Kind)]) -> Result<(), Stop> {
        let hides = |name: &str| name.contains('\u{fffd}') || name.ends_with(['.', ' ']);
        let mut entries = entries.iter();
        match entries.find(|(name, kind)| *kind != Kind::File && hides(name)) {
            Some((name, _)) => Err(Stop::Unclear(self.shown(&place.join(name)))),
            None => Ok(()),
        }
    }

    fn refused(&self, target: &str, cause: &str) -> Stop {
        let cause = cause.to_string();
        match is_network(target, &self.chosen) {
            true => Stop::Network { cause, target: target.to_string() },
            false => Stop::Unclear(cause),
        }
    }

    fn in_time(&self) -> Result<(), Stop> {
        if Instant::now() < self.deadline { Ok(()) } else { Err(Stop::Slow) }
    }

    fn shown(&self, place: &Place) -> String {
        let inside = place.parts.strip_prefix(&self.root.parts[..]);
        match inside.filter(|parts| place.top == self.root.top && !parts.is_empty()) {
            Some(parts) => parts.join("/"),
            None => place.shown(),
        }
    }
}

fn plain(mut value: &str) -> (&str, bool) {
    let mut by_program = false;
    loop {
        if let Some(rest) = value.strip_prefix(":(optional)") {
            value = rest;
        } else if let Some(rest) = value.strip_prefix("%(prefix)/") {
            (value, by_program) = (rest, true);
        } else {
            return (value, by_program);
        }
    }
}
