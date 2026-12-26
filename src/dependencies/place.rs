use std::ops::Range;

use memchr::memmem;

use super::scanner::Package;
use crate::content::Version;

const NEAR: usize = 12;
const LOCAL: [&[u8]; 5] =
    [b"editable = ", b"virtual = ", b"directory = ", b"path = ", b"workspace = "];

pub struct Finder {
    text: Vec<u8>,
    folds: bool,
}

impl Finder {
    pub fn new(version: &Version, ecosystem: &str) -> Self {
        let folds = ecosystem == "PyPI";
        Self { text: fold(version.bytes(), folds), folds }
    }

    pub fn find(&self, package: &Package) -> Option<Range<usize>> {
        let version = fold(package.version.trim_start_matches('v').as_bytes(), self.folds);
        let short = package.name.rsplit(':').next().unwrap_or(&package.name);
        let names = [&package.name[..], short];
        let names = names.iter().take(if short == package.name { 1 } else { 2 });
        let in_modules = format!("node_modules/{}\"", package.name);
        let entries = memmem::find_iter(&self.text, in_modules.as_bytes());
        let entries = entries.map(|at| at + "node_modules/".len()..at + in_modules.len() - 1);
        let entry = entries.filter_map(|name| self.with_version(name, &version)).next();
        entry.or_else(|| {
            names.into_iter().find_map(|name| {
                let name = fold(name.as_bytes(), self.folds);
                [&b"-_./"[..], b"-_"].into_iter().find_map(|more| {
                    let places = memmem::find_iter(&self.text, &name);
                    let places = places.map(|at| at..at + name.len());
                    let mut whole = places.filter(|place| self.stands_alone(place, more));
                    whole.find_map(|name| self.with_version(name, &version))
                })
            })
        })
    }

    pub fn is_local(&self, place: &Range<usize>) -> bool {
        let rest = &self.text[place.start..];
        let end = memmem::find(rest, b"[[").unwrap_or(rest.len());
        let block = &rest[..end];
        let source = memmem::find(block, b"\nsource = {").map(|at| &block[at + 1..]);
        source.is_some_and(|source| {
            let end = memchr::memchr(b'\n', source).unwrap_or(source.len());
            LOCAL.iter().any(|key| memmem::find(&source[..end], key).is_some())
        })
    }

    fn with_version(&self, name: Range<usize>, version: &[u8]) -> Option<Range<usize>> {
        if version.is_empty() {
            return Some(name);
        }
        let rest = &self.text[name.end..];
        let mut breaks = memchr::memchr_iter(b'\n', rest);
        let end = breaks.nth(NEAR).unwrap_or(rest.len()).min(4096);
        let places = memmem::find_iter(&rest[..end], version);
        let places = places.map(|at| name.end + at..name.end + at + version.len());
        let mut whole = places.filter(|place| self.stands_alone(place, b"-_.+"));
        let version = whole.next()?;
        let between = &self.text[name.end..version.start];
        let repeats = memmem::find_iter(between, &self.text[name.clone()]);
        let mut repeats = repeats.map(|at| name.end + at..name.end + at + name.len());
        let repeats = repeats.any(|place| self.stands_alone(&place, b"-_./"));
        (!repeats).then_some(name.start..version.end)
    }

    fn stands_alone(&self, place: &Range<usize>, more: &[u8]) -> bool {
        let joins = |byte: &u8| byte.is_ascii_alphanumeric() || more.contains(byte);
        let before = place.start.checked_sub(1).and_then(|at| self.text.get(at));
        let starts = before.is_none_or(|byte| !joins(byte) || *byte == b'v');
        starts && !self.text.get(place.end).is_some_and(joins)
    }
}

fn fold(text: &[u8], folds: bool) -> Vec<u8> {
    let fold = |byte: &u8| match byte {
        b'_' | b'.' if folds => b'-',
        byte if folds => byte.to_ascii_lowercase(),
        byte => *byte,
    };
    text.iter().map(fold).collect()
}
