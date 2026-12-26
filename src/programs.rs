use std::env;
use std::path::{Path, PathBuf};

pub fn find(name: &str, root: &Path) -> Option<PathBuf> {
    let name = format!("{name}{}", env::consts::EXE_SUFFIX);
    let root = root.canonicalize().ok()?;
    env::split_paths(&env::var_os("PATH")?)
        .filter(|folder| folder.is_absolute())
        .map(|folder| folder.join(&name))
        .filter(|program| program.is_file())
        .find(|program| {
            let folder = program.parent().and_then(|folder| folder.canonicalize().ok());
            let real = program.canonicalize().ok();
            [folder, real].iter().flatten().all(|path| !path.starts_with(&root))
        })
}
