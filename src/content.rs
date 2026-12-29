use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Component, PathBuf};
use std::sync::{Arc, OnceLock};

use imara_diff::{Algorithm, Diff, InternedInput};

use crate::clean;

const BLOCK: usize = 4096;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RepoPath(Vec<u8>);

impl RepoPath {
    pub fn new(bytes: impl Into<Vec<u8>>) -> Self {
        Self(bytes.into())
    }

    pub fn as_bytes(&self) -> &[u8] {
        &self.0
    }

    pub fn shown(&self) -> String {
        clean::path(&self.0)
    }

    pub(crate) fn inside(&self) -> Option<PathBuf> {
        #[cfg(unix)]
        let path = {
            use std::os::unix::ffi::OsStringExt;
            PathBuf::from(std::ffi::OsString::from_vec(self.0.clone()))
        };
        #[cfg(not(unix))]
        let path = PathBuf::from(String::from_utf8(self.0.clone()).ok()?);
        let plain = path.components().all(|part| matches!(part, Component::Normal(_)));
        let mut parts = self.0.split(|byte| *byte == b'/');
        let whole = parts
            .all(|part| !part.is_empty() && part != b"." && !part.eq_ignore_ascii_case(b".git"));
        (plain && whole).then_some(path)
    }
}

#[derive(Debug)]
pub(crate) struct Content {
    pub bytes: Vec<u8>,
    starts: Vec<u32>,
    characters: OnceLock<Vec<usize>>,
}

impl Content {
    pub fn new(bytes: Vec<u8>) -> Self {
        let mut starts = Vec::new();
        if !bytes.is_empty() {
            starts.push(0);
            let breaks = bytes.iter().enumerate().filter(|(_, byte)| **byte == b'\n');
            starts.extend(
                breaks.map(|(at, _)| at as u32 + 1).filter(|at| (*at as usize) < bytes.len()),
            );
        }
        starts.shrink_to_fit();
        Self { bytes, starts, characters: OnceLock::new() }
    }

    pub fn weight(&self) -> u64 {
        (self.bytes.len() + self.starts.len() * size_of::<u32>()) as u64
    }

    fn lines(&self) -> impl Iterator<Item = &[u8]> {
        (1..=self.starts.len()).map(|number| self.line(number))
    }

    fn line(&self, number: usize) -> &[u8] {
        let line = &self.bytes[self.line_range(number)];
        line.strip_suffix(b"\r").unwrap_or(line)
    }

    fn line_range(&self, number: usize) -> Range<usize> {
        let start = self.starts[number - 1] as usize;
        let end = self.starts.get(number).map_or(self.bytes.len(), |next| *next as usize);
        start..if self.bytes[start..end].ends_with(b"\n") { end - 1 } else { end }
    }

    fn characters_until(&self, offset: usize) -> usize {
        let blocks = self.characters.get_or_init(|| {
            let mut total = 0;
            let counts = self.bytes.chunks(BLOCK).map(|block| {
                total += characters(block);
                total
            });
            [0].into_iter().chain(counts).collect()
        });
        let block = offset / BLOCK;
        blocks[block] + characters(&self.bytes[block * BLOCK..offset])
    }

    pub fn same_lines(&self, other: &Self) -> bool {
        self.lines().eq(other.lines())
    }
}

#[derive(Debug)]
pub struct Version {
    pub path: RepoPath,
    pub symlink: bool,
    pub(crate) content: Arc<Content>,
}

impl Version {
    pub fn bytes(&self) -> &[u8] {
        &self.content.bytes
    }

    pub fn is_binary(&self) -> bool {
        self.bytes().iter().take(8000).any(|byte| *byte == 0)
    }

    pub fn line_count(&self) -> usize {
        self.content.starts.len()
    }

    pub fn lines(&self) -> impl Iterator<Item = (usize, &[u8])> {
        self.content.lines().enumerate().map(|(index, line)| (index + 1, line))
    }

    pub fn line_range(&self, number: usize) -> Option<Range<usize>> {
        (1..=self.line_count()).contains(&number).then(|| self.content.line_range(number))
    }

    pub(crate) fn line_of(&self, offset: usize) -> usize {
        self.content.starts.partition_point(|start| *start as usize <= offset).max(1)
    }

    pub(crate) fn position(&self, offset: usize) -> (usize, usize) {
        let starts = &self.content.starts;
        let line = self.line_of(offset);
        let start = starts.get(line - 1).map_or(0, |start| *start as usize);
        let content = &self.content;
        let column = content.characters_until(offset) - content.characters_until(start) + 1;
        (line, column)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    Before,
    After,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hunk {
    pub removed: Range<usize>,
    pub added: Range<usize>,
}

#[derive(Debug)]
pub struct File {
    pub before: Option<Arc<Version>>,
    pub after: Option<Arc<Version>>,
    pub hunks: Vec<Hunk>,
}

impl File {
    pub(crate) fn new(before: Option<Arc<Version>>, after: Option<Arc<Version>>) -> Self {
        let lines = |version: &Option<Arc<Version>>| version.as_ref().map_or(0, |v| v.line_count());
        let hunks = match (&before, &after) {
            (Some(before), Some(after)) => compare(&before.content, &after.content),
            _ => vec![Hunk { removed: 1..lines(&before) + 1, added: 1..lines(&after) + 1 }],
        };
        Self { before, after, hunks }
    }

    pub fn side(&self, side: Side) -> Option<&Arc<Version>> {
        match side {
            Side::Before => self.before.as_ref(),
            Side::After => self.after.as_ref(),
        }
    }

    pub(crate) fn line_before(&self, line: usize) -> Option<usize> {
        let following = self.hunks.partition_point(|hunk| hunk.added.start <= line);
        let Some(hunk) = following.checked_sub(1).map(|index| &self.hunks[index]) else {
            return Some(line);
        };
        (!hunk.added.contains(&line)).then(|| line - hunk.added.end + hunk.removed.end)
    }
}

fn characters(bytes: &[u8]) -> usize {
    bytes.iter().filter(|byte| **byte & 0xc0 != 0x80).count()
}

fn compare(before: &Content, after: &Content) -> Vec<Hunk> {
    let mut input = InternedInput::default();
    input.update_before(before.lines());
    input.update_after(after.lines());
    let mut diff = Diff::compute(Algorithm::Histogram, &input);
    diff.postprocess_lines(&input);
    let lines = |range: Range<u32>| range.start as usize + 1..range.end as usize + 1;
    diff.hunks()
        .map(|hunk| Hunk { removed: lines(hunk.before), added: lines(hunk.after) })
        .collect()
}

#[derive(Debug, Default)]
pub struct Change {
    pub files: Vec<File>,
    pub undated: bool,
    pub starting: bool,
    pub skipped: BTreeSet<RepoPath>,
    places: BTreeMap<(Side, RepoPath), usize>,
}

impl Change {
    pub(crate) fn new(files: Vec<File>) -> Self {
        let mut places = BTreeMap::new();
        for (index, file) in files.iter().enumerate() {
            for side in [Side::Before, Side::After] {
                if let Some(version) = file.side(side) {
                    places.insert((side, version.path.clone()), index);
                }
            }
        }
        Self { files, places, ..Self::default() }
    }

    pub fn file(&self, side: Side, path: &RepoPath) -> Option<&File> {
        self.places.get(&(side, path.clone())).map(|index| &self.files[*index])
    }

    pub(crate) fn starting_point(&self) -> Self {
        let before = self.files.iter().filter_map(|file| file.before.clone());
        let files = before.map(|version| File::new(None, Some(version))).collect();
        Self { starting: true, ..Self::new(files) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(text: &str) -> Option<Arc<Version>> {
        let content = Arc::new(Content::new(text.as_bytes().to_vec()));
        Some(Arc::new(Version { path: RepoPath::new("a"), symlink: false, content }))
    }

    #[test]
    fn a_line_is_followed_to_where_it_was() {
        let file = File::new(version("a\nb\nc\nd\n"), version("x\na\nc\nd\ny"));
        let before: Vec<_> = (1..=5).map(|line| file.line_before(line)).collect();
        assert_eq!(before, [None, Some(1), Some(3), Some(4), None]);
    }

    #[test]
    fn line_endings_are_not_a_difference() {
        let file = File::new(version("a\r\nb\r\n"), version("a\nb\nc"));
        assert_eq!(file.hunks, [Hunk { removed: 3..3, added: 3..4 }]);
    }

    #[test]
    fn positions_count_characters() {
        let version = version("one\nñandú x\n").unwrap();
        assert_eq!(version.position(12), (2, 7));
        assert_eq!(version.line_range(2), Some(4..13));
        assert_eq!(version.line_range(3), None);
    }

    #[test]
    fn columns_are_right_far_into_a_long_line() {
        let version = version(&format!("x\n{}", "ñ".repeat(3 * BLOCK))).unwrap();
        assert_eq!(version.position(2 + 5 * BLOCK), (2, 5 * BLOCK / 2 + 1));
        assert_eq!(version.position(version.bytes().len()), (2, 3 * BLOCK + 1));
    }

    #[test]
    fn a_path_never_leaves_the_folder() {
        for outside in ["../a", "a/../../b", "/etc/passwd", "a//b", "./a", "", ".GIT/config"] {
            assert_eq!(RepoPath::new(outside).inside(), None, "{outside}");
        }
        assert!(RepoPath::new("a/..b/c").inside().is_some());
    }
}
