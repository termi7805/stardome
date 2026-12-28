use std::collections::BTreeMap;
use std::path::Path;
use std::{fs, io, process};

use sha1::{Digest, Sha1};

use super::store;
use crate::config::own::{MANIFEST, Network, is_commit, manifest};
use crate::content::RepoPath;
use crate::git::Repo;
use crate::programs::Fault;
use crate::scope::hex;
use crate::texts::Problem;

pub const MOST_FILES: usize = 2000;
pub const LARGEST: u64 = 64 << 20;
const LARGEST_DOWNLOAD: u64 = 256 << 20;
const LARGEST_LIST: u64 = 4 << 20;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Missing,
    Damaged,
    NoManifest,
    TooLarge,
    NotBrought(String),
    Unsaved(String),
}

#[derive(Debug)]
pub struct Fetched {
    pub pieces: Vec<(RepoPath, Vec<u8>)>,
    pub command: Vec<String>,
    pub network: Network,
    pub left_out: Vec<RepoPath>,
}

enum Node {
    Leaf(String, String),
    Folder(BTreeMap<Vec<u8>, Node>),
}

struct Listed {
    mode: String,
    id: String,
    path: RepoPath,
}

impl Listed {
    fn is_file(&self) -> bool {
        self.mode.starts_with("100")
    }
}

fn object(kind: &str, bytes: &[u8]) -> Vec<u8> {
    let mut hasher = Sha1::new();
    hasher.update(format!("{kind} {}\0", bytes.len()));
    hasher.update(bytes);
    hasher.finalize().to_vec()
}

fn unhex(id: &str) -> Option<Vec<u8>> {
    let pair = |at: usize| u8::from_str_radix(id.get(at..at + 2)?, 16).ok();
    is_commit(id).then(|| (0..40).step_by(2).map(pair).collect())?
}

fn listed(text: &[u8]) -> Option<Vec<Listed>> {
    let records = text.split(|byte| *byte == 0).filter(|record| !record.is_empty());
    let one = |record: &[u8]| {
        let tab = record.iter().position(|byte| *byte == b'\t')?;
        let mut data = str::from_utf8(&record[..tab]).ok()?.split(' ');
        let (mode, _, id) = (data.next()?, data.next()?, data.next()?);
        let path = RepoPath::new(&record[tab + 1..]);
        path.inside()?;
        Some(Listed { mode: mode.to_string(), id: id.to_string(), path })
    };
    records.map(one).collect()
}

fn tree(list: &[Listed]) -> Option<Vec<u8>> {
    let mut root = BTreeMap::new();
    for one in list {
        let mut folder = &mut root;
        let mut parts: Vec<_> = one.path.as_bytes().split(|byte| *byte == b'/').collect();
        let name = parts.pop()?;
        for part in parts {
            let next = folder.entry(part.to_vec()).or_insert_with(|| Node::Folder(BTreeMap::new()));
            let Node::Folder(inner) = next else { return None };
            folder = inner;
        }
        let leaf = Node::Leaf(one.mode.clone(), one.id.clone());
        if folder.insert(name.to_vec(), leaf).is_some() {
            return None;
        }
    }
    sum(&root)
}

fn sum(folder: &BTreeMap<Vec<u8>, Node>) -> Option<Vec<u8>> {
    let mut entries = Vec::new();
    for (name, node) in folder {
        let mut key = name.clone();
        let (mode, id) = match node {
            Node::Leaf(mode, id) => (&mode[..], unhex(id)?),
            Node::Folder(inner) => {
                key.push(b'/');
                ("40000", sum(inner)?)
            }
        };
        entries.push((key, [mode.as_bytes(), b" ", name, b"\0", &id].concat()));
    }
    entries.sort();
    let text: Vec<u8> = entries.into_iter().flat_map(|(_, entry)| entry).collect();
    Some(object("tree", &text))
}

pub fn load(folder: &Path, commit: &str) -> Result<Fetched, Trouble> {
    let place = folder.join(commit);
    if place.symlink_metadata().is_err() {
        return Err(Trouble::Missing);
    }
    let read =
        |name: &str, most: u64| store::read(&place.join(name), most).map_err(|_| Trouble::Damaged);
    let text = read("commit", LARGEST_LIST)?;
    let list = listed(&read("list", LARGEST_LIST)?).ok_or(Trouble::Damaged)?;
    let asked = text.strip_prefix(b"tree ").and_then(|rest| rest.get(..40));
    let is_whole = hex(&object("commit", &text)) == commit
        && tree(&list).map(|tree| hex(&tree)).as_deref().map(str::as_bytes) == asked;
    if !is_whole {
        return Err(Trouble::Damaged);
    }
    let (files, left_out): (Vec<_>, Vec<_>) = list.into_iter().partition(Listed::is_file);
    if files.len() > MOST_FILES {
        return Err(Trouble::TooLarge);
    }
    let (mut pieces, mut left) = (Vec::new(), LARGEST);
    for one in files {
        let bytes = read(&format!("blobs/{}", one.id), left)?;
        if hex(&object("blob", &bytes)) != one.id {
            return Err(Trouble::Damaged);
        }
        left -= bytes.len() as u64;
        pieces.push((one.path, bytes));
    }
    let written = pieces.iter().find(|(path, _)| path.as_bytes() == MANIFEST.as_bytes());
    let written = written.and_then(|(_, bytes)| manifest(bytes));
    let (command, network) = written.ok_or(Trouble::NoManifest)?;
    let left_out = left_out.into_iter().map(|one| one.path).collect();
    Ok(Fetched { pieces, command, network, left_out })
}

fn weight(folder: &Path) -> u64 {
    let entries = fs::read_dir(folder).into_iter().flatten().flatten();
    let size = |entry: fs::DirEntry| match entry.metadata() {
        Ok(found) if found.is_dir() => weight(&entry.path()),
        Ok(found) => found.len(),
        Err(_) => 0,
    };
    entries.map(size).sum()
}

struct Scratch(std::path::PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

pub fn bring(
    folder: &Path,
    url: &str,
    commit: Option<&str>,
    project: &Repo,
    limit: std::time::Duration,
) -> Result<String, Problem> {
    let failed = |trouble| Problem::Fetch(url.to_string(), trouble);
    let unsaved = |error: io::Error| failed(Trouble::Unsaved(error.to_string()));
    store::make(folder).map_err(unsaved)?;
    let scratch = Scratch(folder.join(format!(".new-{}", process::id())));
    let _ = fs::remove_dir_all(&scratch.0);
    let (git, new) = (scratch.0.join("git"), scratch.0.join("new"));
    fs::create_dir_all(&git).map_err(unsaved)?;
    fs::create_dir_all(new.join("blobs")).map_err(unsaved)?;
    let repo = Repo::begin(&git, &project.root, limit)?;
    let not_brought = |detail: &str| failed(Trouble::NotBrought(detail.to_string()));
    let commit = match commit {
        Some(commit) => commit.to_string(),
        None => match repo.head_of(url) {
            Ok(Some(commit)) if is_commit(&commit) => commit,
            Ok(_) => return Err(not_brought("")),
            Err(Problem::Git(detail)) => return Err(not_brought(&detail)),
            Err(problem) => return Err(problem),
        },
    };
    let mut is_small = true;
    let brought = repo.bring(url, &commit, || {
        is_small = weight(&git) <= LARGEST_DOWNLOAD;
        is_small
    });
    match brought {
        Ok(true) => {}
        Ok(false) => return Err(not_brought("")),
        Err(Fault::Start(detail)) => return Err(not_brought(&detail)),
        Err(Fault::Slow) => return Err(Problem::GitTooSlow(limit)),
        Err(Fault::Stopped | Fault::Endless) => return Err(failed(Trouble::TooLarge)),
    }
    let list = repo.raw_list(&commit)?;
    let files = listed(&list).ok_or(failed(Trouble::Damaged))?;
    let ids: std::collections::BTreeSet<_> =
        files.iter().filter(|one| one.is_file()).map(|one| one.id.clone()).collect();
    let is_small = files.len() <= MOST_FILES && list.len() as u64 <= LARGEST_LIST;
    if !is_small || repo.sizes(&ids)?.values().sum::<u64>() > LARGEST {
        return Err(failed(Trouble::TooLarge));
    }
    fs::write(new.join("commit"), repo.raw_commit(&commit)?).map_err(unsaved)?;
    fs::write(new.join("list"), &list).map_err(unsaved)?;
    for (id, bytes) in repo.blobs(&ids.into_iter().collect::<Vec<_>>())? {
        fs::write(new.join("blobs").join(id), bytes).map_err(unsaved)?;
    }
    let place = folder.join(&commit);
    let _ = fs::remove_dir_all(&place);
    fs::rename(&new, &place).map_err(unsaved)?;
    if let Err(trouble) = load(folder, &commit) {
        let _ = fs::remove_dir_all(&place);
        return Err(failed(trouble));
    }
    Ok(commit)
}
