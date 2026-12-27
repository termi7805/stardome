use super::{Hit, private};
use crate::content::Version;
use crate::traps::is_test_file;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Worth {
    Random,
    Unknown,
    Example,
}

const VAGUE: [&str; 22] = [
    "your",
    "example",
    "changeme",
    "change_me",
    "change-me",
    "change-this",
    "change_this",
    "placeholder",
    "dummy",
    "sample",
    "xxx",
    "***",
    "insert",
    "replace",
    "local_dev",
    "local-dev",
    "dev_only",
    "dev-only",
    "todo",
    "fixme",
    "redacted",
    "dev-secret",
];
const ASIDE: [&str; 15] = [
    "fixture",
    "fixtures",
    "__fixtures__",
    "testdata",
    "test-data",
    "test_data",
    "snapshots",
    "__snapshots__",
    "mocks",
    "__mocks__",
    "example",
    "examples",
    "samples",
    "doc",
    "docs",
];
const OPEN_KINDS: [&str; 8] = [
    private::KIND,
    "kubernetes-secret-yaml",
    "jwt",
    "jwt-base64",
    "curl-auth-user",
    "curl-auth-header",
    "generic-credential-uri",
    "mongodb-connection-string",
];
const NAMES: [&str; 3] = ["password", "passwd", "secret"];
const COMMON: [&str; 16] = [
    "admin",
    "root",
    "postgres",
    "test",
    "guest",
    "user",
    "android",
    "minioadmin",
    "mysql",
    "redis",
    "airflow",
    "rabbitmq",
    "demo",
    "pass",
    "none",
    "null",
];

pub fn worth(version: &Version, [line, column, last, end]: [usize; 4]) -> Worth {
    let Some(range) = version.line_range(line) else { return Worth::Unknown };
    let text = &version.bytes()[range];
    let end = if line == last { end.min(text.len()) } else { text.len() };
    let start = column.saturating_sub(1).min(end);
    let (found, near) = (&text[start..end], &text[start.saturating_sub(80)..start]);
    let value = value(found);
    let path = String::from_utf8_lossy(version.path.as_bytes()).to_lowercase();
    if is_vague(value) || is_encrypted(found) || is_encrypted(value) {
        return Worth::Example;
    }
    let random = value.len() >= 20 && is_random(value);
    let aside = is_aside(&path);
    match random {
        true if aside || is_public(near, found) => Worth::Unknown,
        true => Worth::Random,
        false if aside && !is_mixed(value) && !is_long(value) => Worth::Example,
        false => Worth::Unknown,
    }
}

fn is_aside(path: &str) -> bool {
    let mut folders = path.split('/');
    let name = folders.next_back().unwrap_or(path);
    [".example", ".sample", ".template", ".dist"].iter().any(|end| name.contains(end))
        || [".md", ".mdx", ".rst", ".adoc"].iter().any(|end| name.ends_with(end))
        || folders.any(|folder| ASIDE.contains(&folder))
        || is_test_file(path)
}

pub fn is_example(version: &Version, hit: &Hit) -> bool {
    let path = String::from_utf8_lossy(version.path.as_bytes()).to_lowercase();
    let of_any_service = OPEN_KINDS.contains(&&hit.kind[..]);
    let for_tests = hit.value.windows(6).any(|part| part == b"_test_");
    is_aside(&path) && (of_any_service || for_tests || !looks_real(&hit.value))
}

fn looks_real(value: &[u8]) -> bool {
    let made = |piece: &[u8]| {
        let lower = piece.to_ascii_lowercase();
        let distinct: HashSet<_> = lower.iter().collect();
        let digits = piece.iter().filter(|byte| byte.is_ascii_digit()).count();
        let capitals = piece.windows(2).any(|pair| pair.iter().all(u8::is_ascii_uppercase));
        let in_order = lower
            .windows(5)
            .any(|part| part.windows(2).all(|pair| pair[1].checked_sub(pair[0]) == Some(1)));
        piece.len() >= 16 && distinct.len() >= 8 && !in_order && (digits >= 2 || capitals)
    };
    !is_vague(value) && (is_random(value) || value.split(|byte| b"-_.".contains(byte)).any(made))
}

fn value(found: &[u8]) -> &[u8] {
    if let Some(at) = found.iter().rposition(|byte| *byte == b'@')
        && let Some(scheme) = found.windows(3).position(|part| part == b"://")
        && let Some(colon) = found.get(scheme + 3..at)
        && let Some(colon) = colon.iter().position(|byte| *byte == b':')
    {
        return &found[scheme + 3 + colon + 1..at];
    }
    let ends = |byte: &u8| byte.is_ascii_whitespace() || b"\"'`,;()<>[]{}".contains(byte);
    let pieces = found.split(ends).map(|piece| {
        let sign = piece.iter().position(|byte| matches!(byte, b'=' | b':'));
        match sign.filter(|at| piece[*at + 1..].iter().any(u8::is_ascii_alphanumeric)) {
            Some(at) => &piece[at + 1..],
            None => piece,
        }
    });
    pieces.max_by_key(|piece| piece.len()).unwrap_or(found)
}

fn is_vague(value: &[u8]) -> bool {
    let lower = String::from_utf8_lossy(value).to_lowercase();
    let letters = lower.trim_matches(|c: char| !c.is_alphabetic());
    let few = value.len() < 24 || !is_random(value);
    let counted = lower.len() < 8 && lower.bytes().all(|byte| byte.is_ascii_digit());
    VAGUE.iter().any(|way| lower.contains(way))
        || (few && !is_mixed(value) && NAMES.iter().any(|way| lower.contains(way)))
        || COMMON.contains(&letters)
        || counted
}

pub fn is_random(value: &[u8]) -> bool {
    let value = value.strip_prefix(b"django-insecure-").unwrap_or(value);
    let class = |byte: u8| match byte {
        b'0'..=b'9' => 0,
        b'a'..=b'z' => 1,
        b'A'..=b'Z' => 2,
        _ => 3,
    };
    let mut seen = [false; 256];
    value.iter().for_each(|byte| seen[usize::from(*byte)] = true);
    let distinct = seen.iter().filter(|seen| **seen).count();
    let changes = value.windows(2).filter(|pair| class(pair[0]) != class(pair[1])).count();
    let digits = value.iter().filter(|byte| byte.is_ascii_digit()).count();
    let mut words = value.split(|byte| !byte.is_ascii_alphabetic());
    let longest = words.by_ref().filter(|word| is_word(word)).map(<[u8]>::len).max().unwrap_or(0);
    let written = value.split(|byte| b"-_.".contains(byte)).all(|part| {
        part.iter().all(u8::is_ascii_alphabetic) || part.iter().all(u8::is_ascii_digit)
    });
    !written
        && distinct >= 8
        && digits >= 2
        && changes * 4 >= value.len()
        && (longest < 7 || changes * 2 >= value.len())
}

fn is_word(word: &[u8]) -> bool {
    let rest = word.get(1..).unwrap_or_default();
    rest.iter().all(u8::is_ascii_lowercase) || word.iter().all(u8::is_ascii_uppercase)
}

fn is_mixed(value: &[u8]) -> bool {
    let has = |test: fn(&u8) -> bool| value.iter().any(test);
    value.len() >= 12
        && has(u8::is_ascii_digit)
        && has(u8::is_ascii_lowercase)
        && has(u8::is_ascii_uppercase)
}

pub fn is_encrypted(value: &[u8]) -> bool {
    let sealed = value.len() >= 300 && value.starts_with(b"Ag");
    sealed || value.windows(15).any(|part| part == b"ENC[AES256_GCM,")
}

fn is_long(value: &[u8]) -> bool {
    value.len() >= 16 && value.iter().all(u8::is_ascii_alphanumeric)
}

fn is_public(near: &[u8], found: &[u8]) -> bool {
    let from = near.iter().rposition(|byte| b";,{(".contains(byte)).map_or(0, |at| at + 1);
    let text = [&near[from..], &found[..found.len().min(80)]].concat().to_ascii_lowercase();
    let ways = [
        "public",
        "publishable",
        "vite_",
        "react_app_",
        "sentry",
        "dsn",
        "mint",
        "address",
        "contract",
        "checksum",
        "digest",
        "integrity",
        "fingerprint",
        "hash",
        "sha256",
        "_id",
        "measurement",
        "sitekey",
        "site_key",
    ];
    ways.iter().any(|way| text.windows(way.len()).any(|part| part == way.as_bytes()))
}
