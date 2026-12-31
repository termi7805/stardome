use std::fs;
use std::io::{self, ErrorKind};
use std::path::PathBuf;

const LARGEST: u64 = 16 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    File,
    Folder,
    Link,
}

pub trait Disk {
    fn kind(&self, place: &str) -> io::Result<Kind>;
    fn link(&self, place: &str) -> io::Result<String>;
    fn read(&self, place: &str) -> io::Result<Vec<u8>>;
    fn list(&self, place: &str) -> io::Result<Vec<(String, Kind)>>;
}

pub struct Real;

impl Disk for Real {
    fn kind(&self, place: &str) -> io::Result<Kind> {
        Ok(sort(native(place).symlink_metadata()?.file_type()))
    }

    fn link(&self, place: &str) -> io::Result<String> {
        Ok(fs::read_link(native(place))?.to_string_lossy().into_owned())
    }

    fn read(&self, place: &str) -> io::Result<Vec<u8>> {
        let place = native(place);
        if place.symlink_metadata()?.len() > LARGEST {
            return Err(ErrorKind::FileTooLarge.into());
        }
        fs::read(place)
    }

    fn list(&self, place: &str) -> io::Result<Vec<(String, Kind)>> {
        let entries = fs::read_dir(native(place))?.map(|entry| {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            Ok((name, sort(entry.file_type()?)))
        });
        entries.collect()
    }
}

fn sort(kind: fs::FileType) -> Kind {
    if kind.is_symlink() {
        Kind::Link
    } else if kind.is_dir() {
        Kind::Folder
    } else {
        Kind::File
    }
}

fn native(place: &str) -> PathBuf {
    if cfg!(windows) { place.replace('/', "\\").into() } else { place.into() }
}

pub fn is_absent(error: &io::Error) -> bool {
    matches!(
        error.kind(),
        ErrorKind::NotFound | ErrorKind::NotADirectory | ErrorKind::InvalidFilename
    )
}
