use super::worth::is_random;
use crate::content::Version;

const LOCKS: [&str; 21] = [
    "go.sum",
    "go.work.sum",
    "package-lock.json",
    "npm-shrinkwrap.json",
    "packages.lock.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "bun.lock",
    "deno.lock",
    "cargo.lock",
    "poetry.lock",
    "uv.lock",
    "pdm.lock",
    "pipfile.lock",
    "composer.lock",
    "gemfile.lock",
    "podfile.lock",
    "pubspec.lock",
    "mix.lock",
    "flake.lock",
    ".terraform.lock.hcl",
];
const HASHES: [(&str, usize); 6] =
    [("h1", 32), ("sha1", 20), ("sha224", 28), ("sha256", 32), ("sha384", 48), ("sha512", 64)];
const NAMES: [&str; 6] = ["checksum", "integrity", "shasum", "hash", "contenthash", "sha256"];
const SOURCES: [&str; 9] =
    ["secrets", "env", "vars", "inputs", "github", "steps", "needs", "matrix", "runner"];

pub fn is_of_lock(version: &Version, [line, column, ..]: [usize; 4], value: &[u8]) -> bool {
    let path = String::from_utf8_lossy(version.path.as_bytes()).to_lowercase();
    let name = path.rsplit('/').next().unwrap_or(&path);
    if !LOCKS.contains(&name) {
        return false;
    }
    let value = value.trim_ascii_start();
    let value = value.strip_prefix(b"\"").or(value.strip_prefix(b"'")).unwrap_or(value);
    let ends = |byte: &u8| byte.is_ascii_whitespace() || b"\"',".contains(byte);
    let value = &value[..value.iter().position(ends).unwrap_or(value.len())];
    let Some(text) = version.line_range(line).map(|range| &version.bytes()[range]) else {
        return false;
    };
    let from = column.saturating_sub(1).min(text.len());
    let Some(at) = memchr::memmem::find(&text[from..], value).map(|at| from + at) else {
        return false;
    };
    is_version(value) || is_hash(&text[..at], value)
}

fn is_hash(before: &[u8], value: &[u8]) -> bool {
    let whole = [before, value].concat();
    let start = whole.iter().rposition(|byte| byte.is_ascii_whitespace() || b"\"'".contains(byte));
    let token = &whole[start.map_or(0, |at| at + 1)..];
    let marked = HASHES.iter().any(|(name, size)| {
        let rest = token.strip_prefix(name.as_bytes());
        let rest = rest.and_then(|rest| rest.strip_prefix(b":").or(rest.strip_prefix(b"-")));
        rest.is_some_and(|rest| is_digest(rest, *size))
    });
    let named = || {
        let line = String::from_utf8_lossy(before).to_lowercase();
        let is_sign = |c: char| c.is_whitespace() || matches!(c, '"' | '\'' | ':' | '=');
        let name = line.trim_end_matches(is_sign);
        let name = name.rsplit(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or_default();
        let bare = match token.iter().position(|byte| *byte == b'/') {
            Some(at) if at <= 4 && token[at + 1..].iter().all(u8::is_ascii_hexdigit) => {
                &token[at + 1..]
            }
            _ => token,
        };
        NAMES.contains(&name) && [20, 32, 64].iter().any(|size| is_digest(bare, *size))
    };
    marked || named()
}

fn is_digest(text: &[u8], size: usize) -> bool {
    let hexadecimal = text.len() == size * 2 && text.iter().all(u8::is_ascii_hexdigit);
    let padding = (3 - size % 3) % 3;
    let body = text.len().saturating_sub(padding);
    let inside = |byte: &u8| byte.is_ascii_alphanumeric() || matches!(byte, b'+' | b'/');
    let base64 = text.len() == size.div_ceil(3) * 4
        && text[..body].iter().all(inside)
        && text[body..].iter().all(|byte| *byte == b'=');
    hexadecimal || base64
}

fn is_version(value: &[u8]) -> bool {
    let mut pieces = value.split(|byte| *byte == b'(');
    let is_peer = |piece: &[u8]| {
        let piece = piece.strip_suffix(b")").unwrap_or(piece).trim_ascii_end();
        let piece = &piece[..piece.iter().position(|byte| *byte == b')').unwrap_or(piece.len())];
        let sign = piece.iter().rposition(|byte| *byte == b'@').filter(|at| *at > 0);
        sign.is_some_and(|at| !is_random(&piece[..at]) && is_plain_version(&piece[at + 1..]))
    };
    pieces.next().is_some_and(is_plain_version) && pieces.all(is_peer)
}

fn is_plain_version(text: &[u8]) -> bool {
    let is_number = |part: &[u8]| !part.is_empty() && part.iter().all(u8::is_ascii_digit);
    let is_word = |part: &[u8]| part.len() <= 10 && part.iter().all(u8::is_ascii_lowercase);
    let mut parts = text.split(|byte| b".-+".contains(byte));
    parts.by_ref().take(3).filter(|part| is_number(part)).count() == 3
        && parts.all(|part| part.len() <= 10 && (is_number(part) || is_word(part)))
}

pub fn is_reference(kind: &str, value: &[u8]) -> bool {
    let of_curl = kind == "curl-auth-user";
    let text = String::from_utf8_lossy(value);
    let (mut left, mut rest, mut found) = (String::new(), &text[..], false);
    while let Some(at) = rest.find('$') {
        left.push_str(&rest[..at]);
        rest = &rest[at..];
        match reference(rest, of_curl) {
            Some(length) => {
                found = true;
                rest = &rest[length..];
            }
            None => {
                left.push('$');
                rest = &rest[1..];
            }
        }
    }
    left.push_str(rest);
    let literal = match left.split_once(':') {
        Some((_, password)) if of_curl => password,
        _ => &left,
    };
    let literal = ["Bearer ", "Basic ", "token "]
        .iter()
        .find_map(|start| literal.trim_start().strip_prefix(start))
        .unwrap_or(literal);
    found && !literal.contains(|c: char| c.is_alphanumeric())
}

fn reference(text: &str, bare: bool) -> Option<usize> {
    let is_name = |c: char| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_';
    if let Some(inside) = text.strip_prefix("${{") {
        let end = inside.find("}}")?;
        let (source, name) = inside[..end].trim().split_once('.')?;
        let plain = |c: char| c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.');
        return (SOURCES.contains(&source) && name.chars().all(plain)).then_some(end + 5);
    }
    if let Some(inside) = text.strip_prefix("${") {
        let end = inside.find('}')?;
        return (end > 0 && inside[..end].chars().all(is_name)).then_some(end + 3);
    }
    let length = text[1..].chars().take_while(|c| is_name(*c)).count();
    let whole = !text[1 + length..].starts_with(|c: char| c.is_ascii_alphanumeric());
    (bare && length > 0 && whole).then_some(length + 1)
}
