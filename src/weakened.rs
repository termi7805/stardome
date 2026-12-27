use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, OnceLock};

use regex::bytes::{Regex, RegexBuilder};

use crate::clean;
use crate::content::{Change, File, RepoPath, Side, Version};
use crate::module::{Finding, Location, Report, Severity};
use crate::texts::Lang;
use crate::traps::is_test_file;
use crate::traps::lexer::{self, Kind, Source, digest};

const LARGEST: usize = 32 << 20;
const MOST_FINDINGS: usize = 200;
const SHOWN: usize = 80;
const FURTHEST: usize = 16 << 10;

pub struct Pattern {
    written: &'static str,
    ready: OnceLock<Regex>,
}

impl Pattern {
    pub const fn new(written: &'static str) -> Self {
        Self { written, ready: OnceLock::new() }
    }

    pub fn regex(&self) -> &Regex {
        self.ready.get_or_init(|| {
            let mut builder = RegexBuilder::new(self.written);
            builder.unicode(false).multi_line(true).size_limit(LARGEST).dfa_size_limit(4 << 20);
            builder.build().unwrap_or_else(|error| panic!("{}: {error}", self.written))
        })
    }

    pub fn is_in(&self, text: &[u8]) -> bool {
        self.regex().is_match(text)
    }

    pub fn all<'a>(&'a self, text: &'a [u8]) -> impl Iterator<Item = Range<usize>> + 'a {
        self.regex().find_iter(text).map(|found| found.range())
    }

    pub fn parts<'a>(
        &'a self,
        text: &'a [u8],
    ) -> impl Iterator<Item = regex::bytes::Captures<'a>> + 'a {
        self.regex().captures_iter(text)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Script,
    Python,
    Go,
    Rust,
    Jvm,
    CSharp,
    Php,
    Ruby,
}

impl Language {
    pub fn of(path: &str) -> Option<Self> {
        let ending = path.rsplit_once('.')?.1.to_ascii_lowercase();
        Some(match &ending[..] {
            "js" | "jsx" | "mjs" | "cjs" | "ts" | "tsx" | "mts" | "cts" | "vue" | "svelte"
            | "astro" => Self::Script,
            "py" => Self::Python,
            "go" => Self::Go,
            "rs" => Self::Rust,
            "java" | "kt" | "kts" => Self::Jvm,
            "cs" => Self::CSharp,
            "php" => Self::Php,
            "rb" => Self::Ruby,
            _ => return None,
        })
    }
}

pub struct Text {
    pub bytes: Vec<u8>,
    strings: Vec<Range<usize>>,
    brackets: Vec<(usize, usize)>,
}

impl Text {
    pub fn read(path: &str, bytes: &[u8], language: Language) -> Option<Self> {
        let known = match language {
            Language::Python => Some(lexer::Language::Python),
            Language::Rust => Some(lexer::Language::Rust),
            Language::Script if path.ends_with(".ts") => Some(lexer::Language::TypeScript),
            Language::Script
                if ["js", "jsx", "mjs", "cjs", "tsx"]
                    .iter()
                    .any(|e| path.rsplit_once('.').is_some_and(|(_, ending)| ending == *e)) =>
            {
                Some(lexer::Language::JavaScript)
            }
            _ => None,
        };
        let Some(known) = known else { return Some(plain(bytes, language).pair()) };
        let source = Source::read(bytes, known)?;
        let texts = source.tokens.iter().enumerate().filter(|(_, token)| token.kind == Kind::Text);
        let strings = texts.map(|(index, _)| source.range(index)).collect();
        let mut text = Self { bytes: bytes.to_vec(), strings, brackets: Vec::new() };
        for comment in &source.comments {
            text.blank(comment.clone());
        }
        Some(text.pair())
    }

    fn blank(&mut self, range: Range<usize>) {
        for byte in &mut self.bytes[range] {
            if *byte != b'\n' {
                *byte = b' ';
            }
        }
    }

    pub fn is_quoted(&self, range: &Range<usize>) -> bool {
        let next = self.strings.partition_point(|text| text.start < range.start);
        next > 0 && self.strings[next - 1].end >= range.end
    }

    pub fn close(&self, open: usize) -> Option<usize> {
        let index = self.brackets.binary_search_by_key(&open, |pair| pair.0).ok()?;
        Some(self.brackets[index].1).filter(|end| end - open <= FURTHEST)
    }

    fn pair(mut self) -> Self {
        let (mut at, mut next, mut open) = (0, 0, Vec::new());
        while at < self.bytes.len() {
            if let Some(text) = self.strings.get(next).filter(|text| text.start <= at) {
                at = at.max(text.end);
                next += 1;
                continue;
            }
            match self.bytes[at] {
                b'(' | b'[' | b'{' => open.push(at),
                b')' | b']' | b'}' => {
                    self.brackets.extend(open.pop().map(|start| (start, at + 1)));
                }
                _ => {}
            }
            at += 1;
        }
        self.brackets.sort_unstable();
        self
    }
}

fn plain(bytes: &[u8], language: Language) -> Text {
    let mut text = Text { bytes: bytes.to_vec(), strings: Vec::new(), brackets: Vec::new() };
    let slashes = language != Language::Ruby;
    let hashes = matches!(language, Language::Ruby | Language::Php);
    let line_end = |at: usize| memchr::memchr(b'\n', &bytes[at..]).map_or(bytes.len(), |n| at + n);
    let mut at = 0;
    while at < bytes.len() {
        let rest = &bytes[at..];
        let first = at == 0 || bytes[at - 1].is_ascii_whitespace();
        match rest[0] {
            b'/' if slashes && rest.starts_with(b"//") => {
                let end = line_end(at);
                text.blank(at..end);
                at = end;
            }
            b'/' if slashes && rest.starts_with(b"/*") => {
                let close = memchr::memmem::find(&rest[2..], b"*/");
                let end = close.map_or(bytes.len(), |n| at + n + 4);
                text.blank(at..end);
                at = end;
            }
            b'#' if hashes && first && !(rest.starts_with(b"#[") && language == Language::Php) => {
                let end = line_end(at);
                text.blank(at..end);
                at = end;
            }
            b'=' if language == Language::Ruby
                && rest.starts_with(b"=begin")
                && (at == 0 || bytes[at - 1] == b'\n') =>
            {
                let close = memchr::memmem::find(rest, b"\n=end");
                let end = close.map_or(bytes.len(), |n| at + n + 5);
                text.blank(at..end);
                at = end;
            }
            quote @ (b'"' | b'\'' | b'`') => {
                let triple = rest.starts_with(b"\"\"\"")
                    && matches!(language, Language::Jvm | Language::CSharp);
                let many = triple || (quote == b'`' && language == Language::Go);
                let raw = many || (language == Language::CSharp && at > 0 && bytes[at - 1] == b'@');
                let mark: &[u8] = if triple { b"\"\"\"" } else { &rest[..1] };
                let mut end = at + mark.len();
                while end < bytes.len() && !bytes[end..].starts_with(mark) {
                    match bytes[end] {
                        b'\\' if !raw => end += 2,
                        b'\n' if !many => break,
                        _ => end += 1,
                    }
                }
                let end = (end + mark.len()).min(bytes.len());
                text.strings.push(at..end);
                at = end;
            }
            _ => at += 1,
        }
    }
    text
}

pub fn quote(bytes: &[u8]) -> String {
    let text = String::from_utf8_lossy(bytes);
    let mut short: String =
        text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(SHOWN + 1).collect();
    if short.chars().count() > SHOWN {
        short.pop();
        short.push('…');
    }
    clean::text(&short)
}

fn folder_words(path: &str) -> Vec<String> {
    let lower = path.to_ascii_lowercase();
    let folders = lower.split('/').rev().skip(1);
    folders.map(|part| part.trim_start_matches(['.', '_']).to_string()).collect()
}

pub fn is_test(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let stem = name.split('.').next().unwrap_or_default();
    is_test_file(path)
        || ["test", "tests", "_spec"].iter().any(|ending| stem.ends_with(ending))
        || folder_words(path).iter().any(|part| {
            matches!(&part[..], "fixtures" | "testdata" | "testing" | "mocks" | "spec")
                || part.starts_with("test-")
                || ["-test", "_test", "tests"].iter().any(|ending| part.ends_with(ending))
                || part == "test"
        })
}

pub fn is_aside(path: &str) -> bool {
    is_test(path)
        || folder_words(path).iter().any(|part| {
            matches!(
                &part[..],
                "example"
                    | "examples"
                    | "sample"
                    | "samples"
                    | "demo"
                    | "demos"
                    | "doc"
                    | "docs"
                    | "docs_src"
                    | "benchmarks"
                    | "vendor"
                    | "node_modules"
                    | "third_party"
                    | "devcontainer"
                    | "playground"
                    | "integration"
                    | "templates"
                    | "stubs"
            )
        })
}

pub fn path(version: &Version) -> String {
    String::from_utf8_lossy(version.path.as_bytes()).into_owned()
}

pub fn removed(file: &File, at: usize) -> Option<(&[u8], usize)> {
    let (before, after) = (file.before.as_ref()?, file.after.as_ref()?);
    let line = after.position(at).0;
    let near = |hunk: &&crate::content::Hunk| hunk.added.start <= line && line <= hunk.added.end;
    let hunk = file.hunks.iter().find(near)?;
    if hunk.removed.is_empty() {
        return None;
    }
    let start = before.line_range(hunk.removed.start)?.start;
    let end = before.line_range(hunk.removed.end - 1)?.end;
    Some((&before.bytes()[start..end], start))
}

pub struct Mark<F> {
    pub fact: F,
    pub kind: u64,
    pub text: u64,
    pub range: Range<usize>,
}

impl<F> Mark<F> {
    pub fn new(fact: F, kind: &str, text: &[u8], range: Range<usize>) -> Self {
        let words: Vec<_> =
            text.split(|byte| !byte.is_ascii_graphic()).filter(|word| !word.is_empty()).collect();
        Self { fact, kind: digest(kind), text: digest(words), range }
    }
}

pub fn surplus<F>(before: &[Vec<Mark<F>>], after: Vec<Vec<Mark<F>>>) -> Vec<(usize, Mark<F>)> {
    let mut same: HashMap<(u64, u64), usize> = HashMap::new();
    let mut own: Vec<HashMap<u64, usize>> = before.iter().map(|_| HashMap::new()).collect();
    for (index, mark) in
        before.iter().enumerate().flat_map(|(i, list)| list.iter().map(move |m| (i, m)))
    {
        *same.entry((mark.kind, mark.text)).or_default() += 1;
        *own[index].entry(mark.kind).or_default() += 1;
    }
    let mut left = Vec::new();
    for (index, mark) in
        after.into_iter().enumerate().flat_map(|(i, list)| list.into_iter().map(move |m| (i, m)))
    {
        match same.get_mut(&(mark.kind, mark.text)).filter(|count| **count > 0) {
            Some(count) => {
                *count -= 1;
                if let Some(mine) = own[index].get_mut(&mark.kind) {
                    *mine = mine.saturating_sub(1);
                }
            }
            None => left.push((index, mark)),
        }
    }
    left.retain(|(index, mark)| match own[*index].get_mut(&mark.kind).filter(|n| **n > 0) {
        Some(count) => {
            *count -= 1;
            false
        }
        None => true,
    });
    left
}

pub struct Told {
    pub file: usize,
    pub side: Side,
    pub range: Range<usize>,
    pub rule: &'static str,
    pub severity: Severity,
    pub explanation: String,
    pub fix: String,
    pub detail: String,
}

pub fn finish(change: &Change, mut told: Vec<Told>, lang: Lang, report: &mut Report) {
    told.sort_by_key(|one| {
        (one.file, std::cmp::Reverse(one.severity), one.side, one.range.start, one.rule)
    });
    let mut counts = vec![0; change.files.len()];
    for one in told {
        let Some(version) = change.files[one.file].side(one.side) else { continue };
        counts[one.file] += 1;
        if counts[one.file] > MOST_FINDINGS {
            if counts[one.file] == MOST_FINDINGS + 1 {
                report.unreviewed.push((version.path.clone(), lang.too_many(MOST_FINDINGS)));
            }
            continue;
        }
        report.findings.push(Finding {
            rule: one.rule.to_string(),
            severity: one.severity,
            location: Location {
                path: version.path.clone(),
                side: one.side,
                range: Some(one.range),
            },
            explanation: one.explanation,
            fix: one.fix,
            shown: None,
            was: None,
            same: None,
            context: None,
            detail: one.detail,
        });
    }
}

pub fn readable<'a>(
    version: &'a Arc<Version>,
    unreviewed: &mut Vec<(RepoPath, String)>,
    lang: Lang,
    told: bool,
) -> Option<&'a [u8]> {
    if version.is_binary() || str::from_utf8(version.bytes()).is_err() {
        if told {
            let reason = lang.trap_problem(&crate::traps::Problem::Binary);
            unreviewed.push((version.path.clone(), reason.to_string()));
        }
        return None;
    }
    Some(version.bytes())
}
