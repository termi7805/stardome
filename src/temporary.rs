use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};
use std::{env, fs, io, path, process};

use crate::content::RepoPath;

static WRITTEN: AtomicUsize = AtomicUsize::new(0);

pub struct Temporary(PathBuf);

impl Temporary {
    pub fn write(files: &[(&RepoPath, &[u8])]) -> io::Result<Self> {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
        let turn = WRITTEN.fetch_add(1, Ordering::Relaxed);
        let name = format!("stardome-{}-{}-{turn}", process::id(), now.as_nanos());
        let folder = path::absolute(env::temp_dir())?.join(name);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut fs::DirBuilder::new(), 0o700)
            .create(&folder)?;
        #[cfg(not(unix))]
        fs::create_dir(&folder)?;
        let new = Self(folder);
        for (path, text) in files {
            let Some(path) = path.inside().map(|path| new.0.join(path)) else { continue };
            fs::create_dir_all(path.parent().unwrap_or(&new.0))?;
            fs::write(path, text)?;
        }
        Ok(new)
    }

    pub fn folder(&self) -> &Path {
        &self.0
    }
}

impl Drop for Temporary {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
