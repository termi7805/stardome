use super::Hit;
use super::worth::{Worth, is_encrypted, is_random};
use crate::content::Version;
use crate::module::Severity;

const NEAR: usize = 80;
const SHORTEST_NAMED: usize = 30;
const LONGEST: usize = 4000;
const VERY_LONG: usize = 140;
const SHORTEST_RANDOM: usize = 16;
pub const NAMED: [&str; 4] = ["hex-key", "long-token", "random-key", "connection-password"];

pub fn find(version: &Version) -> Vec<Hit> {
    let mut hits = Vec::new();
    for (number, line) in version.lines() {
        let mut at = 0;
        while at < line.len() {
            if !is_inside(line[at]) || line[at] == b'-' {
                at += 1;
                continue;
            }
            let length = line[at..].iter().take_while(|byte| is_inside(**byte)).count();
            let end = at + length;
            if let Some((kind, from, to, sure)) = shape(line, at, end) {
                hits.push(hit(kind, sure, number, from, to));
            }
            at = end;
        }
        random(line, number, &mut hits);
        if let Some((from, to)) = connection(line) {
            hits.push(hit("connection-password", false, number, from, to));
        }
    }
    hits
}

fn hit(kind: &str, sure: bool, line: usize, from: usize, to: usize) -> Hit {
    let severity = std::cmp::Reverse(if sure { Severity::High } else { Severity::Medium });
    let lines = Some([line, from + 1, line, to]);
    Hit { severity, lines, kind: kind.to_string(), sure, decoded: false, worth: Worth::Unknown }
}

fn is_inside(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-')
}

fn shape(line: &[u8], at: usize, end: usize) -> Option<(&'static str, usize, usize, bool)> {
    let text = &line[at..end];
    if text.len() == 35 && text.starts_with(b"AA") && line[..at].ends_with(b":") {
        let digits = line[..at - 1].iter().rev().take_while(|byte| byte.is_ascii_digit()).count();
        let start = at - 1 - digits;
        let apart = start == 0 || !is_inside(line[start - 1]) || line[..start].ends_with(b"bot");
        if (8..=10).contains(&digits) && apart && distinct(text) >= 12 {
            return Some(("telegram-bot-token", start, end, true));
        }
    }
    let digits = text.strip_prefix(b"0x").unwrap_or(text);
    let hex = (SHORTEST_NAMED..=128).contains(&digits.len())
        && digits.iter().all(u8::is_ascii_hexdigit)
        && distinct(digits) >= 8;
    let long = (VERY_LONG..=LONGEST).contains(&text.len())
        && distinct(text) >= 24
        && text.iter().any(u8::is_ascii_digit)
        && text.iter().any(u8::is_ascii_uppercase);
    if !(hex || long) || !is_named(line, at) {
        return None;
    }
    Some((if hex { "hex-key" } else { "long-token" }, at, end, false))
}

fn random(line: &[u8], number: usize, hits: &mut Vec<Hit>) {
    let mut at = 0;
    while let Some(sign) = line[at..].iter().position(|byte| matches!(byte, b'=' | b':')) {
        let sign = at + sign;
        at = sign + 1;
        let spaces = line[at..].iter().take_while(|byte| matches!(byte, b' ' | b'\t')).count();
        let mut from = at + spaces;
        let quote = line.get(from).copied().filter(|byte| matches!(byte, b'"' | b'\'' | b'`'));
        from += usize::from(quote.is_some());
        let ends = |byte: &u8| quote.map_or(byte.is_ascii_whitespace(), |quote| *byte == quote);
        let near = &line[from..line.len().min(from + VERY_LONG)];
        let to = match near.iter().position(ends) {
            Some(length) => from + length,
            None if quote.is_none() && near.len() < VERY_LONG => line.len(),
            None => continue,
        };
        let name = line[..sign].trim_ascii();
        let name = name.strip_prefix(b"- ").or(name.strip_prefix(b"export ")).unwrap_or(name);
        let rest = line[to..].trim_ascii();
        let alone =
            name.iter().all(|byte| is_inside(*byte)) && (rest.is_empty() || rest.starts_with(b"#"));
        if quote.is_none() && !alone {
            continue;
        }
        let start = if line[from..to].starts_with(b"base64:") { from + 7 } else { from };
        let value = &line[start..to];
        let code: &[u8] = if quote.is_some() { b"/.$<{@" } else { b"/.$<{@(" };
        let plain = value.iter().all(u8::is_ascii_graphic)
            && value.first().is_some_and(|byte| !code.contains(byte))
            && (quote.is_some() || !value.contains(&b'('))
            && ![&b"://"[..], b"${", b"{{", b"publishable", b"pk_live_", b"pk_test_"]
                .iter()
                .any(|way| value.windows(way.len()).any(|part| part == *way));
        let known = hits.iter().any(|hit| {
            hit.lines
                .is_some_and(|[line, first, _, last]| line == number && first <= to && last > start)
        });
        if value.len() >= SHORTEST_RANDOM
            && plain
            && !known
            && !is_encrypted(value)
            && is_random(value)
            && is_named(line, from)
        {
            hits.push(hit("random-key", false, number, start, to));
            at = to;
        }
    }
}

fn distinct(text: &[u8]) -> usize {
    let mut seen = [false; 256];
    text.iter().for_each(|byte| seen[usize::from(*byte)] = true);
    seen.iter().filter(|seen| **seen).count()
}

fn is_named(line: &[u8], at: usize) -> bool {
    let before = &line[at.saturating_sub(NEAR)..at];
    let before = before.trim_ascii_end();
    let before = before.strip_suffix(b"\"").or(before.strip_suffix(b"'")).unwrap_or(before);
    let before = before.strip_suffix(b"`").unwrap_or(before).trim_ascii_end();
    let assigns = [&b"="[..], b":", b"||", b"??", b":-"].iter().any(|sign| before.ends_with(sign));
    if !assigns || before.ends_with(b"==") || before.ends_with(b"!=") {
        return false;
    }
    let from = before
        .iter()
        .rposition(|byte| matches!(byte, b';' | b',' | b'{' | b'('))
        .filter(|from| !before[..*from].ends_with(b"$"))
        .map_or(0, |from| from + 1);
    let terms = terms(&before[from..]);
    let has = |known: &[&str]| terms.iter().any(|term| known.contains(&&term[..]));
    let telling = [
        "key",
        "keys",
        "apikey",
        "secret",
        "secrets",
        "token",
        "tokens",
        "password",
        "passwd",
        "pass",
        "passphrase",
        "pwd",
        "credential",
        "credentials",
    ];
    let harmless = [
        "id",
        "ids",
        "hash",
        "hashes",
        "sha",
        "sha1",
        "sha256",
        "sha512",
        "md5",
        "digest",
        "checksum",
        "commit",
        "revision",
        "rev",
        "ref",
        "public",
        "pub",
        "publishable",
        "address",
        "addr",
        "contract",
        "mint",
        "integrity",
        "fingerprint",
        "cache",
        "etag",
        "version",
        "example",
        "sort",
        "primary",
        "foreign",
        "page",
        "next",
        "cursor",
    ];
    has(&telling) && !has(&harmless) && terms != ["key"] && terms != ["keys"]
}

fn terms(text: &[u8]) -> Vec<String> {
    let mut terms = Vec::new();
    let mut term = String::new();
    let mut small = false;
    for byte in text {
        let ends = !byte.is_ascii_alphanumeric() || (small && byte.is_ascii_uppercase());
        if ends && !term.is_empty() {
            terms.push(std::mem::take(&mut term));
        }
        if byte.is_ascii_alphanumeric() {
            term.push(char::from(byte.to_ascii_lowercase()));
        }
        small = byte.is_ascii_lowercase();
    }
    if !term.is_empty() {
        terms.push(term);
    }
    terms
}

fn connection(line: &[u8]) -> Option<(usize, usize)> {
    if line.len() > LONGEST {
        return None;
    }
    let lower = line.to_ascii_lowercase();
    let find = |way: &str| lower.windows(way.len()).position(|part| part == way.as_bytes());
    let place = ["password=", "pwd="].iter().find_map(|way| {
        find(way).filter(|at| line[..*at].ends_with(b";")).map(|at| at + way.len())
    })?;
    let known = ["host=", "server=", "data source="].iter().any(|way| find(way).is_some());
    let ends = |byte: &u8| b";\"'`<> \t\\".contains(byte);
    let length = line[place..].iter().position(ends).unwrap_or(line.len() - place);
    let value = &lower[place..place + length];
    let vague =
        ["pass", "secret", "changeme", "example", "your", "xxx", "***", "${", "{", "$(", "%"];
    let is_vague =
        vague.iter().any(|way| value.windows(way.len()).any(|part| part == way.as_bytes()));
    (known && length >= 6 && !is_vague && distinct(value) >= 5).then_some((place, place + length))
}
