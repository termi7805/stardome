use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ffi::{OsStr, OsString};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};
use std::{env, thread};

use crate::content::RepoPath;
use crate::texts::Problem;
use crate::{network, programs};

const SETTINGS: [&str; 11] = [
    "core.fsmonitor=false",
    "core.hooksPath=/dev/null",
    "core.untrackedCache=false",
    "core.commitGraph=false",
    "core.useReplaceRefs=false",
    "core.bare=false",
    "core.pager=",
    "core.askPass=",
    "core.sshCommand=false",
    "core.gitProxy=false",
    "credential.helper=",
];

const ENVIRONMENT: [(&str, &str); 7] = [
    ("GIT_NO_LAZY_FETCH", "1"),
    ("GIT_ALLOW_PROTOCOL", "none"),
    ("GIT_NO_REPLACE_OBJECTS", "1"),
    ("GIT_OPTIONAL_LOCKS", "0"),
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_GRAFT_FILE", "/dev/null"),
    ("LC_ALL", "C"),
];

const REMOTE: [&str; 5] = [
    "http.followRedirects=false",
    "fetch.fsckObjects=true",
    "transfer.bundleURI=false",
    "gc.auto=0",
    "maintenance.auto=false",
];

const KEPT: [&str; 3] = ["GIT_CONFIG_GLOBAL", "GIT_CONFIG_SYSTEM", "GIT_CONFIG_NOSYSTEM"];

pub struct Repo {
    pub root: PathBuf,
    program: PathBuf,
    limit: Duration,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Symlink,
    Submodule,
    Folder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub kind: Kind,
    pub id: String,
}

#[derive(Default)]
pub struct Index {
    pub entries: BTreeMap<RepoPath, Entry>,
    pub conflicts: BTreeSet<RepoPath>,
    pub sparse: BTreeSet<RepoPath>,
}

#[derive(Default)]
pub struct Untracked {
    pub files: BTreeSet<RepoPath>,
    pub repositories: Vec<RepoPath>,
    pub warnings: Vec<String>,
}

#[derive(Default)]
pub struct Ignored {
    pub files: Vec<RepoPath>,
    pub folders: Vec<RepoPath>,
}

struct Output {
    success: bool,
    out: Vec<u8>,
    err: String,
}

impl Repo {
    pub fn find(folder: &Path, limit: Duration) -> Result<Self, Problem> {
        let root =
            root(folder).ok_or_else(|| Problem::NotARepository(folder.display().to_string()))?;
        if cfg!(windows) {
            network::check(root, limit)?;
        }
        let program = programs::find("git", root).ok_or(Problem::NoGit)?;
        Ok(Self { root: root.to_path_buf(), program, limit })
    }

    pub fn begin(folder: &Path, root: &Path, limit: Duration) -> Result<Self, Problem> {
        let program = programs::find("git", root).ok_or(Problem::NoGit)?;
        let new = Self { root: folder.to_path_buf(), program, limit };
        new.git(&["init", "--quiet", "--template="])?.required()?;
        Ok(new)
    }

    fn remote(&self, url: &str) -> Command {
        let mut command = self.command();
        command.args(REMOTE.iter().flat_map(|setting| ["-c", setting]));
        command.env("GIT_ALLOW_PROTOCOL", url.split(':').next().unwrap_or_default());
        command.envs([("GIT_CONFIG_GLOBAL", "/dev/null"), ("GIT_CONFIG_NOSYSTEM", "1")]);
        command
    }

    pub fn head_of(&self, url: &str) -> Result<Option<String>, Problem> {
        let mut command = self.remote(url);
        command.args(["ls-remote", "--quiet", "--", url, "HEAD"]);
        let line = execute(command, Vec::new(), self.limit)?.required()?.single();
        Ok(line.and_then(|line| Some(line.split_whitespace().next()?.to_string())))
    }

    pub fn bring(
        &self,
        url: &str,
        commit: &str,
        goes_on: impl FnMut() -> bool,
    ) -> Result<bool, programs::Fault> {
        let mut command = self.remote(url);
        command.args(["fetch", "--quiet", "--depth=1", "--no-tags", "--no-recurse-submodules"]);
        command.args(["--no-write-fetch-head", "--", url, commit]);
        let code = programs::watch(command, Instant::now() + self.limit, goes_on)?;
        Ok(code == Some(0))
    }

    pub fn raw_commit(&self, commit: &str) -> Result<Vec<u8>, Problem> {
        Ok(self.git(&["cat-file", "commit", commit])?.required()?.out)
    }

    pub fn raw_list(&self, commit: &str) -> Result<Vec<u8>, Problem> {
        Ok(self.git(&["ls-tree", "-r", "-z", "--full-tree", commit])?.required()?.out)
    }

    pub fn inner(&self, path: &Path) -> Option<Self> {
        let root = self.root.join(path);
        let present = root.join(".git").symlink_metadata().is_ok();
        present.then(|| Self { root, program: self.program.clone(), limit: self.limit })
    }

    pub fn commit(&self, name: &OsStr) -> Result<Option<String>, Problem> {
        let mut revision = name.to_os_string();
        revision.push("^{commit}");
        let flags = ["rev-parse", "--verify", "--quiet", "--end-of-options"];
        let args = flags.iter().map(OsStr::new).chain([revision.as_os_str()]);
        Ok(self.run(args, Vec::new())?.single())
    }

    pub fn target(&self, name: &str) -> Result<Option<String>, Problem> {
        Ok(self.git(&["symbolic-ref", "--quiet", name])?.single())
    }

    pub fn shared(&self) -> Result<PathBuf, Problem> {
        let output = self.git(&["rev-parse", "--git-common-dir"])?.required()?;
        let folder = output.single().ok_or_else(unexpected)?;
        let failed = |error: std::io::Error| Problem::Git(error.to_string());
        self.root.join(folder).canonicalize().map_err(failed)
    }

    pub fn common(&self, one: &str, other: &str) -> Result<Option<String>, Problem> {
        Ok(self.git(&["merge-base", one, other])?.single())
    }

    pub fn is_shallow(&self) -> Result<bool, Problem> {
        let answer = self.git(&["rev-parse", "--is-shallow-repository"])?.single();
        Ok(answer.as_deref() == Some("true"))
    }

    pub fn tree(&self, commit: &str) -> Result<BTreeMap<RepoPath, Entry>, Problem> {
        self.list(&["ls-tree", "-r", "-z", "--full-tree", commit])
    }

    pub fn entry(&self, commit: &str, name: &str) -> Result<Option<Entry>, Problem> {
        let mut found = self.list(&["ls-tree", "-z", "--full-tree", commit, "--", name])?;
        Ok(found.remove(&RepoPath::new(name)))
    }

    fn list(&self, args: &[&str]) -> Result<BTreeMap<RepoPath, Entry>, Problem> {
        let output = self.git(args)?.required()?;
        let mut entries = BTreeMap::new();
        for record in records(&output.out) {
            let (data, path) = split_record(record)?;
            let [mode, _, id] = data[..] else { return Err(unexpected()) };
            entries.insert(path, entry(mode, id));
        }
        Ok(entries)
    }

    pub fn index(&self) -> Result<Index, Problem> {
        let output = self.git(&["ls-files", "--stage", "-t", "-z"])?.required()?;
        let mut index = Index::default();
        for record in records(&output.out) {
            let (data, path) = split_record(record)?;
            let [tag, mode, id, stage] = data[..] else { return Err(unexpected()) };
            if tag == "S" {
                index.sparse.insert(path.clone());
            }
            if stage == "0" {
                index.entries.insert(path, entry(mode, id));
            } else {
                index.conflicts.insert(path);
            }
        }
        Ok(index)
    }

    pub fn untracked(&self) -> Result<Untracked, Problem> {
        let output = self.git(&["ls-files", "--others", "--exclude-standard", "-z"])?.required()?;
        let mut untracked = Untracked {
            warnings: output.err.lines().map(str::to_string).collect(),
            ..Untracked::default()
        };
        for record in records(&output.out) {
            match record.strip_suffix(b"/") {
                Some(folder) => untracked.repositories.push(RepoPath::new(folder)),
                None => _ = untracked.files.insert(RepoPath::new(record)),
            }
        }
        Ok(untracked)
    }

    pub fn ignored(&self) -> Result<Ignored, Problem> {
        let flags =
            ["ls-files", "--others", "--ignored", "--exclude-standard", "--directory", "-z"];
        let output = self.git(&flags)?.required()?;
        let mut ignored = Ignored::default();
        for record in records(&output.out) {
            match record.strip_suffix(b"/") {
                Some(folder) => ignored.folders.push(RepoPath::new(folder)),
                None => ignored.files.push(RepoPath::new(record)),
            }
        }
        Ok(ignored)
    }

    pub fn ignores(&self, paths: &BTreeSet<RepoPath>) -> Result<BTreeSet<RepoPath>, Problem> {
        self.check_ignore(&[], paths)
    }

    pub fn ignores_with_rules_in(
        &self,
        folder: &Path,
        paths: &BTreeSet<RepoPath>,
    ) -> Result<BTreeSet<RepoPath>, Problem> {
        let mut place = OsString::from("--work-tree=");
        place.push(folder);
        self.check_ignore(&[&place], paths)
    }

    fn check_ignore(
        &self,
        place: &[&OsStr],
        paths: &BTreeSet<RepoPath>,
    ) -> Result<BTreeSet<RepoPath>, Problem> {
        if paths.is_empty() {
            return Ok(BTreeSet::new());
        }
        let mut flags = vec!["check-ignore", "-z", "--stdin"];
        if !place.is_empty() {
            flags.push("--no-index");
        }
        let input = paths.iter().flat_map(|path| [path.as_bytes(), b"\0"]).flatten().copied();
        let args = place.iter().copied().chain(flags.into_iter().map(OsStr::new));
        let output = self.run(args, input.collect())?;
        if !output.success && !output.err.trim().is_empty() {
            return Err(Problem::Git(output.err));
        }
        Ok(records(&output.out).map(RepoPath::new).collect())
    }

    pub fn worktrees(&self) -> Result<Vec<PathBuf>, Problem> {
        let output = self.git(&["worktree", "list", "--porcelain"])?.required()?;
        let text = String::from_utf8_lossy(&output.out);
        let folders = text.lines().filter_map(|line| line.strip_prefix("worktree "));
        Ok(folders.filter_map(|folder| Path::new(folder).canonicalize().ok()).collect())
    }

    pub fn sizes(&self, ids: &BTreeSet<String>) -> Result<HashMap<String, u64>, Problem> {
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let output = self.batch("--batch-check", ids.iter())?;
        let text = String::from_utf8_lossy(&output.out);
        let sizes = text.lines().filter_map(|line| {
            let mut fields = line.split(' ');
            let (id, kind, size) = (fields.next()?, fields.next()?, fields.next()?);
            (kind == "blob").then_some((id.to_string(), size.parse().ok()?))
        });
        Ok(sizes.collect())
    }

    pub fn blobs(&self, ids: &[String]) -> Result<HashMap<String, Vec<u8>>, Problem> {
        let mut blobs = HashMap::new();
        if ids.is_empty() {
            return Ok(blobs);
        }
        let output = self.batch("--batch", ids.iter())?;
        let mut rest = &output.out[..];
        while let Some(end) = rest.iter().position(|byte| *byte == b'\n') {
            let header = String::from_utf8_lossy(&rest[..end]);
            let mut fields = header.split(' ');
            let id = fields.next().unwrap_or_default().to_string();
            let size = fields.nth(1).and_then(|size| size.parse::<usize>().ok());
            let body = size.and_then(|size| rest.get(end + 1..end + 1 + size));
            let body = body.ok_or_else(unexpected)?;
            rest = rest.get(end + body.len() + 2..).ok_or_else(unexpected)?;
            blobs.insert(id, body.to_vec());
        }
        Ok(blobs)
    }

    fn batch<'a>(
        &self,
        mode: &str,
        ids: impl Iterator<Item = &'a String>,
    ) -> Result<Output, Problem> {
        let input = ids.flat_map(|id| [id.as_bytes(), b"\n"]).flatten().copied().collect();
        self.run(["cat-file", mode].map(OsStr::new), input)?.required()
    }

    fn git(&self, args: &[&str]) -> Result<Output, Problem> {
        self.run(args.iter().map(OsStr::new), Vec::new())
    }

    fn run<'a>(
        &self,
        args: impl IntoIterator<Item = &'a OsStr>,
        input: Vec<u8>,
    ) -> Result<Output, Problem> {
        let mut command = self.command();
        command.args(args);
        execute(command, input, self.limit)
    }

    fn command(&self) -> Command {
        let mut command = Command::new(&self.program);
        command.current_dir(&self.root).args(["--git-dir=.git", "--work-tree=.", "--no-pager"]);
        command.args(SETTINGS.iter().flat_map(|setting| ["-c", setting]));
        for name in env::vars_os().map(|(name, _)| name).filter(is_foreign) {
            command.env_remove(name);
        }
        command.envs(ENVIRONMENT);
        command
    }
}

impl Output {
    fn single(self) -> Option<String> {
        let line = String::from_utf8_lossy(&self.out).trim().to_string();
        (self.success && !line.is_empty()).then_some(line)
    }

    fn required(self) -> Result<Self, Problem> {
        if self.success { Ok(self) } else { Err(Problem::Git(self.err)) }
    }
}

fn execute(mut command: Command, input: Vec<u8>, limit: Duration) -> Result<Output, Problem> {
    let deadline = Instant::now() + limit;
    let failed = |error: std::io::Error| Problem::Git(error.to_string());
    let piped = command.stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = piped.spawn().map_err(failed)?;
    if let Some(mut stdin) = child.stdin.take() {
        thread::spawn(move || stdin.write_all(&input));
    }
    let out = child.stdout.take().map(read_all);
    let err = child.stderr.take().map(read_all);
    let mut finish = || {
        let receive = |pipe: &Option<mpsc::Receiver<Vec<u8>>>| {
            let left = deadline.saturating_duration_since(Instant::now());
            pipe.as_ref().and_then(|pipe| pipe.recv_timeout(left).ok())
        };
        let (out, err) = (receive(&out)?, receive(&err)?);
        while Instant::now() < deadline {
            if let Ok(Some(status)) = child.try_wait() {
                let err = String::from_utf8_lossy(&err).into_owned();
                return Some(Output { success: status.success(), out, err });
            }
            thread::sleep(Duration::from_millis(1));
        }
        None
    };
    finish().ok_or_else(|| {
        let _ = child.kill();
        let _ = child.wait();
        Problem::GitTooSlow(limit)
    })
}

fn read_all(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (sender, receiver) = mpsc::channel();
    thread::spawn(move || {
        let mut bytes = Vec::new();
        if pipe.read_to_end(&mut bytes).is_ok() {
            let _ = sender.send(bytes);
        }
    });
    receiver
}

fn is_foreign(name: &OsString) -> bool {
    let name = name.to_string_lossy().to_uppercase();
    name.starts_with("GIT_") && !KEPT.contains(&name.as_str())
}

pub fn root(folder: &Path) -> Option<&Path> {
    folder.ancestors().find(|folder| folder.join(".git").symlink_metadata().is_ok())
}

fn records(output: &[u8]) -> impl Iterator<Item = &[u8]> {
    output.split(|byte| *byte == 0).filter(|record| !record.is_empty())
}

fn split_record(record: &[u8]) -> Result<(Vec<&str>, RepoPath), Problem> {
    let tab = record.iter().position(|byte| *byte == b'\t').ok_or_else(unexpected)?;
    let data = str::from_utf8(&record[..tab]).map_err(|_| unexpected())?;
    Ok((data.split_whitespace().collect(), RepoPath::new(&record[tab + 1..])))
}

fn entry(mode: &str, id: &str) -> Entry {
    let kind = match mode {
        "120000" => Kind::Symlink,
        "160000" => Kind::Submodule,
        "040000" => Kind::Folder,
        _ => Kind::File,
    };
    Entry { kind, id: id.to_string() }
}

fn unexpected() -> Problem {
    Problem::Git("unexpected output".to_string())
}
