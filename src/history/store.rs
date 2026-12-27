use std::collections::{BTreeMap, BTreeSet};
use std::fs::{self, DirBuilder, File, TryLockError};
use std::hash::{BuildHasher, RandomState};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config::personal;
use crate::dependencies::toolbox;
use crate::module::Severity;
use crate::scope::hex;

const FORMAT: u64 = 1;
const SWITCH: &str = "on";
const LOCK: &str = "lock";
const ENDING: &str = "json";
const LARGEST: usize = 4 << 20;
const MOST_CHANGES: usize = 500;
const MOST_PROJECTS: usize = 200;
const PATIENCE: Duration = Duration::from_secs(3);
const PAUSE: Duration = Duration::from_millis(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    NoFolder,
    Busy,
    Unreadable(String),
    Unwritten(String),
    Damaged(String),
    Newer(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct Author {
    pub agent: Option<String>,
    pub model: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    pub rule: String,
    pub severity: Severity,
    pub count: usize,
    pub day: u64,
    pub author: Author,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Reviewed {
    pub number: u64,
    pub branch: String,
    pub base: String,
    pub first: u64,
    pub last: u64,
    pub authors: BTreeSet<Author>,
    pub modules: BTreeSet<String>,
    pub open: BTreeMap<String, usize>,
    pub found: Vec<Found>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Decision {
    pub id: String,
    pub accepted: bool,
    pub day: u64,
    pub since: u64,
    pub text: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Project {
    pub path: String,
    pub salt: String,
    pub next: u64,
    pub changes: Vec<Reviewed>,
    pub decisions: Vec<Decision>,
}

#[derive(Clone)]
pub struct Store {
    pub folder: PathBuf,
}

pub fn place() -> Option<PathBuf> {
    toolbox::data_folder().map(|folder| folder.join("history"))
}

pub fn id(path: &Path) -> String {
    digest(&[path.as_os_str().as_encoded_bytes()])
}

pub fn digest(parts: &[&[u8]]) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    hex(&hasher.finalize()[..8])
}

fn salt() -> String {
    let random = [RandomState::new(), RandomState::new()].map(|one| one.hash_one("stardome"));
    digest(&random.each_ref().map(|part| part.to_le_bytes()).each_ref().map(|part| &part[..]))
}

fn unwritten(error: io::Error) -> Trouble {
    Trouble::Unwritten(error.to_string())
}

fn unreadable(error: io::Error) -> Trouble {
    Trouble::Unreadable(error.to_string())
}

fn is_absent(error: &io::Error) -> bool {
    error.kind() == io::ErrorKind::NotFound
}

impl Store {
    pub fn new(folder: Option<&Path>) -> Result<Self, Trouble> {
        folder.map(|folder| Self { folder: folder.to_path_buf() }).ok_or(Trouble::NoFolder)
    }

    pub fn is_on(&self) -> bool {
        self.folder.join(SWITCH).is_file()
    }

    pub fn turn(&self, on: bool) -> Result<(), Trouble> {
        let place = self.folder.join(SWITCH);
        if on {
            self.prepare()?;
            return File::create(place).map(drop).map_err(unwritten);
        }
        match fs::remove_file(place) {
            Err(error) if !is_absent(&error) => Err(unwritten(error)),
            _ => Ok(()),
        }
    }

    fn prepare(&self) -> Result<(), Trouble> {
        let mut builder = DirBuilder::new();
        builder.recursive(true);
        if let Some(parent) = self.folder.parent() {
            builder.create(parent).map_err(unwritten)?;
        }
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(&self.folder).map_err(unwritten)
    }

    fn lock(&self) -> Result<File, Trouble> {
        self.prepare()?;
        let mut options = File::options();
        let file = options.create(true).truncate(false).write(true).open(self.folder.join(LOCK));
        let file = file.map_err(unwritten)?;
        let start = Instant::now();
        loop {
            match file.try_lock() {
                Ok(()) => return Ok(file),
                Err(TryLockError::Error(error)) => return Err(unwritten(error)),
                Err(TryLockError::WouldBlock) if start.elapsed() > PATIENCE => {
                    return Err(Trouble::Busy);
                }
                Err(TryLockError::WouldBlock) => thread::sleep(PAUSE),
            }
        }
    }

    fn file(&self, id: &str) -> PathBuf {
        self.folder.join(format!("{id}.{ENDING}"))
    }

    pub fn ids(&self) -> Result<Vec<String>, Trouble> {
        let entries = match fs::read_dir(&self.folder) {
            Err(error) if is_absent(&error) => return Ok(Vec::new()),
            entries => entries.map_err(unreadable)?,
        };
        let names = entries.flatten().filter_map(|entry| entry.file_name().into_string().ok());
        let mut ids: Vec<_> = names
            .filter_map(|name| name.strip_suffix(&format!(".{ENDING}")).map(str::to_string))
            .filter(|id| is_id(id))
            .collect();
        ids.sort();
        Ok(ids)
    }

    pub fn read(&self, id: &str) -> Result<Option<Project>, Trouble> {
        let place = self.file(id);
        let file = match File::open(&place) {
            Err(error) if is_absent(&error) => return Ok(None),
            file => file.map_err(unreadable)?,
        };
        let mut text = Vec::new();
        file.take(2 * LARGEST as u64).read_to_end(&mut text).map_err(unreadable)?;
        let shown = place.display().to_string();
        let value: Value =
            serde_json::from_slice(&text).map_err(|_| Trouble::Damaged(shown.clone()))?;
        match value["format"].as_u64() {
            Some(FORMAT) => {}
            Some(other) if other > FORMAT => return Err(Trouble::Newer(shown)),
            _ => return Err(Trouble::Damaged(shown)),
        }
        read_project(&value).map(Some).ok_or(Trouble::Damaged(shown))
    }

    pub fn change<T>(
        &self,
        root: &Path,
        change: impl FnOnce(&mut Project) -> T,
    ) -> Result<T, Trouble> {
        let _lock = self.lock()?;
        let id = id(root);
        let known = self.read(&id)?;
        if known.is_none() {
            self.make_room()?;
        }
        let mut project = known.unwrap_or_else(|| Project {
            path: root.display().to_string(),
            salt: salt(),
            next: 1,
            ..Project::default()
        });
        let done = change(&mut project);
        let extra = project.changes.len().saturating_sub(MOST_CHANGES);
        project.changes.drain(..extra);
        let mut text = written(&project);
        while text.len() > LARGEST && !project.changes.is_empty() {
            let half = project.changes.len().div_ceil(2);
            project.changes.drain(..half);
            text = written(&project);
        }
        let name = format!("{id}.{ENDING}");
        personal::put(&self.folder, &name, &text).map_err(unwritten)?;
        Ok(done)
    }

    fn make_room(&self) -> Result<(), Trouble> {
        let ids = self.ids()?;
        let extra = (ids.len() + 1).saturating_sub(MOST_PROJECTS);
        if extra == 0 {
            return Ok(());
        }
        let mut places: Vec<_> = ids.iter().map(|id| self.file(id)).collect();
        places.sort_by_key(|place| place.metadata().and_then(|found| found.modified()).ok());
        places.iter().take(extra).try_for_each(fs::remove_file).map_err(unwritten)
    }

    pub fn delete(&self, id: Option<&str>) -> Result<usize, Trouble> {
        if self.folder.symlink_metadata().is_err() {
            return Ok(0);
        }
        let _lock = self.lock()?;
        let mut ids = self.ids()?;
        ids.retain(|one| id.is_none_or(|id| id == one));
        ids.iter().try_for_each(|id| fs::remove_file(self.file(id))).map_err(unwritten)?;
        Ok(ids.len())
    }
}

pub fn is_id(text: &str) -> bool {
    text.len() == 16 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn severity(severity: Severity) -> &'static str {
    match severity {
        Severity::High => "high",
        Severity::Medium => "medium",
        Severity::Low => "low",
    }
}

fn read_severity(value: &Value) -> Option<Severity> {
    [Severity::High, Severity::Medium, Severity::Low]
        .into_iter()
        .find(|one| value.as_str() == Some(severity(*one)))
}

pub fn author(Author { agent, model }: &Author) -> Value {
    json!({"agent": agent, "model": model})
}

fn written(project: &Project) -> String {
    let found = |one: &Found| {
        json!({
            "rule": one.rule,
            "severity": severity(one.severity),
            "count": one.count,
            "day": one.day,
            "agent": one.author.agent,
            "model": one.author.model,
        })
    };
    let change = |one: &Reviewed| {
        json!({
            "number": one.number,
            "branch": one.branch,
            "base": one.base,
            "first": one.first,
            "last": one.last,
            "authors": one.authors.iter().map(author).collect::<Vec<_>>(),
            "modules": one.modules,
            "open": one.open,
            "found": one.found.iter().map(found).collect::<Vec<_>>(),
        })
    };
    let decision = |one: &Decision| {
        json!({
            "id": one.id,
            "accepted": one.accepted,
            "day": one.day,
            "since": one.since,
            "text": one.text,
        })
    };
    let text = json!({
        "format": FORMAT,
        "path": project.path,
        "salt": project.salt,
        "next": project.next,
        "changes": project.changes.iter().map(change).collect::<Vec<_>>(),
        "decisions": project.decisions.iter().map(decision).collect::<Vec<_>>(),
    });
    format!("{text}\n")
}

fn text(value: &Value) -> Option<String> {
    value.as_str().map(str::to_string)
}

fn size(value: &Value) -> Option<usize> {
    value.as_u64().and_then(|size| u32::try_from(size).ok()).map(|size| size as usize)
}

fn read_author(value: &Value) -> Author {
    Author { agent: text(&value["agent"]), model: text(&value["model"]) }
}

fn read_all<T>(value: &Value, read: impl Fn(&Value) -> Option<T>) -> Option<Vec<T>> {
    value.as_array()?.iter().map(read).collect()
}

fn read_project(value: &Value) -> Option<Project> {
    let found = |one: &Value| {
        Some(Found {
            rule: text(&one["rule"])?,
            severity: read_severity(&one["severity"])?,
            count: size(&one["count"])?,
            day: read_day(&one["day"])?,
            author: read_author(one),
        })
    };
    let change = |one: &Value| {
        let open = one["open"].as_object()?.iter();
        Some(Reviewed {
            number: one["number"].as_u64()?,
            branch: text(&one["branch"])?,
            base: text(&one["base"])?,
            first: read_day(&one["first"])?,
            last: read_day(&one["last"])?,
            authors: read_all(&one["authors"], |one| Some(read_author(one)))?.into_iter().collect(),
            modules: read_all(&one["modules"], text)?.into_iter().collect(),
            open: open
                .map(|(rule, count)| Some((rule.clone(), size(count)?)))
                .collect::<Option<_>>()?,
            found: read_all(&one["found"], found)?,
        })
    };
    let decision = |one: &Value| {
        Some(Decision {
            id: text(&one["id"])?,
            accepted: one["accepted"].as_bool()?,
            day: read_day(&one["day"])?,
            since: one["since"].as_u64()?,
            text: text(&one["text"])?,
        })
    };
    Some(Project {
        path: text(&value["path"])?,
        salt: text(&value["salt"])?,
        next: value["next"].as_u64().filter(|next| *next < u64::MAX / 2)?,
        changes: read_all(&value["changes"], change)?,
        decisions: read_all(&value["decisions"], decision)?,
    })
}

fn read_day(value: &Value) -> Option<u64> {
    value.as_u64().filter(|day| *day < 1 << 24)
}
