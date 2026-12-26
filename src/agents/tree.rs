use std::collections::HashSet;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::iter;
use std::ops::Range;

use toml::Spanned;
use toml::de::{DeTable, DeValue};

const DEEPEST: usize = 100;

#[derive(Debug)]
pub struct Node {
    pub value: Value,
    pub range: Range<usize>,
}

#[derive(Debug)]
pub enum Value {
    Unknown,
    Plain(String),
    Flag(bool),
    Text(String),
    List(Vec<Node>),
    Map(Vec<Entry>),
}

#[derive(Debug)]
pub struct Entry {
    pub key: String,
    pub start: usize,
    pub node: Node,
}

#[derive(Default)]
pub struct Tree {
    pub root: Option<Node>,
    pub loose: bool,
    pub repeated: bool,
}

impl Entry {
    pub fn range(&self) -> Range<usize> {
        self.start..self.node.range.end
    }
}

impl Node {
    pub fn entries(&self) -> &[Entry] {
        if let Value::Map(entries) = &self.value { entries } else { &[] }
    }

    pub fn items(&self) -> &[Node] {
        if let Value::List(items) = &self.value { items } else { &[] }
    }

    pub fn all<'a>(&'a self, key: &str) -> impl Iterator<Item = &'a Entry> {
        self.entries().iter().filter(move |entry| entry.key == key)
    }

    pub fn at(&self, path: &[&str]) -> Vec<&Entry> {
        let Some((last, folders)) = path.split_last() else { return Vec::new() };
        let mut nodes = vec![self];
        for key in folders {
            nodes = nodes.iter().flat_map(|node| node.all(key)).map(|entry| &entry.node).collect();
        }
        nodes.into_iter().flat_map(|node| node.all(last)).collect()
    }

    pub fn text(&self) -> Option<&str> {
        match &self.value {
            Value::Text(text) | Value::Plain(text) => Some(text),
            _ => None,
        }
    }

    pub fn words(&self) -> Vec<&str> {
        self.text().into_iter().chain(self.items().iter().filter_map(Node::text)).collect()
    }

    pub fn is(&self, flag: bool) -> bool {
        matches!(self.value, Value::Flag(value) if value == flag)
    }

    pub fn has(&self, key: &str) -> bool {
        self.all(key).next().is_some()
    }

    pub fn is_unclear(&self) -> bool {
        matches!(self.value, Value::Unknown)
            || self.items().iter().any(Node::is_unclear)
            || self.entries().iter().any(|entry| entry.key == "<<" || entry.node.is_unclear())
    }

    pub fn digest(&self) -> u64 {
        let mut hasher = DefaultHasher::new();
        self.hash(&mut hasher);
        hasher.finish()
    }
}

impl Hash for Node {
    fn hash<H: Hasher>(&self, state: &mut H) {
        match &self.value {
            Value::Unknown => 0.hash(state),
            Value::Plain(text) => (1, text).hash(state),
            Value::Flag(flag) => (2, flag).hash(state),
            Value::Text(text) => (3, text).hash(state),
            Value::List(items) => (4, items).hash(state),
            Value::Map(entries) => {
                (5, entries.len()).hash(state);
                for entry in entries {
                    (&entry.key, &entry.node).hash(state);
                }
            }
        }
    }
}

pub fn json(text: &str) -> Tree {
    let mut reader = Reader { text, at: 0, yaml: false, loose: false, repeated: false };
    if text.starts_with('\u{feff}') {
        reader.at = '\u{feff}'.len_utf8();
    }
    let root = reader.value(0);
    reader.skip();
    let whole = reader.at == text.len();
    Tree { root: root.filter(|_| whole), loose: reader.loose, repeated: reader.repeated }
}

struct Reader<'a> {
    text: &'a str,
    at: usize,
    yaml: bool,
    loose: bool,
    repeated: bool,
}

impl Reader<'_> {
    fn next(&self) -> Option<u8> {
        self.text.as_bytes().get(self.at).copied()
    }

    fn skip(&mut self) {
        loop {
            let rest = &self.text[self.at..];
            let blank = rest.len() - rest.trim_start_matches([' ', '\t', '\r', '\n']).len();
            let rest = &rest[blank..];
            self.at += blank;
            let comment = if rest.starts_with(if self.yaml { "#" } else { "//" }) {
                rest.find('\n').unwrap_or(rest.len())
            } else if rest.starts_with("/*") {
                rest.find("*/").map_or(rest.len(), |end| end + 2)
            } else {
                return;
            };
            self.loose = true;
            self.at += comment;
        }
    }

    fn take(&mut self, byte: u8) -> bool {
        self.skip();
        let found = self.next() == Some(byte);
        self.at += usize::from(found);
        found
    }

    fn value(&mut self, depth: usize) -> Option<Node> {
        self.skip();
        let start = self.at;
        if depth > DEEPEST {
            return None;
        }
        let value = match self.next()? {
            b'{' => {
                self.at += 1;
                let mut entries = Vec::new();
                while !self.take(b'}') {
                    self.skip();
                    let start = self.at;
                    let key = if matches!(self.next()?, b'"' | b'\'') {
                        self.quoted()?
                    } else if self.yaml {
                        self.bare()
                    } else {
                        return None;
                    };
                    let node = if self.take(b':') {
                        self.value(depth + 1)?
                    } else if self.yaml {
                        Node { value: Value::Unknown, range: start..self.at }
                    } else {
                        return None;
                    };
                    entries.push(Entry { key, start, node });
                    self.separate(b'}')?;
                }
                let mut seen = HashSet::new();
                self.repeated |= !entries.iter().all(|entry| seen.insert(&entry.key));
                Value::Map(entries)
            }
            b'[' => {
                self.at += 1;
                let mut items = Vec::new();
                while !self.take(b']') {
                    items.push(self.value(depth + 1)?);
                    self.separate(b']')?;
                }
                Value::List(items)
            }
            b'"' => Value::Text(self.quoted()?),
            b'\'' if self.yaml => Value::Text(self.quoted()?),
            _ => scalar(self.bare(), self.yaml)?,
        };
        Some(Node { value, range: start..self.at })
    }

    fn separate(&mut self, end: u8) -> Option<()> {
        if self.take(b',') {
            self.skip();
            self.loose |= self.next() == Some(end);
            return Some(());
        }
        (self.next() == Some(end)).then_some(())
    }

    fn bare(&mut self) -> String {
        let rest = &self.text[self.at..];
        let mut end = rest.len();
        for (at, character) in rest.char_indices() {
            let stop = match character {
                ',' | '[' | ']' | '{' | '}' | '\n' => true,
                ':' if self.yaml => rest[at + 1..].starts_with([' ', '\n', '\r']),
                ':' | ' ' | '\t' | '\r' | '/' | '"' => !self.yaml,
                _ => false,
            };
            if stop {
                end = at;
                break;
            }
        }
        self.at += end;
        rest[..end].trim_end().to_string()
    }

    fn quoted(&mut self) -> Option<String> {
        let quote = char::from(self.next()?);
        if quote == '\'' && !self.yaml {
            return None;
        }
        self.at += 1;
        let mut value = String::new();
        let mut characters = self.text[self.at..].char_indices().peekable();
        while let Some((at, character)) = characters.next() {
            match character {
                '\'' if quote == '\''
                    && characters.next_if(|(_, next)| *next == '\'').is_some() =>
                {
                    value.push('\'');
                }
                character if character == quote => {
                    self.at += at + 1;
                    return Some(value);
                }
                '\\' if quote == '"' => {
                    let (_, escaped) = characters.next()?;
                    let plain = match escaped {
                        'n' => Some('\n'),
                        't' => Some('\t'),
                        'r' => Some('\r'),
                        'b' => Some('\u{8}'),
                        'f' => Some('\u{c}'),
                        'u' => None,
                        '"' | '\\' | '/' => Some(escaped),
                        _ if self.yaml => Some(escaped),
                        _ => return None,
                    };
                    let Some(plain) = plain else {
                        let mut code = hex(&mut characters)?;
                        let rest = &self.text[self.at..];
                        let next = characters.peek().map_or(rest.len(), |(at, _)| *at);
                        if (0xd800..0xdc00).contains(&code) && rest[next..].starts_with("\\u") {
                            characters.nth(1);
                            let low = hex(&mut characters)?;
                            code = 0x10000
                                + ((code - 0xd800) << 10)
                                + (low.wrapping_sub(0xdc00) & 0x3ff);
                        }
                        value.push(char::from_u32(code).unwrap_or('\u{fffd}'));
                        continue;
                    };
                    value.push(plain);
                }
                '\n' | '\r' if !self.yaml => return None,
                character => value.push(character),
            }
        }
        None
    }
}

fn hex(characters: &mut impl Iterator<Item = (usize, char)>) -> Option<u32> {
    let mut code = 0;
    for _ in 0..4 {
        code = code * 16 + characters.next()?.1.to_digit(16)?;
    }
    Some(code)
}

fn scalar(text: String, yaml: bool) -> Option<Value> {
    Some(match &text[..] {
        "true" => Value::Flag(true),
        "false" => Value::Flag(false),
        "True" | "TRUE" if yaml => Value::Flag(true),
        "False" | "FALSE" if yaml => Value::Flag(false),
        _ if yaml && text.starts_with(['&', '*', '!']) => Value::Unknown,
        _ if yaml || text == "null" => Value::Plain(text),
        _ if text.parse::<f64>().is_ok() => Value::Plain(text),
        _ => return None,
    })
}

pub fn toml(text: &str) -> Tree {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    let table = DeTable::parse(text).ok();
    Tree { root: table.map(|table| from_table(table.get_ref(), 0..text.len())), ..Tree::default() }
}

fn from_table(table: &DeTable, whole: Range<usize>) -> Node {
    let entries: Vec<_> = table
        .iter()
        .map(|(key, value)| Entry {
            key: key.get_ref().to_string(),
            start: key.span().start,
            node: from_value(value),
        })
        .collect();
    let range = around(entries.iter().map(Entry::range)).unwrap_or(whole);
    Node { value: Value::Map(entries), range }
}

fn from_value(value: &Spanned<DeValue>) -> Node {
    let range = value.span();
    let plain = match value.get_ref() {
        DeValue::Table(table) => return from_table(table, range),
        DeValue::Array(items) => {
            let items: Vec<_> = items.iter().map(from_value).collect();
            let inner = around(items.iter().map(|item| item.range.clone()));
            let range = around(inner.into_iter().chain([range.clone()])).unwrap_or(range);
            return Node { value: Value::List(items), range };
        }
        DeValue::String(text) => Value::Text(text.to_string()),
        DeValue::Boolean(flag) => Value::Flag(*flag),
        DeValue::Integer(number) => Value::Plain(number.as_str().to_string()),
        DeValue::Float(number) => Value::Plain(number.as_str().to_string()),
        DeValue::Datetime(date) => Value::Plain(date.to_string()),
    };
    Node { value: plain, range }
}

fn around(ranges: impl Iterator<Item = Range<usize>>) -> Option<Range<usize>> {
    ranges
        .filter(|range| range.end > 0)
        .reduce(|one, other| one.start.min(other.start)..one.end.max(other.end))
}

struct Line<'a> {
    indent: usize,
    start: usize,
    text: &'a str,
}

pub fn front(text: &str) -> Option<Tree> {
    let start = if text.starts_with('\u{feff}') { 3 } else { 0 };
    let first = text[start..].split_inclusive('\n').next()?;
    if first.trim_end() != "---" {
        return None;
    }
    let mut lines = Vec::new();
    let mut at = start + first.len();
    let mut closed = false;
    for whole in text[at..].split_inclusive('\n') {
        if matches!(whole.trim_end(), "---" | "...") {
            closed = true;
            break;
        }
        let body = whole.trim_start_matches(' ');
        let indent = whole.len() - body.len();
        lines.push(Line { indent, start: at + indent, text: body.trim_end() });
        at += whole.len();
    }
    if !closed {
        return None;
    }
    let mut yaml = Yaml { text: &text[..at], lines, at: 0, broken: false, repeated: false };
    let root = yaml.block(0, 0);
    yaml.blank();
    yaml.broken |= yaml.at < yaml.lines.len();
    let root = match root {
        Some(node) if matches!(node.value, Value::Map(_)) => Some(node),
        None if !yaml.broken => Some(Node { value: Value::Map(Vec::new()), range: start..at }),
        _ => None,
    };
    Some(Tree { root, loose: yaml.broken, repeated: yaml.repeated })
}

struct Yaml<'a> {
    text: &'a str,
    lines: Vec<Line<'a>>,
    at: usize,
    broken: bool,
    repeated: bool,
}

impl<'a> Yaml<'a> {
    fn blank(&mut self) {
        while self
            .lines
            .get(self.at)
            .is_some_and(|line| line.text.is_empty() || line.text.starts_with('#'))
        {
            self.at += 1;
        }
    }

    fn block(&mut self, indent: usize, depth: usize) -> Option<Node> {
        self.blank();
        let first = self.lines.get(self.at)?;
        if first.indent < indent {
            return None;
        }
        let (indent, start) = (first.indent, first.start);
        if depth > DEEPEST || first.text.starts_with('\t') {
            self.broken = true;
            self.at = self.lines.len();
            return None;
        }
        let value = if is_item(first.text) {
            Value::List(iter::from_fn(|| self.item(indent, depth)).collect())
        } else if key(first.text).is_some() {
            let mut entries: Vec<Entry> = Vec::new();
            let mut seen = HashSet::new();
            while let Some(entry) = self.entry(indent, depth) {
                self.repeated |= !seen.insert(entry.key.clone());
                entries.push(entry);
            }
            Value::Map(entries)
        } else {
            let (start, text) = (first.start, first.text);
            self.at += 1;
            return Some(self.scalar(start, text, indent));
        };
        let last = &self.lines[self.at - 1];
        Some(Node { value, range: start..last.start + last.text.len() })
    }

    fn item(&mut self, indent: usize, depth: usize) -> Option<Node> {
        self.blank();
        let line = self.lines.get_mut(self.at)?;
        if line.indent != indent || !is_item(line.text) {
            return None;
        }
        let start = line.start;
        let rest = line.text[1..].trim_start();
        if rest.is_empty() || rest.starts_with('#') {
            self.at += 1;
            let nested = self.block(indent + 1, depth + 1);
            return Some(nested.unwrap_or(Node { value: Value::Unknown, range: start..start + 1 }));
        }
        let shift = line.text.len() - rest.len();
        *line = Line { indent: indent + shift, start: start + shift, text: rest };
        self.block(indent + shift, depth + 1)
    }

    fn entry(&mut self, indent: usize, depth: usize) -> Option<Entry> {
        self.blank();
        let line = self.lines.get(self.at)?;
        if line.indent != indent || is_item(line.text) {
            return None;
        }
        let start = line.start;
        let Some((key, value)) = key(line.text) else {
            self.broken = true;
            self.at += 1;
            return self.entry(indent, depth);
        };
        let rest = &line.text[value..];
        let from = start + value;
        self.at += 1;
        let node = if rest.is_empty() || rest.starts_with('#') {
            self.blank();
            let nested = self.lines.get(self.at).is_some_and(|next| {
                next.indent > indent || (next.indent == indent && is_item(next.text))
            });
            let nested = if nested { self.block(indent, depth + 1) } else { None };
            nested.unwrap_or(Node { value: Value::Plain(String::new()), range: from..from })
        } else {
            self.scalar(from, rest, indent)
        };
        Some(Entry { key, start, node })
    }

    fn scalar(&mut self, start: usize, text: &str, indent: usize) -> Node {
        if text.starts_with(['[', '{', '"', '\'']) {
            let (repeated, all) = (false, self.text);
            let mut reader = Reader { text: all, at: start, yaml: true, loose: false, repeated };
            if let Some(node) = reader.value(0) {
                self.repeated |= reader.repeated;
                while self.lines.get(self.at).is_some_and(|line| line.start < node.range.end) {
                    self.at += 1;
                }
                let end = self.text[node.range.end..].split('\n').next().unwrap_or_default().trim();
                if end.is_empty() || end.starts_with('#') {
                    return node;
                }
            }
            self.broken = true;
            return Node { value: Value::Unknown, range: start..start + text.len() };
        }
        let literal = text.starts_with(['|', '>']);
        let mut end = start + text.len();
        let mut value = String::new();
        if !literal {
            value += text.split(" #").next().unwrap_or(text).trim_end();
        }
        while let Some(line) = self.lines.get(self.at) {
            if !line.text.is_empty() && line.indent <= indent {
                break;
            }
            value.push(if literal { '\n' } else { ' ' });
            value += line.text;
            end = end.max(line.start + line.text.len());
            self.at += 1;
        }
        let value = value.trim().to_string();
        let value = if literal { Value::Text(value) } else { scalar(value, true).unwrap() };
        Node { value, range: start..end }
    }
}

fn is_item(text: &str) -> bool {
    text == "-" || text.starts_with("- ")
}

fn key(text: &str) -> Option<(String, usize)> {
    let quote = text.chars().next().filter(|first| matches!(first, '"' | '\''));
    let (key, after) = match quote {
        Some(quote) => {
            let end = text[1..].find(quote)? + 1;
            (&text[1..end], end + 1)
        }
        None => {
            let spaced = text.find(": ").or_else(|| text.find(":\t"));
            let end = spaced.or_else(|| text.ends_with(':').then(|| text.len() - 1))?;
            (text[..end].trim_end(), end)
        }
    };
    let rest = text[after..].trim_start().strip_prefix(':')?;
    let value = rest.trim_start();
    Some((key.to_string(), text.len() - value.len()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(tree: &Tree, path: &[&str]) -> Vec<String> {
        let root = tree.root.as_ref().unwrap();
        let found = root.at(path);
        found.iter().flat_map(|entry| entry.node.words()).map(str::to_string).collect()
    }

    #[test]
    fn json_is_read_with_its_places() {
        let text = "\u{feff}{\"a\": {\"b\": [\"x\\u0041\\ud83d\\ude00\", 1.5]}, \"c\": true}";
        let tree = json(text);
        assert_eq!(words(&tree, &["a", "b"]), ["xA😀", "1.5"]);
        let root = tree.root.unwrap();
        assert_eq!(&text[root.at(&["c"])[0].range()], "\"c\": true");
        assert!(!tree.loose && !tree.repeated);
    }

    #[test]
    fn comments_and_repeated_keys_are_noticed() {
        let tree = json("{// one\n\"a\": 1, /* two */ \"a\": [2,],}");
        assert!(tree.loose && tree.repeated);
        assert_eq!(words(&tree, &["a"]), ["1", "2"]);
    }

    #[test]
    fn broken_json_is_not_read() {
        let deep = "[".repeat(100_000);
        let nested = "{\"a\":".repeat(100_000);
        for text in ["", "{", "{\"a\" 1}", "{\"a\": 1} x", "{'a': 1}", "\"a\nb\"", "\"\\q\"", "tru"]
        {
            assert!(json(text).root.is_none(), "{text}");
        }
        assert!(json(&deep).root.is_none() && json(&nested).root.is_none());
        assert!(toml(&format!("a = {deep}")).root.is_none());
        assert!(front(&format!("---\na: {deep}\n---\n")).unwrap().loose);
        assert!(front(&format!("---\n{}a\n---\n", "- ".repeat(5000))).unwrap().root.is_none());
    }

    #[test]
    fn toml_tables_include_their_header() {
        let text = "a = 1\n[s.x]\ncommand = \"npx\"\n[s.x.env]\nK = \"v\"\n[[h]]\nc = 'y'\n";
        let tree = toml(text);
        assert_eq!(words(&tree, &["s", "x", "command"]), ["npx"]);
        let root = tree.root.unwrap();
        let range = root.at(&["s", "x"])[0].range();
        assert_eq!(&text[range], "x]\ncommand = \"npx\"\n[s.x.env]\nK = \"v\"");
        assert!(toml("a = 1\na = 2\n").root.is_none());
    }

    #[test]
    fn a_header_is_read_like_its_agent_does() {
        let text = "---\nname: x # y\ndescription: Use when: it\n  goes on\n\"tools\":\n- Read\n- \
                    'Bash(a: b)'\nhooks:\n  PreToolUse:\n    - matcher: \"Bash\"\n      hooks:\n        \
                    - type: command\n          command: |\n            run\n            me\nmore: \
                    [a, {b: c}]\nmode: bypass\n---\nbody\n";
        let tree = front(text).unwrap();
        assert!(!tree.loose);
        assert_eq!(words(&tree, &["name"]), ["x"]);
        assert_eq!(words(&tree, &["description"]), ["Use when: it goes on"]);
        assert_eq!(words(&tree, &["tools"]), ["Read", "Bash(a: b)"]);
        assert_eq!(words(&tree, &["mode"]), ["bypass"]);
        let root = tree.root.unwrap();
        let group = &root.at(&["hooks", "PreToolUse"])[0].node.items()[0];
        let handler = &group.at(&["hooks"])[0].node.items()[0];
        assert_eq!(handler.at(&["command"])[0].node.text(), Some("run\nme"));
        assert_eq!(root.at(&["more"])[0].node.items().len(), 2);
    }

    #[test]
    fn a_header_that_is_not_understood_is_noticed() {
        assert!(front("# title\n").is_none());
        assert!(front("---\nname: x\n").is_none());
        for text in ["a: *b", "a:\n  - &c d", "a: !!str x", "a:\n  <<: {x: y}"] {
            let tree = front(&format!("---\n{text}\n---\n")).unwrap();
            assert!(tree.root.unwrap().is_unclear(), "{text}");
        }
        assert!(front("---\na: 1\nloose words\n---\n").unwrap().loose);
        assert!(front("---\na: [1\n---\n").unwrap().loose);
        assert!(front("---\na: 1\na: 2\n---\n").unwrap().repeated);
    }
}
