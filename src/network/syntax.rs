use std::collections::VecDeque;

pub struct Setting {
    pub key: String,
    pub value: Option<String>,
}

struct Reader<'a> {
    bytes: &'a [u8],
    ended: bool,
}

impl Reader<'_> {
    fn next(&mut self) -> u8 {
        let (byte, size) = match self.bytes {
            [b'\r', b'\n', ..] => (b'\n', 2),
            [byte, ..] => (*byte, 1),
            [] => {
                self.ended = true;
                (b'\n', 0)
            }
        };
        self.bytes = &self.bytes[size..];
        byte
    }

    fn section(&mut self) -> Option<Vec<u8>> {
        let mut name = Vec::new();
        loop {
            match self.next() {
                _ if self.ended => return None,
                b']' => return Some(name),
                byte if is_space(byte) => return self.subsection(name, byte),
                byte if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.') => {
                    name.push(byte.to_ascii_lowercase());
                }
                _ => return None,
            }
        }
    }

    fn subsection(&mut self, mut name: Vec<u8>, mut byte: u8) -> Option<Vec<u8>> {
        while is_space(byte) {
            if byte == b'\n' {
                return None;
            }
            byte = self.next();
        }
        if byte != b'"' {
            return None;
        }
        name.push(b'.');
        loop {
            match self.next() {
                b'\n' => return None,
                b'"' => break,
                b'\\' => match self.next() {
                    b'\n' => return None,
                    byte => name.push(byte),
                },
                byte => name.push(byte),
            }
        }
        (self.next() == b']').then_some(name)
    }

    fn value(&mut self) -> Option<Vec<u8>> {
        let (mut value, mut size) = (Vec::new(), 0);
        let (mut quoted, mut comment) = (false, false);
        loop {
            match self.next() {
                b'\n' if quoted => return None,
                b'\n' => {
                    value.truncate(size);
                    return Some(value);
                }
                _ if comment => {}
                byte if is_space(byte) && !quoted => {
                    if !value.is_empty() {
                        value.push(byte);
                    }
                }
                b';' | b'#' if !quoted => comment = true,
                b'"' => {
                    quoted = !quoted;
                    size = value.len();
                }
                b'\\' => {
                    match self.next() {
                        b'\n' => continue,
                        b't' => value.push(b'\t'),
                        b'b' => value.push(8),
                        b'n' => value.push(b'\n'),
                        byte @ (b'\\' | b'"') => value.push(byte),
                        _ => return None,
                    }
                    size = value.len();
                }
                byte => {
                    value.push(byte);
                    size = value.len();
                }
            }
        }
    }
}

pub fn settings(bytes: &[u8]) -> Option<Vec<Setting>> {
    let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
    let mut reader = Reader { bytes, ended: false };
    let (mut found, mut section, mut comment) = (Vec::new(), Vec::new(), false);
    loop {
        match reader.next() {
            b'\n' if reader.ended => return Some(found),
            b'\n' => comment = false,
            byte if comment || is_space(byte) => {}
            b'#' | b';' => comment = true,
            b'[' => section = reader.section()?,
            byte if byte.is_ascii_alphabetic() => {
                let mut key = section.clone();
                key.extend([b'.', byte.to_ascii_lowercase()]);
                let mut byte = reader.next();
                while byte.is_ascii_alphanumeric() || byte == b'-' {
                    key.push(byte.to_ascii_lowercase());
                    byte = reader.next();
                }
                while matches!(byte, b' ' | b'\t') {
                    byte = reader.next();
                }
                let value = match byte {
                    b'\n' => None,
                    b'=' => Some(text(&reader.value()?)),
                    _ => return None,
                };
                found.push(Setting { key: text(&key), value });
            }
            _ => return None,
        }
    }
}

pub fn alternates(bytes: &[u8]) -> Option<Vec<String>> {
    let lines = bytes.split(|byte| *byte == b'\n');
    let lines = lines.filter(|line| !line.is_empty() && !line.starts_with(b"#"));
    lines
        .map(|line| if line[0] == b'"' { unquoted(&line[1..]) } else { Some(text(line)) })
        .collect()
}

fn unquoted(line: &[u8]) -> Option<String> {
    let (mut found, mut rest) = (Vec::new(), line.iter().copied().collect::<VecDeque<_>>());
    loop {
        match rest.pop_front()? {
            b'"' => return Some(text(&found)),
            b'\\' => found.push(match rest.pop_front()? {
                b'a' => 7,
                b'b' => 8,
                b't' => b'\t',
                b'n' => b'\n',
                b'v' => 11,
                b'f' => 12,
                b'r' => b'\r',
                byte @ (b'"' | b'\\') => byte,
                first @ b'0'..=b'3' => {
                    let mut digit = || rest.pop_front().filter(|one| matches!(one, b'0'..=b'7'));
                    let (second, third) = (digit()?, digit()?);
                    (first - b'0') << 6 | (second - b'0') << 3 | (third - b'0')
                }
                _ => return None,
            }),
            byte => found.push(byte),
        }
    }
}

pub fn line(bytes: &[u8]) -> String {
    let end = bytes.iter().rposition(|byte| !matches!(byte, b'\n' | b'\r'));
    text(&bytes[..end.map_or(0, |end| end + 1)])
}

fn text(bytes: &[u8]) -> String {
    let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

fn is_space(byte: u8) -> bool {
    matches!(byte, b' ' | b'\t' | b'\n' | b'\r')
}
