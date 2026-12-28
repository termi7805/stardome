use std::collections::BTreeMap;
use std::fs::{self, DirBuilder, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};
use sha2::{Digest, Sha256};

use crate::config::personal;
use crate::history;
use crate::scope::hex;

const FORMAT: u64 = 1;
const LARGEST: u64 = 16 << 20;
const KEPT: usize = 5;

pub struct Store {
    folder: PathBuf,
    project: PathBuf,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Approval {
    pub digest: String,
    pub day: u64,
    pub pieces: BTreeMap<String, String>,
    pub parts: Option<BTreeMap<String, String>>,
}

pub type Approvals = BTreeMap<String, Vec<Approval>>;

pub fn digest<'a>(parts: impl IntoIterator<Item = &'a [u8]>) -> String {
    let mut hasher = Sha256::new();
    for part in parts {
        hasher.update((part.len() as u64).to_le_bytes());
        hasher.update(part);
    }
    hex(&hasher.finalize())
}

pub fn make(folder: &Path) -> io::Result<()> {
    if let Some(parent) = folder.parent() {
        fs::create_dir_all(parent)?;
    }
    let mut builder = DirBuilder::new();
    builder.recursive(true);
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(folder)
}

pub fn read(place: &Path, largest: u64) -> io::Result<Vec<u8>> {
    if !place.symlink_metadata()?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut bytes = Vec::new();
    File::open(place)?.take(largest + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > largest { Err(io::ErrorKind::FileTooLarge.into()) } else { Ok(bytes) }
}

fn is_inside(place: &Path, root: &Path) -> bool {
    let real = place.ancestors().find_map(|folder| folder.canonicalize().ok());
    let root = root.canonicalize().ok();
    real.zip(root).is_none_or(|(real, root)| real.starts_with(root))
}

impl Store {
    pub fn new(folder: Option<&Path>, project: &Path, roots: [&Path; 2]) -> Option<Self> {
        let folder = folder.filter(|folder| folder.is_absolute())?;
        let is_out = !roots.into_iter().any(|root| is_inside(folder, root));
        is_out.then(|| Self { folder: folder.to_path_buf(), project: project.to_path_buf() })
    }

    pub fn fetched(&self) -> PathBuf {
        self.folder.join("fetched")
    }

    fn name(&self) -> String {
        format!("{}.json", history::id(&self.project))
    }

    pub fn approvals(&self) -> Approvals {
        let read = || {
            let text = read(&self.folder.join(self.name()), LARGEST).ok()?;
            let value: Value = serde_json::from_slice(&text).ok()?;
            let is_ours = value["format"] == FORMAT && value["path"] == self.shown();
            let one = |one: &Value| {
                let texts = |map: &Value| -> Option<BTreeMap<String, String>> {
                    let pairs = map.as_object()?.iter();
                    pairs.map(|(name, sum)| Some((name.clone(), sum.as_str()?.into()))).collect()
                };
                Some(Approval {
                    digest: one["digest"].as_str()?.to_string(),
                    day: one["day"].as_u64()?,
                    pieces: texts(&one["files"])?,
                    parts: texts(&one["parts"]),
                })
            };
            let modules = value["modules"].as_object().filter(|_| is_ours)?.iter();
            modules
                .map(|(name, list)| {
                    let list = list.as_array()?.iter().map(one).collect::<Option<Vec<_>>>()?;
                    Some((name.clone(), list))
                })
                .collect::<Option<Approvals>>()
        };
        read().unwrap_or_default()
    }

    fn shown(&self) -> String {
        self.project.display().to_string()
    }

    fn save(&self, approvals: &Approvals) -> io::Result<()> {
        make(&self.folder)?;
        let one = |one: &Approval| {
            json!({
                "digest": one.digest, "day": one.day, "files": one.pieces, "parts": one.parts,
            })
        };
        let modules: BTreeMap<_, Vec<_>> =
            approvals.iter().map(|(name, list)| (name, list.iter().map(one).collect())).collect();
        let text = json!({"format": FORMAT, "path": self.shown(), "modules": modules});
        personal::put(&self.folder, &self.name(), &format!("{text}\n"))
    }

    pub fn approve(&self, module: &str, new: Approval) -> io::Result<()> {
        let mut approvals = self.approvals();
        let list = approvals.entry(module.to_string()).or_default();
        list.retain(|known| known.digest != new.digest);
        list.push(new);
        list.drain(..list.len().saturating_sub(KEPT));
        self.save(&approvals)
    }

    pub fn revoke(&self, module: &str) -> io::Result<bool> {
        let mut approvals = self.approvals();
        let had = approvals.remove(module).is_some();
        if had {
            self.save(&approvals)?;
        }
        Ok(had)
    }
}
