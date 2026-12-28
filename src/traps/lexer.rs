use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;

const MOST_TOKENS: usize = 4_000_000;
const CLOSE_ENOUGH: usize = 8;
const OPEN: u32 = u32::MAX;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Language {
    Rust,
    Go,
    Python,
    TypeScript,
    JavaScript,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Word,
    Number,
    Text,
    Sign(u8),
    Line(u32),
}

#[derive(Clone, Copy, Debug)]
pub struct Token {
    pub kind: Kind,
    start: u32,
    end: u32,
}

impl Token {
    pub fn end(&self) -> usize {
        self.end as usize
    }
}

pub struct Source<'a> {
    pub bytes: &'a [u8],
    pub tokens: Vec<Token>,
    pub comments: Vec<Range<usize>>,
    pub broken: bool,
    pairs: Vec<u32>,
}

impl<'a> Source<'a> {
    pub fn read(bytes: &'a [u8], language: Language) -> Option<Self> {
        let first = Lexer::new(bytes).run(language, language != Language::TypeScript)?;
        if first.broken && language == Language::JavaScript {
            let second = Lexer::new(bytes).run(language, false)?;
            return Some(if second.broken { first } else { second });
        }
        Some(first)
    }

    pub fn len(&self) -> usize {
        self.tokens.len()
    }

    pub fn range(&self, index: usize) -> Range<usize> {
        self.tokens.get(index).map_or(self.bytes.len()..self.bytes.len(), |token| {
            token.start as usize..token.end as usize
        })
    }

    pub fn text(&self, index: usize) -> &'a [u8] {
        &self.bytes[self.range(index)]
    }

    pub fn kind(&self, index: usize) -> Option<Kind> {
        self.tokens.get(index).map(|token| token.kind)
    }

    pub fn is(&self, index: usize, sign: u8) -> bool {
        self.kind(index) == Some(Kind::Sign(sign))
    }

    pub fn word(&self, index: usize) -> Option<&'a [u8]> {
        (self.kind(index) == Some(Kind::Word)).then(|| self.text(index))
    }

    pub fn is_word(&self, index: usize, word: &str) -> bool {
        self.word(index) == Some(word.as_bytes())
    }

    pub fn follows(&self, index: usize, pattern: &str) -> bool {
        pattern.split(' ').enumerate().all(|(step, piece)| {
            index + step < self.len() && self.text(index + step) == piece.as_bytes()
        })
    }

    pub fn close(&self, index: usize) -> usize {
        match self.pairs.get(index) {
            Some(&pair) if pair != OPEN => pair as usize,
            _ => self.len(),
        }
    }

    pub fn open(&self, index: usize) -> Option<usize> {
        self.pairs.get(index).filter(|pair| **pair != OPEN).map(|pair| *pair as usize)
    }

    pub fn has_comment(&self, range: Range<usize>) -> bool {
        let next = self.comments.partition_point(|comment| comment.start < range.start);
        self.comments.get(next).is_some_and(|comment| comment.start < range.end)
    }
}

pub fn digest(value: impl Hash) -> u64 {
    let mut hasher = DefaultHasher::new();
    value.hash(&mut hasher);
    hasher.finish()
}

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Brace,
    Hole,
    Template,
    Tag { closing: bool },
    Children,
}

struct Lexer<'a> {
    bytes: &'a [u8],
    at: usize,
    tokens: Vec<Token>,
    comments: Vec<Range<usize>>,
    modes: Vec<Mode>,
    plain_until: usize,
    broken: bool,
}

impl<'a> Lexer<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        let (tokens, comments, modes) = (Vec::new(), Vec::new(), Vec::new());
        Self { bytes, at: 0, tokens, comments, modes, plain_until: 0, broken: false }
    }

    fn run(mut self, language: Language, jsx: bool) -> Option<Source<'a>> {
        if self.bytes.starts_with(b"\xef\xbb\xbf") {
            self.at = 3;
        }
        if self.rest().starts_with(b"#!") && !self.rest().starts_with(b"#![") {
            self.comment(self.end_of_line());
        }
        let (mut fresh, mut depth) = (true, 0_usize);
        while self.at < self.bytes.len() {
            if self.tokens.len() > MOST_TOKENS {
                return None;
            }
            match language {
                Language::Rust => self.rust(),
                Language::Go => self.go(),
                Language::Python => self.python(&mut fresh, &mut depth),
                Language::TypeScript | Language::JavaScript => self.javascript(jsx),
            }
        }
        self.broken |= !self.modes.is_empty();
        let pairs = self.pair();
        let Self { bytes, tokens, comments, broken, .. } = self;
        Some(Source { bytes, tokens, comments, broken, pairs })
    }

    fn rest(&self) -> &'a [u8] {
        &self.bytes[self.at..]
    }

    fn peek(&self, ahead: usize) -> u8 {
        self.bytes.get(self.at + ahead).copied().unwrap_or(0)
    }

    fn push(&mut self, kind: Kind, end: usize) {
        let end = end.clamp(self.at + 1, self.bytes.len());
        self.tokens.push(Token { kind, start: self.at as u32, end: end as u32 });
        self.at = end;
    }

    fn comment(&mut self, end: usize) {
        self.comments.push(self.at..end);
        self.at = end;
    }

    fn end_of_line(&self) -> usize {
        self.find(b"\n").unwrap_or(self.bytes.len())
    }

    fn find(&self, text: &[u8]) -> Option<usize> {
        self.rest().windows(text.len()).position(|window| window == text).map(|at| self.at + at)
    }

    fn sign(&mut self) {
        self.push(Kind::Sign(self.peek(0)), self.at + 1);
    }

    fn word_end(&self) -> usize {
        let rest = self.rest();
        self.at + rest.iter().position(|byte| !is_word(*byte)).unwrap_or(rest.len())
    }

    fn number(&mut self) {
        let mut end = self.at;
        while let Some(byte) = self.bytes.get(end) {
            let point = *byte == b'.' && self.bytes.get(end + 1).is_some_and(u8::is_ascii_digit);
            if !is_word(*byte) && !point {
                break;
            }
            end += 1;
        }
        self.push(Kind::Number, end);
    }

    fn string(&mut self, open: usize, quote: &[u8], escapes: bool, lines: bool) {
        let mut end = self.at + open;
        while end < self.bytes.len() {
            if self.bytes[end..].starts_with(quote) {
                return self.push(Kind::Text, end + quote.len());
            }
            match self.bytes[end] {
                b'\\' if escapes => {
                    let windows = self.bytes[end..].starts_with(b"\\\r\n");
                    end += if windows { 3 } else { 2 };
                }
                b'\n' if !lines => break,
                _ => end += 1,
            }
        }
        self.broken = true;
        self.push(Kind::Text, end);
    }

    fn slash_comment(&mut self, nested: bool) -> bool {
        if self.rest().starts_with(b"//") {
            self.comment(self.end_of_line());
        } else if self.rest().starts_with(b"/*") {
            let (mut end, mut depth) = (self.at + 2, 1);
            while depth > 0 && end < self.bytes.len() {
                let rest = &self.bytes[end..];
                if rest.starts_with(b"*/") {
                    depth -= 1;
                    end += 2;
                } else if nested && rest.starts_with(b"/*") {
                    depth += 1;
                    end += 2;
                } else {
                    end += 1;
                }
            }
            self.broken |= depth > 0;
            self.comment(end);
        } else {
            return false;
        }
        true
    }

    fn rust(&mut self) {
        match self.peek(0) {
            byte if byte.is_ascii_whitespace() => self.at += 1,
            b'/' if self.slash_comment(true) => {}
            b'"' => self.string(1, b"\"", true, true),
            b'\'' => self.quote(1),
            b'b' if self.peek(1) == b'\'' => self.quote(2),
            b'0'..=b'9' => self.number(),
            byte if is_word(byte) => {
                let end = self.word_end();
                let word = &self.bytes[self.at..end];
                let hashes = self.bytes[end..].iter().take_while(|byte| **byte == b'#').count();
                let quoted = self.bytes.get(end + hashes) == Some(&b'"');
                if quoted && matches!(word, b"r" | b"br" | b"cr") {
                    let quote = [b"\"".as_slice(), &b"#".repeat(hashes)].concat();
                    self.string(word.len() + hashes + 1, &quote, false, true);
                } else if quoted && hashes == 0 && matches!(word, b"b" | b"c") {
                    self.string(2, b"\"", true, true);
                } else if word == b"r" && hashes == 1 && is_word(self.peek(2)) {
                    self.at = end + 1;
                    self.push(Kind::Word, self.word_end());
                } else {
                    self.push(Kind::Word, end);
                }
            }
            _ => self.sign(),
        }
    }

    fn go(&mut self) {
        match self.peek(0) {
            byte if byte.is_ascii_whitespace() => self.at += 1,
            b'/' if self.slash_comment(false) => {}
            quote @ (b'"' | b'\'') => self.string(1, &[quote], true, false),
            b'`' => self.string(1, b"`", false, true),
            b'0'..=b'9' => self.number(),
            byte if is_word(byte) => self.push(Kind::Word, self.word_end()),
            _ => self.sign(),
        }
    }

    fn quote(&mut self, open: usize) {
        let inside = &self.bytes[(self.at + open).min(self.bytes.len())..];
        if inside.first() == Some(&b'\\') {
            return self.string(open, b"'", true, false);
        }
        let first = inside.iter().skip(1).take(4).take_while(|byte| **byte & 0xc0 == 0x80).count();
        if inside.get(first + 1) == Some(&b'\'') {
            return self.push(Kind::Text, self.at + open + first + 2);
        }
        let name = inside.iter().position(|byte| !is_word(*byte)).unwrap_or(inside.len());
        self.push(Kind::Word, self.at + open + name);
    }

    fn python(&mut self, fresh: &mut bool, depth: &mut usize) {
        if *fresh {
            let mut indent = 0;
            while let byte @ (b' ' | b'\t' | b'\x0c') = self.peek(0) {
                indent = if byte == b'\t' { (indent / 8 + 1) * 8 } else { indent + 1 };
                self.at += 1;
            }
            *fresh = false;
            if self.at == self.bytes.len() {
                return;
            }
            if !matches!(self.peek(0), b'\n' | b'\r' | b'#') {
                let at = self.at as u32;
                self.tokens.push(Token { kind: Kind::Line(indent), start: at, end: at });
            }
        }
        match self.peek(0) {
            b'\n' => {
                self.at += 1;
                *fresh = *depth == 0;
            }
            b'\\' => {
                let ending = if self.peek(1) == b'\r' { 3 } else { 2 };
                self.at = (self.at + ending).min(self.bytes.len());
            }
            byte if byte.is_ascii_whitespace() => self.at += 1,
            b'#' => self.comment(self.end_of_line()),
            b'"' | b'\'' => self.python_string(0, false),
            b'0'..=b'9' => self.number(),
            byte if is_word(byte) => {
                let end = self.word_end();
                let word = &self.bytes[self.at..end];
                let prefix = word.len() <= 3 && word.iter().all(|b| b"rRbBfFuUtT".contains(b));
                if prefix && matches!(self.bytes.get(end), Some(b'"' | b'\'')) {
                    let holes = word.iter().any(|byte| b"fFtT".contains(byte));
                    self.python_string(word.len(), holes);
                } else {
                    self.push(Kind::Word, end);
                }
            }
            byte => {
                match byte {
                    b'(' | b'[' | b'{' => *depth += 1,
                    b')' | b']' | b'}' => *depth = depth.saturating_sub(1),
                    _ => {}
                }
                self.sign();
            }
        }
    }

    fn python_string(&mut self, prefix: usize, holes: bool) {
        let start = self.at + prefix;
        let quote = self.bytes[start];
        let triple = self.bytes[start..].starts_with(&[quote; 3]);
        if holes && !triple && self.at >= self.plain_until {
            match self.end_with_holes(start + 1, quote) {
                Some(end) => return self.push(Kind::Text, end),
                None => self.plain_until = self.end_of_line(),
            }
        }
        let quotes = &[quote; 3][..if triple { 3 } else { 1 }];
        self.string(prefix + quotes.len(), quotes, true, triple);
    }

    fn end_with_holes(&self, mut at: usize, quote: u8) -> Option<usize> {
        let mut depth = 0;
        while let Some(&byte) = self.bytes.get(at) {
            match byte {
                b'\n' => return None,
                b'\\' => at += 1,
                b'{' if depth == 0 && self.bytes.get(at + 1) == Some(&b'{') => at += 1,
                b'{' => depth += 1,
                b'}' if depth > 0 => depth -= 1,
                byte if byte == quote && depth == 0 => return Some(at + 1),
                b'"' | b'\'' if depth > 0 => {
                    let inside = &self.bytes[at + 1..];
                    at += 1 + inside.iter().position(|b| *b == byte || *b == b'\n')?;
                }
                _ => {}
            }
            at += 1;
        }
        None
    }

    fn javascript(&mut self, jsx: bool) {
        match self.modes.last() {
            Some(Mode::Template) => return self.template(),
            Some(Mode::Tag { closing }) => return self.tag(*closing),
            Some(Mode::Children) => return self.children(),
            Some(Mode::Brace | Mode::Hole) | None => {}
        }
        match self.peek(0) {
            byte if byte.is_ascii_whitespace() => self.at += 1,
            b'/' if self.slash_comment(false) => {}
            b'/' if self.at >= self.plain_until && self.expects_value() => match self.regex() {
                Some(end) => self.push(Kind::Text, end),
                None => {
                    self.plain_until = self.end_of_line();
                    self.sign();
                }
            },
            quote @ (b'"' | b'\'') => self.string(1, &[quote], true, false),
            b'`' => {
                self.push(Kind::Text, self.at + 1);
                self.modes.push(Mode::Template);
            }
            b'{' => {
                self.sign();
                self.modes.push(Mode::Brace);
            }
            b'}' => {
                self.sign();
                self.modes.pop();
            }
            b'<' if jsx && self.expects_value() && self.is_tag() => {
                self.sign();
                self.modes.push(Mode::Tag { closing: false });
            }
            b'0'..=b'9' => self.number(),
            byte if is_word(byte) => self.push(Kind::Word, self.word_end()),
            _ => self.sign(),
        }
    }

    fn expects_value(&self) -> bool {
        let Some(last) = self.tokens.last() else { return true };
        match last.kind {
            Kind::Sign(sign) => !matches!(sign, b')' | b']' | b'}'),
            Kind::Word => matches!(
                &self.bytes[last.start as usize..last.end as usize],
                b"return"
                    | b"typeof"
                    | b"case"
                    | b"in"
                    | b"of"
                    | b"delete"
                    | b"void"
                    | b"throw"
                    | b"new"
                    | b"do"
                    | b"else"
                    | b"instanceof"
                    | b"await"
                    | b"yield"
                    | b"default"
            ),
            _ => false,
        }
    }

    fn regex(&self) -> Option<usize> {
        let (mut at, mut set) = (self.at + 1, false);
        loop {
            match self.bytes.get(at)? {
                b'\n' => return None,
                b'\\' => at += 1,
                b'[' => set = true,
                b']' => set = false,
                b'/' if !set => break,
                _ => {}
            }
            at += 1;
        }
        let flags = self.bytes[at + 1..].iter().take_while(|byte| is_word(**byte)).count();
        Some(at + 1 + flags)
    }

    fn is_tag(&self) -> bool {
        let rest = &self.rest()[1..];
        let name = rest.iter().take_while(|b| is_word(**b) || b".-:".contains(b)).count();
        let generic = rest[..name].first().is_some_and(u8::is_ascii_uppercase);
        let space = rest[name..].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
        let after = &rest[name + space..];
        match rest.first() {
            Some(b'>') => true,
            Some(byte) if is_word(*byte) && !byte.is_ascii_digit() => {
                let parameters = after.starts_with(b",")
                    || after.starts_with(b"extends ")
                    || (generic && after.starts_with(b">("));
                !parameters
            }
            _ => false,
        }
    }

    fn template(&mut self) {
        let mut end = self.at;
        while end < self.bytes.len() {
            match self.bytes[end] {
                b'`' => {
                    self.modes.pop();
                    return self.push(Kind::Text, end + 1);
                }
                b'$' if self.bytes.get(end + 1) == Some(&b'{') => {
                    self.push(Kind::Text, end + 1);
                    self.sign();
                    return self.modes.push(Mode::Hole);
                }
                b'\\' => end += 2,
                _ => end += 1,
            }
        }
        self.push(Kind::Text, end);
    }

    fn tag(&mut self, closing: bool) {
        match self.peek(0) {
            byte if byte.is_ascii_whitespace() => self.at += 1,
            b'/' if self.slash_comment(false) => {}
            quote @ (b'"' | b'\'') => self.string(1, &[quote], false, true),
            b'{' => {
                self.sign();
                self.modes.push(Mode::Hole);
            }
            b'>' => {
                let single = self.tokens.last().is_some_and(|token| token.kind == Kind::Sign(b'/'));
                self.sign();
                self.modes.pop();
                if closing {
                    self.modes.pop();
                } else if !single {
                    self.modes.push(Mode::Children);
                }
            }
            byte if is_word(byte) => self.push(Kind::Word, self.word_end()),
            _ => self.sign(),
        }
    }

    fn children(&mut self) {
        match self.peek(0) {
            b'{' => {
                self.sign();
                self.modes.push(Mode::Hole);
            }
            b'<' => {
                let closing = self.peek(1) == b'/';
                self.sign();
                if closing {
                    self.sign();
                }
                self.modes.push(Mode::Tag { closing });
            }
            _ => {
                let rest = self.rest();
                let end = rest.iter().position(|byte| matches!(byte, b'{' | b'<'));
                self.at += end.unwrap_or(rest.len());
            }
        }
    }

    fn pair(&mut self) -> Vec<u32> {
        let mut pairs = vec![OPEN; self.tokens.len()];
        let mut open: Vec<(u8, usize)> = Vec::new();
        for (index, token) in self.tokens.iter().enumerate() {
            let Kind::Sign(sign) = token.kind else { continue };
            match sign {
                b'(' => open.push((b')', index)),
                b'[' => open.push((b']', index)),
                b'{' => open.push((b'}', index)),
                b')' | b']' | b'}' => {
                    let near = open.iter().rev().take(CLOSE_ENOUGH);
                    match near.map(|(close, _)| *close).position(|close| close == sign) {
                        Some(extra) => {
                            self.broken |= extra > 0;
                            open.truncate(open.len() - extra);
                            if let Some((_, start)) = open.pop() {
                                pairs[start] = index as u32;
                                pairs[index] = start as u32;
                            }
                        }
                        None => self.broken = true,
                    }
                }
                _ => {}
            }
        }
        self.broken |= !open.is_empty();
        pairs
    }
}

fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$') || byte >= 0x80
}
