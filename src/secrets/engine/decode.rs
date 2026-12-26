const SHORTEST: usize = 16;

pub struct Segment {
    encoded: [usize; 2],
    pub decoded: [usize; 2],
}

pub struct Decoded {
    pub text: Vec<u8>,
    pub segments: Vec<Segment>,
}

impl Decoded {
    pub fn touches(&self, [start, end]: [usize; 2]) -> bool {
        let first = self.segments.partition_point(|segment| segment.decoded[1] < start);
        self.segments.get(first).is_some_and(|segment| segment.decoded[0] <= end)
    }

    pub fn origin(&self, [start, end]: [usize; 2]) -> [usize; 2] {
        [self.offset(start, false), self.offset(end, end > start)]
    }

    fn offset(&self, offset: usize, up: bool) -> usize {
        let after = self.segments.partition_point(|segment| segment.decoded[0] < offset);
        let Some(previous) = after.checked_sub(1).map(|at| &self.segments[at]) else {
            return offset;
        };
        match offset >= previous.decoded[1] {
            true => previous.encoded[1] + offset - previous.decoded[1],
            false => previous.encoded[usize::from(up)],
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Kind {
    Base64,
    Hex,
    Unicode,
    Percent,
}

type Place = (Kind, [usize; 2]);

pub fn decode(text: &[u8]) -> Option<Decoded> {
    let mut made: Option<Decoded> = None;
    let mut copied = 0;
    let places = places(text);
    for (index, (kind, [start, end])) in places.iter().enumerate() {
        let beside = |other: Option<&Place>| {
            other.is_some_and(|(other, [from, to])| other > kind && from <= end && to >= start)
        };
        if beside(index.checked_sub(1).map(|at| &places[at])) || beside(places.get(index + 1)) {
            continue;
        }
        let Some(value) = value(*kind, &text[*start..*end]) else { continue };
        let made = made.get_or_insert_with(|| Decoded { text: Vec::new(), segments: Vec::new() });
        made.text.extend_from_slice(&text[copied..*start]);
        let from = made.text.len();
        made.text.extend_from_slice(&value);
        let decoded = [from, made.text.len()];
        made.segments.push(Segment { encoded: [*start, *end], decoded });
        copied = *end;
    }
    let mut made = made?;
    made.text.extend_from_slice(&text[copied..]);
    Some(made)
}

fn value(kind: Kind, text: &[u8]) -> Option<Vec<u8>> {
    match kind {
        Kind::Base64 => base64(text).filter(|value| printable(value)),
        Kind::Hex => hex(text),
        Kind::Unicode => Some(characters(text)),
        Kind::Percent => percent(text),
    }
}

fn places(text: &[u8]) -> Vec<Place> {
    let mut found = Vec::new();
    let mut at = 0;
    while at < text.len() {
        let rest = &text[at..];
        if escaped(rest).is_some() {
            let line = rest.iter().position(|byte| *byte == b'\n').unwrap_or(rest.len());
            let last = (0..line).rev().find(|at| escaped(&rest[*at..]).is_some()).unwrap_or(0);
            found.push((Kind::Percent, [at, at + last + 3]));
            at += last + 3;
            continue;
        }
        let size = points(rest).or_else(|| escapes(rest));
        if let Some(size) = size {
            found.push((Kind::Unicode, [at, at + size]));
            at += size;
            continue;
        }
        if !is_inside(rest[0]) {
            at += 1;
            continue;
        }
        let size = rest.iter().take_while(|byte| is_inside(**byte)).count();
        let equals = rest[size..].iter().take(2).take_while(|byte| **byte == b'=').count();
        let run = &rest[..size];
        if size >= 32 && run.iter().all(u8::is_ascii_hexdigit) {
            found.push((Kind::Hex, [at, at + size]));
        } else if size >= SHORTEST
            && run.iter().any(|byte| byte.is_ascii_digit() || b"+/-_".contains(byte))
        {
            found.push((Kind::Base64, [at, at + size + equals]));
        }
        at += size + equals;
    }
    found
}

fn four(text: &[u8]) -> Option<u32> {
    let digits = text.get(..4)?;
    digits.iter().try_fold(0, |value, byte| Some(value << 4 | u32::from(digit(*byte)?)))
}

fn is_space(byte: u8) -> bool {
    byte == 0x0b || byte.is_ascii_whitespace()
}

fn point(text: &[u8]) -> Option<u32> {
    let value = four(text.strip_prefix(b"U+")?)?;
    text.get(6).is_none_or(|byte| is_space(*byte)).then_some(value)
}

fn points(text: &[u8]) -> Option<usize> {
    point(text)?;
    let mut end = 6;
    loop {
        let spaces = text[end..].iter().take_while(|byte| is_space(**byte)).count();
        if spaces == 0 || point(&text[end + spaces..]).is_none() {
            return Some(end);
        }
        end += spaces + 6;
    }
}

fn escape(text: &[u8]) -> Option<(u32, usize)> {
    let slashes = if text.starts_with(b"\\\\") { 2 } else { 1 };
    match text {
        [b'\\', ..] if matches!(text.get(slashes), Some(b'u' | b'U')) => {
            Some((four(&text[slashes + 1..])?, slashes + 5))
        }
        _ => None,
    }
}

fn escapes(text: &[u8]) -> Option<usize> {
    let mut end = escape(text)?.1;
    while let Some((_, size)) = escape(&text[end..]) {
        end += size;
    }
    Some(end)
}

fn characters(text: &[u8]) -> Vec<u8> {
    let (mut value, mut at) = (Vec::new(), 0);
    while at < text.len() {
        let rest = &text[at..];
        let found = point(rest).map(|code| (code, 6)).or_else(|| escape(rest));
        let Some((code, size)) = found else {
            let next = matches!(rest[0], b' ' | b'\t') && point(&rest[1..]).is_some();
            if !next || !is_after_point(text, at) {
                value.push(rest[0]);
            }
            at += 1;
            continue;
        };
        let character = char::from_u32(code).unwrap_or(char::REPLACEMENT_CHARACTER);
        value.extend_from_slice(character.encode_utf8(&mut [0; 4]).as_bytes());
        at += size;
    }
    value
}

fn is_after_point(text: &[u8], at: usize) -> bool {
    at.checked_sub(6).is_some_and(|from| point(&text[from..]).is_some())
}

fn is_inside(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || b"_/+-".contains(&byte)
}

fn printable(text: &[u8]) -> bool {
    !text.is_empty() && text.iter().all(|byte| (9..0x7f).contains(byte))
}

fn digit(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).map(|digit| digit as u8)
}

fn escaped(text: &[u8]) -> Option<u8> {
    match text {
        [b'%', high, low, ..] => Some(digit(*high)? << 4 | digit(*low)?),
        _ => None,
    }
}

fn percent(text: &[u8]) -> Option<Vec<u8>> {
    let (mut value, mut at) = (Vec::new(), 0);
    while at < text.len() {
        match escaped(&text[at..]) {
            Some(byte) if printable(&[byte]) => {
                value.push(byte);
                at += 3;
            }
            Some(_) => return None,
            None => {
                value.push(text[at]);
                at += 1;
            }
        }
    }
    Some(value)
}

fn hex(text: &[u8]) -> Option<Vec<u8>> {
    if !text.len().is_multiple_of(2) || !text.iter().any(u8::is_ascii_digit) {
        return None;
    }
    let pairs =
        text.as_chunks::<2>().0.iter().map(|pair| Some(digit(pair[0])? << 4 | digit(pair[1])?));
    pairs.collect::<Option<Vec<_>>>().filter(|value| printable(value))
}

pub fn base64(text: &[u8]) -> Option<Vec<u8>> {
    let end = text.iter().rposition(|byte| *byte != b'=').map_or(0, |at| at + 1);
    let padded = text.len() > end;
    let web = text.iter().any(|byte| matches!(byte, b'-' | b'_'));
    let plain = text.iter().any(|byte| matches!(byte, b'+' | b'/'));
    if (padded && !text.len().is_multiple_of(4)) || (web && plain) || end % 4 == 1 {
        return None;
    }
    let (mut value, mut bits, mut held) = (Vec::with_capacity(end / 4 * 3 + 3), 0_u32, 0);
    for byte in &text[..end] {
        let digit = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        };
        bits = bits << 6 | u32::from(digit);
        held += 6;
        if held >= 8 {
            held -= 8;
            value.push((bits >> held) as u8);
        }
    }
    Some(value)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn text(encoded: &str) -> Option<String> {
        decode(encoded.as_bytes()).map(|made| String::from_utf8(made.text).unwrap())
    }

    #[test]
    fn each_encoding_is_read_in_its_place() {
        for (encoded, plain) in [
            ("k = 'dG9rZW4tMTIzNDU2Nzg5MA==';", "k = 'token-1234567890';"),
            ("k = 746f6b656e2d31323334353637383930;", "k = token-1234567890;"),
            ("k=%74oken%2D1&b", "k=token-1&b"),
            (r"k = '\u0074\u006f\u006B\u0065n'", "k = 'token'"),
            (r"k = '\\u0074\U006fken'", "k = 'token'"),
            ("k = U+0074 U+006F\tU+006B  U+0065\nn", "k = tok  e\nn"),
            (r"\ud83d", "\u{fffd}"),
        ] {
            assert_eq!(text(encoded).as_deref(), Some(plain), "{encoded}");
        }
        for plain in ["", "short", r"\u12", r"\x41", "U+00411", "%4", "aVeryLongNameWithoutDigits"]
        {
            assert_eq!(text(plain), None, "{plain}");
        }
    }

    #[test]
    fn the_place_of_what_is_decoded_is_the_encoded_one() {
        let encoded = r"a = '\u0074oken' b";
        let made = decode(encoded.as_bytes()).unwrap();
        assert_eq!(made.text, b"a = 'token' b");
        assert_eq!(made.origin([5, 10]), [5, 15]);
        assert_eq!(made.origin([12, 13]), [17, 18]);
        assert!(made.touches([5, 10]) && !made.touches([12, 13]));
    }

    #[test]
    fn beside_a_surer_encoding_the_other_is_not_read() {
        assert_eq!(
            text("%41dG9rZW4tMTIzNDU2Nzg5MA==").as_deref(),
            Some("AdG9rZW4tMTIzNDU2Nzg5MA==")
        );
    }
}
