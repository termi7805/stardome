use std::ffi::OsString;
use std::io;
use std::path::Path;
use std::sync::Arc;

use super::sites::{Outside, Refused};

pub const NAME: &str = "gate";

pub struct Gate;

impl Gate {
    pub fn open(_: &Path, _: &[String], _: &Arc<dyn Outside>) -> io::Result<Self> {
        Err(io::ErrorKind::Unsupported.into())
    }

    pub fn close(&self) -> Refused {
        Refused::default()
    }
}

pub fn relay(_: impl Iterator<Item = OsString>) -> Option<u8> {
    None
}
