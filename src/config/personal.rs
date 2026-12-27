use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::{env, iter};

use super::{LARGEST, Layer, Mistake, Modules, Wrong};
use crate::texts::Reason;

const FOLDER: &str = "stardome";
const FILE: &str = "settings.toml";

#[derive(Default)]
pub struct Personal {
    pub shown: Option<String>,
    pub text: Option<Vec<u8>>,
    pub layer: Layer,
    pub mistakes: Vec<Mistake>,
}

impl Personal {
    pub fn read(place: Option<&Path>, modules: Modules) -> Self {
        let Some(place) = place else { return Self::default() };
        let shown = Some(shown(place));
        let text = match text_in(place) {
            Ok(text) => text,
            Err(what) => {
                let mistakes = vec![Mistake { line: None, what }];
                return Self { shown, mistakes, ..Self::default() };
            }
        };
        let read = text.as_ref().map(|text| super::parse_default(text, modules));
        let (layer, mistakes) = match read.unwrap_or_else(|| Ok(Layer::default())) {
            Ok(layer) => (layer, Vec::new()),
            Err(mistakes) => (Layer::default(), mistakes),
        };
        Self { shown, text, layer, mistakes }
    }

    pub fn exists(&self) -> bool {
        self.text.is_some() || !self.mistakes.is_empty()
    }
}

pub fn place() -> Option<PathBuf> {
    let home = || env::home_dir().filter(|home| home.is_absolute());
    let set = |name| env::var_os(name).map(PathBuf::from).filter(|folder| folder.is_absolute());
    let folder = if cfg!(windows) {
        set("APPDATA")
    } else if cfg!(target_os = "macos") {
        home().map(|home| home.join("Library/Application Support"))
    } else {
        set("XDG_CONFIG_HOME").or_else(|| home().map(|home| home.join(".config")))
    };
    folder.map(|folder| folder.join(FOLDER).join(FILE))
}

fn shown(place: &Path) -> String {
    let home = env::home_dir().filter(|home| home.parent().is_some());
    match home.and_then(|home| place.strip_prefix(home).ok().map(Path::to_path_buf)) {
        Some(rest) => iter::once("~".as_ref()).chain(rest.iter()).collect::<PathBuf>(),
        None => place.to_path_buf(),
    }
    .display()
    .to_string()
}

fn text_in(place: &Path) -> Result<Option<Vec<u8>>, Wrong> {
    let unread = |reason| Wrong::Unread(Box::new(reason));
    let failed = |error: io::Error| unread(Reason::Unreadable(error.to_string()));
    let found = match fs::metadata(place) {
        Ok(found) => found,
        Err(error) => {
            let is_absent = error.kind() == io::ErrorKind::NotFound;
            return match is_absent && place.symlink_metadata().is_err() {
                true => Ok(None),
                false => Err(failed(error)),
            };
        }
    };
    if !found.is_file() {
        return Err(unread(Reason::NotAFile));
    }
    let mut text = Vec::new();
    let file = File::open(place).map_err(failed)?;
    file.take(LARGEST + 1).read_to_end(&mut text).map_err(failed)?;
    Ok(Some(text))
}

pub fn save(place: &Path, text: &str) -> io::Result<()> {
    if let Some(folder) = place.parent() {
        fs::create_dir_all(folder)?;
    }
    let place = match place.symlink_metadata() {
        Ok(_) => place.canonicalize()?,
        Err(_) => place.to_path_buf(),
    };
    let (Some(folder), Some(name)) = (place.parent(), place.file_name()) else {
        return Err(io::ErrorKind::InvalidInput.into());
    };
    put(folder, &name.to_string_lossy(), text)
}

pub fn put(root: &Path, file: &str, text: &str) -> io::Result<()> {
    let temporary = root.join(format!(".{file}.{}", std::process::id()));
    let created = File::options().write(true).create_new(true).open(&temporary);
    let written = created.and_then(|mut new| {
        new.write_all(text.as_bytes())?;
        match root.join(file).symlink_metadata() {
            Ok(old) if old.is_file() => new.set_permissions(old.permissions()),
            _ => Ok(()),
        }
    });
    let placed = written.and_then(|()| fs::rename(&temporary, root.join(file)));
    placed.inspect_err(|error| {
        if error.kind() != io::ErrorKind::AlreadyExists {
            let _ = fs::remove_file(&temporary);
        }
    })
}
