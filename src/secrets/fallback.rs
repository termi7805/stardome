use std::sync::Arc;

use crate::content::{Content, Version};

const SHORTEST: usize = 8;
const LONGEST: usize = 512;
const LONGEST_NAME: usize = 40;
const NEAR: usize = 200;

pub type Lines = [usize; 4];

pub fn rewritten(version: &Version) -> Option<(Arc<Version>, Vec<Lines>)> {
    let (mut text, mut places) = (Vec::new(), Vec::new());
    for (number, line) in version.lines() {
        let mut at = 0;
        while let Some((names, start, end)) = next(line, &mut at) {
            let mut told: Vec<&[u8]> = Vec::new();
            for name in names.into_iter().flatten() {
                if told.contains(&name) {
                    continue;
                }
                told.push(name);
                text.extend([name, b" = \"", &line[start..end], b"\"\n"].concat());
                places.push([number, start + 1, number, end]);
            }
        }
    }
    let content = Arc::new(Content::new(text));
    let path = version.path.clone();
    (!places.is_empty()).then(|| (Arc::new(Version { path, symlink: false, content }), places))
}

type Found<'a> = ([Option<&'a [u8]>; 2], usize, usize);

fn next<'a>(line: &'a [u8], at: &mut usize) -> Option<Found<'a>> {
    while *at < line.len() {
        let start = *at;
        *at += 1;
        let rest = &line[start..];
        let before = &line[start.saturating_sub(NEAR)..start];
        let shell = rest.starts_with(b":-") || rest.starts_with(b":=");
        let length = match rest {
            [b'|', b'|', b'=', ..] | [b'?', b'?', b'=', ..] => 3,
            [b'|', b'|', ..] | [b'?', b'?', ..] => 2,
            [b' ', b'o', b'r', b' ', ..] => 4,
            _ if shell => 2,
            _ => continue,
        };
        let mut from = start + length;
        from += line[from..].iter().take_while(|byte| matches!(byte, b' ' | b'\t')).count();
        let quote = line.get(from).copied().filter(|byte| matches!(byte, b'"' | b'\'' | b'`'));
        from += usize::from(quote.is_some());
        let names = match shell {
            true => {
                let name = last_name(before);
                let opens = name.is_some_and(|name| {
                    before.ends_with(name) && before[..before.len() - name.len()].ends_with(b"${")
                });
                [name.filter(|_| opens), None]
            }
            false if quote.is_none() => continue,
            false => {
                let assigned = before.iter().rposition(|byte| matches!(byte, b'=' | b':'));
                [assigned.and_then(|sign| last_name(&before[..sign])), last_name(before)]
            }
        };
        if names == [None, None] {
            continue;
        }
        let ends = |byte: &u8| quote.map_or(*byte == b'}', |quote| *byte == quote);
        let Some(size) = line[from..].iter().take(LONGEST + 1).position(ends) else { continue };
        let value = &line[from..from + size];
        if size >= SHORTEST && value.iter().all(|byte| byte.is_ascii_graphic() && *byte != b'"') {
            *at = from + size;
            return Some((names, from, from + size));
        }
    }
    None
}

fn last_name(text: &[u8]) -> Option<&[u8]> {
    let is_name = |byte: &u8| byte.is_ascii_alphanumeric() || *byte == b'_';
    let end = text.iter().rposition(is_name)? + 1;
    let start = text[..end].iter().rposition(|byte| !is_name(byte)).map_or(0, |at| at + 1);
    Some(&text[start.max(end.saturating_sub(LONGEST_NAME))..end])
}
