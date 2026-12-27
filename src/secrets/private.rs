use super::{Hit, hit};
use crate::content::Version;

const DASHES: &[u8] = b"-----";
const LONGEST_NAME: usize = 120;
const WINDOW: usize = 48;
const CHANGES: usize = 22;
const SHORTEST_LINE: usize = 8;
const FIELDS: [&str; 6] =
    ["Proc-Type:", "DEK-Info:", "Version:", "Comment:", "Charset:", "MessageID:"];
pub const KIND: &str = "private-key";

pub fn find(version: &Version) -> Vec<Hit> {
    let text = version.bytes();
    let found = keys(text).into_iter().filter_map(|[start, end]| {
        let place = |at: usize| {
            let line = version.position(at).0;
            Some((line, at - version.line_range(line)?.start))
        };
        let ((first, from), (last, to)) = (place(start)?, place(end)?);
        let lines = Some([first, from + 1, last, to]);
        Some(hit(KIND, true, false, lines).with(&text[start..end]))
    });
    found.collect()
}

pub fn has_key(text: &[u8]) -> bool {
    !keys(text).is_empty()
}

fn keys(text: &[u8]) -> Vec<[usize; 2]> {
    let marks: Vec<_> = memchr::memmem::find_iter(text, DASHES).collect();
    let mut found = Vec::new();
    for (index, start) in marks.iter().enumerate() {
        let Some(body) = header(text, *start, b"begin") else { continue };
        let next = marks[index..].iter().find(|mark| **mark >= body && is_border(text, **mark));
        let closed =
            next.and_then(|end| header(text, *end, b"end").filter(|_| is_body(&text[body..*end])));
        let unclosed = || Some(body_end(text, body)).filter(|end| is_body(&text[body..*end]));
        if let Some(end) = closed.or_else(unclosed) {
            found.push([*start, end]);
        }
    }
    found
}

fn body_end(text: &[u8], start: usize) -> usize {
    let (mut at, mut end) = (start, start);
    while at < text.len() {
        let rest = &text[at..];
        let slashes = rest.iter().take_while(|byte| **byte == b'\\').count();
        if slashes > 0 {
            at += slashes + 1;
            continue;
        }
        let inside = |byte: &&u8| byte.is_ascii_alphanumeric() || b"+/=".contains(*byte);
        let length = rest.iter().take_while(inside).count();
        if length == 0 && (rest[0].is_ascii_whitespace() || b"\"'`,.;()#*>|".contains(&rest[0])) {
            at += 1;
        } else if FIELDS.iter().any(|name| rest.starts_with(name.as_bytes())) {
            at += rest.iter().take_while(|byte| !b"\n\\".contains(byte)).count();
        } else if length >= SHORTEST_LINE {
            at += length;
            end = at;
        } else if length > 0 && !rest[..length].iter().any(u8::is_ascii_alphanumeric) {
            at += length;
        } else {
            break;
        }
    }
    end
}

fn is_border(text: &[u8], start: usize) -> bool {
    let word = &text[start + DASHES.len()..];
    let has =
        |known: &[u8]| word.get(..known.len()).is_some_and(|word| word.eq_ignore_ascii_case(known));
    has(b"begin") || has(b"end")
}

fn header(text: &[u8], start: usize, word: &[u8]) -> Option<usize> {
    let from = start + DASHES.len();
    let near = &text[from..text.len().min(from + LONGEST_NAME)];
    let end = memchr::memmem::find(near, DASHES)?;
    let name = near[..end].to_ascii_lowercase();
    let name = name.strip_suffix(b" block").unwrap_or(&name);
    (name.starts_with(word) && name.ends_with(b"private key")).then_some(from + end + DASHES.len())
}

fn is_body(text: &[u8]) -> bool {
    let mut kinds = Vec::new();
    let mut escaped = false;
    for byte in text {
        if std::mem::take(&mut escaped) {
            continue;
        }
        match byte {
            b'\\' => escaped = true,
            b'0'..=b'9' => kinds.push(0),
            b'a'..=b'z' => kinds.push(1),
            b'A'..=b'Z' => kinds.push(2),
            b'+' | b'/' => kinds.push(3),
            _ => {}
        }
    }
    let changes: Vec<_> = kinds.windows(2).map(|pair| usize::from(pair[0] != pair[1])).collect();
    changes.windows(WINDOW - 1).any(|near| near.iter().sum::<usize>() >= CHANGES)
}
