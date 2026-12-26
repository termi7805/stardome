use std::collections::{BTreeSet, VecDeque};
use std::path::Path;
use std::{fs, io};

use crate::agents::files::{self, Kind};
use crate::content::RepoPath;
use crate::git::Repo;
use crate::scope::link_bytes;
use crate::texts::{Problem, Reason};

#[derive(Default)]
pub struct Found {
    pub files: BTreeSet<RepoPath>,
    pub repositories: Vec<RepoPath>,
    pub unread: Vec<(RepoPath, Reason)>,
}

pub fn find(repo: &Repo, limit: usize) -> Result<Found, Problem> {
    let listed = repo.ignored()?;
    let mut found = Found::default();
    let mut candidates: BTreeSet<_> =
        listed.files.into_iter().filter(|path| is_wanted(repo, path)).collect();
    let is_folder = |path: &RepoPath| files::is_folder(&String::from_utf8_lossy(path.as_bytes()));
    let mut pending: VecDeque<_> = listed.folders.into_iter().filter(is_folder).collect();
    let mut seen = BTreeSet::new();
    let mut left = limit;
    while let Some(folder) = pending.pop_front() {
        if !seen.insert(folder.clone()) {
            continue;
        }
        let Some(place) = folder.inside().map(|path| repo.root.join(path)) else {
            found.unread.push((folder, Reason::UnsafeName));
            continue;
        };
        if place.join(".git").symlink_metadata().is_ok() {
            found.repositories.push(folder);
            continue;
        }
        match list(&place, &folder, &mut left) {
            Ok((inside, whole)) => {
                for (path, is_folder) in inside {
                    if !is_folder {
                        candidates.extend(Some(path).filter(|path| is_wanted(repo, path)));
                    } else if !path.as_bytes().ends_with(b"/node_modules") {
                        pending.push_back(path);
                    }
                }
                if !whole {
                    let rest = [folder].into_iter().chain(pending.drain(..));
                    found.unread.extend(rest.map(|path| (path, Reason::TooManyIgnored(limit))));
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => found.unread.push((folder, Reason::Unreadable(error.to_string()))),
        }
    }
    found.files = repo.ignores(&candidates)?;
    Ok(found)
}

fn list(
    place: &Path,
    folder: &RepoPath,
    left: &mut usize,
) -> io::Result<(BTreeSet<(RepoPath, bool)>, bool)> {
    let mut inside = BTreeSet::new();
    if !place.symlink_metadata()?.is_dir() {
        return Ok((inside, true));
    }
    for entry in fs::read_dir(place)? {
        let entry = entry?;
        if *left == 0 {
            return Ok((inside, false));
        }
        *left -= 1;
        let name = link_bytes(Path::new(&entry.file_name()));
        let path = [folder.as_bytes(), &name].join(&b'/');
        inside.insert((RepoPath::new(path), entry.file_type()?.is_dir()));
    }
    Ok((inside, true))
}

fn is_wanted(repo: &Repo, path: &RepoPath) -> bool {
    let place = files::place(&String::from_utf8_lossy(path.as_bytes()));
    let is_link = || {
        let data = path.inside().map(|path| repo.root.join(path).symlink_metadata());
        data.is_some_and(|data| data.is_ok_and(|data| data.is_symlink()))
    };
    place.is_some_and(|place| place.kind != Kind::Script || is_link())
}

pub fn guides(paths: &BTreeSet<RepoPath>) -> BTreeSet<RepoPath> {
    let mut guides = BTreeSet::new();
    for path in paths {
        let bytes = path.as_bytes();
        let folders = bytes.iter().enumerate().filter(|(_, byte)| **byte == b'/');
        let ends = [0].into_iter().chain(folders.map(|(at, _)| at + 1));
        guides.extend(ends.map(|end| RepoPath::new([&bytes[..end], b".gitignore"].concat())));
    }
    guides
}
