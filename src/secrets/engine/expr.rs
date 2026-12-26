use std::borrow::Cow;
use std::cell::RefCell;

use super::pattern::Pattern;
use super::tokens;

type Text<'a> = Cow<'a, [u8]>;

#[derive(Clone, Debug)]
pub enum Value<'a> {
    Text(Text<'a>),
    Number(f64),
    Truth(bool),
    List(Vec<Value<'a>>),
}

pub struct Facts<'a> {
    pub secret: &'a [u8],
    pub found: &'a [u8],
    pub line: &'a [u8],
    pub raw: &'a [u8],
    pub raw_size: usize,
    pub range: [usize; 2],
    pub line_range: [usize; 2],
    pub path: &'a [u8],
    pub confidence: RefCell<Option<String>>,
}

#[derive(Debug)]
enum Node {
    Text(Vec<u8>),
    Number(f64),
    Truth(bool),
    List(Vec<Node>),
    Name(String),
    Item,
    Let(String, Box<Node>, Box<Node>),
    Choice(Box<[Node; 3]>),
    Binary(&'static str, Box<[Node; 2]>),
    Not(Box<Node>),
    Index(Box<[Node; 2]>),
    Slice(Box<Node>, Option<Box<Node>>, Option<Box<Node>>),
    Call(String, Vec<Node>),
    Matches(Box<Node>, Pattern),
    Find(Box<Node>, Pattern),
    Contains(Box<Node>, Vec<Vec<u8>>),
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Text(Vec<u8>),
    Number(f64),
    Name(String),
    Sign(&'static str),
}

const SIGNS: [&str; 28] = [
    "||", "&&", "==", "!=", "<=", ">=", "<", ">", "(", ")", "[", "]", "{", "}", ",", ";", ":", "?",
    ".", "+", "-", "*", "/", "%", "!", "=", "#", "|",
];
const LEVELS: [&[&str]; 5] = [
    &["||"],
    &["&&"],
    &["==", "!=", "<=", ">=", "<", ">", "contains", "matches", "endsWith", "startsWith"],
    &["+", "-"],
    &["*", "/", "%"],
];

#[cfg(test)]
const CALLS: [&str; 14] = [
    "entropy",
    "tokenRatio",
    "len",
    "lower",
    "max",
    "min",
    "repeat",
    "fromBase64",
    "setConfidence",
    "startsWithAny",
    "split",
    "join",
    "replace",
    "map",
];

#[derive(Debug)]
pub struct Program(Node);

impl Program {
    pub fn new(source: &str) -> Option<Self> {
        let tokens = split(source.as_bytes())?;
        let mut reader = Reader { tokens, at: 0 };
        let node = reader.whole()?;
        (reader.at == reader.tokens.len()).then_some(Self(node))
    }

    pub fn holds(&self, facts: &Facts) -> Option<bool> {
        match run(&self.0, facts, &mut Vec::new(), None)? {
            Value::Truth(truth) => Some(truth),
            _ => None,
        }
    }

    #[cfg(test)]
    pub fn is_whole(&self) -> bool {
        fn is_ready(node: &Node) -> bool {
            match node {
                Node::List(nodes) => nodes.iter().all(is_ready),
                Node::Call(name, nodes) => CALLS.contains(&&name[..]) && nodes.iter().all(is_ready),
                Node::Let(_, one, two) => is_ready(one) && is_ready(two),
                Node::Choice(nodes) => nodes.iter().all(is_ready),
                Node::Binary(_, nodes) | Node::Index(nodes) => nodes.iter().all(is_ready),
                Node::Not(node) | Node::Contains(node, _) => is_ready(node),
                Node::Slice(node, from, to) => {
                    is_ready(node) && from.iter().chain(to).all(|node| is_ready(node))
                }
                Node::Matches(node, pattern) | Node::Find(node, pattern) => {
                    is_ready(node)
                        && [false, true].iter().all(|wide| pattern.regex(*wide).is_some())
                }
                Node::Text(_) | Node::Number(_) | Node::Truth(_) | Node::Name(_) | Node::Item => {
                    true
                }
            }
        }
        is_ready(&self.0)
    }
}

fn split(source: &[u8]) -> Option<Vec<Token>> {
    let (mut tokens, mut at) = (Vec::new(), 0);
    while at < source.len() {
        let rest = &source[at..];
        let byte = rest[0];
        if byte.is_ascii_whitespace() {
            at += 1;
        } else if rest.starts_with(b"//") {
            at += rest.iter().position(|byte| *byte == b'\n').unwrap_or(rest.len());
        } else if byte == b'`' {
            let end = rest[1..].iter().position(|byte| *byte == b'`')?;
            tokens.push(Token::Text(rest[1..=end].to_vec()));
            at += end + 2;
        } else if byte == b'"' || byte == b'\'' {
            let (text, size) = quoted(rest)?;
            tokens.push(Token::Text(text));
            at += size;
        } else if byte.is_ascii_digit() {
            let size = rest.iter().take_while(|b| b.is_ascii_digit() || **b == b'.').count();
            tokens.push(Token::Number(str::from_utf8(&rest[..size]).ok()?.parse().ok()?));
            at += size;
        } else if byte.is_ascii_alphabetic() || byte == b'_' {
            let size = rest.iter().take_while(|b| b.is_ascii_alphanumeric() || **b == b'_').count();
            tokens.push(Token::Name(String::from_utf8(rest[..size].to_vec()).ok()?));
            at += size;
        } else {
            let sign = SIGNS.iter().find(|sign| rest.starts_with(sign.as_bytes()))?;
            tokens.push(Token::Sign(sign));
            at += sign.len();
        }
    }
    Some(tokens)
}

fn quoted(rest: &[u8]) -> Option<(Vec<u8>, usize)> {
    let (mut text, mut at) = (Vec::new(), 1);
    loop {
        let byte = *rest.get(at)?;
        at += 1;
        if byte == rest[0] {
            return Some((text, at));
        }
        if byte != b'\\' {
            text.push(byte);
            continue;
        }
        let next = *rest.get(at)?;
        at += 1;
        text.push(match next {
            b'n' => b'\n',
            b'r' => b'\r',
            b't' => b'\t',
            b'x' => {
                let digits = str::from_utf8(rest.get(at..at + 2)?).ok()?;
                at += 2;
                u8::from_str_radix(digits, 16).ok()?
            }
            b'\\' | b'"' | b'\'' | b'`' => next,
            _ => return None,
        });
    }
}

struct Reader {
    tokens: Vec<Token>,
    at: usize,
}

impl Reader {
    fn takes(&mut self, sign: &str) -> bool {
        let is = matches!(self.tokens.get(self.at), Some(Token::Sign(one)) if *one == sign);
        self.at += usize::from(is);
        is
    }

    fn name(&mut self) -> Option<String> {
        let Some(Token::Name(name)) = self.tokens.get(self.at) else { return None };
        self.at += 1;
        Some(name.clone())
    }

    fn whole(&mut self) -> Option<Node> {
        if self.tokens.get(self.at) == Some(&Token::Name("let".to_string())) {
            self.at += 1;
            let name = self.name()?;
            self.takes("=").then_some(())?;
            let value = self.choice()?;
            self.takes(";").then_some(())?;
            return Some(Node::Let(name, Box::new(value), Box::new(self.whole()?)));
        }
        self.choice()
    }

    fn choice(&mut self) -> Option<Node> {
        let test = self.level(0)?;
        if !self.takes("?") {
            return Some(test);
        }
        let yes = self.choice()?;
        self.takes(":").then_some(())?;
        Some(Node::Choice(Box::new([test, yes, self.choice()?])))
    }

    fn level(&mut self, level: usize) -> Option<Node> {
        let Some(signs) = LEVELS.get(level) else { return self.unary() };
        let mut left = self.level(level + 1)?;
        loop {
            let sign = match self.tokens.get(self.at) {
                Some(Token::Sign(sign)) => signs.iter().find(|one| *one == sign),
                Some(Token::Name(name)) => signs.iter().find(|one| *one == name),
                _ => None,
            };
            let Some(sign) = sign else { return Some(left) };
            self.at += 1;
            let right = self.level(level + 1)?;
            left = match (*sign, right) {
                ("matches", Node::Text(text)) => {
                    Node::Matches(Box::new(left), Pattern::new(str::from_utf8(&text).ok()?))
                }
                (sign, right) => Node::Binary(sign, Box::new([left, right])),
            };
        }
    }

    fn unary(&mut self) -> Option<Node> {
        if self.takes("!") {
            return Some(Node::Not(Box::new(self.unary()?)));
        }
        let mut node = self.first()?;
        loop {
            if self.takes(".") {
                let name = self.name()?;
                node = Node::Index(Box::new([node, Node::Text(name.into_bytes())]));
            } else if self.takes("[") {
                let from = if self.takes(":") { None } else { Some(self.choice()?) };
                if from.is_some() && self.takes("]") {
                    node = Node::Index(Box::new([node, from?]));
                    continue;
                }
                if from.is_some() {
                    self.takes(":").then_some(())?;
                }
                let to = if self.takes("]") { None } else { Some(self.choice()?) };
                if to.is_some() {
                    self.takes("]").then_some(())?;
                }
                node = Node::Slice(Box::new(node), from.map(Box::new), to.map(Box::new));
            } else {
                return Some(node);
            }
        }
    }

    fn list(&mut self, end: &str) -> Option<Vec<Node>> {
        let mut nodes = Vec::new();
        while !self.takes(end) {
            let node = match self.takes("{") {
                true => {
                    let node = self.whole()?;
                    self.takes("}").then_some(())?;
                    node
                }
                false => self.whole()?,
            };
            nodes.push(node);
            if !self.takes(",") {
                self.takes(end).then_some(())?;
                break;
            }
        }
        Some(nodes)
    }

    fn first(&mut self) -> Option<Node> {
        let token = self.tokens.get(self.at)?.clone();
        self.at += 1;
        match token {
            Token::Text(text) => Some(Node::Text(text)),
            Token::Number(number) => Some(Node::Number(number)),
            Token::Sign("#") => Some(Node::Item),
            Token::Sign("[") => Some(Node::List(self.list("]")?)),
            Token::Sign("(") => {
                let node = self.whole()?;
                self.takes(")").then_some(node)
            }
            Token::Name(name) if name == "true" || name == "false" => {
                Some(Node::Truth(name == "true"))
            }
            Token::Name(name) if self.takes("(") => {
                let nodes = self.list(")")?;
                call(name, nodes)
            }
            Token::Name(name) => Some(Node::Name(name)),
            Token::Sign(_) => None,
        }
    }
}

fn call(name: String, mut nodes: Vec<Node>) -> Option<Node> {
    if !["matchesAny", "containsAny", "findMatch"].contains(&&name[..]) {
        return Some(Node::Call(name, nodes));
    }
    let known = nodes.pop()?;
    let subject = Box::new(nodes.pop()?);
    let texts = match known {
        Node::Text(text) => vec![text],
        Node::List(nodes) => nodes
            .into_iter()
            .map(|node| match node {
                Node::Text(text) => Some(text),
                _ => None,
            })
            .collect::<Option<_>>()?,
        _ => return None,
    };
    let written = |text: Vec<u8>| String::from_utf8(text).ok();
    Some(match &name[..] {
        "containsAny" => {
            Node::Contains(subject, texts.iter().map(|text| text.to_ascii_lowercase()).collect())
        }
        "findMatch" => Node::Find(subject, Pattern::new(&written(texts.into_iter().next()?)?)),
        _ => {
            let patterns: Vec<_> = texts.into_iter().map(written).collect::<Option<_>>()?;
            Node::Matches(subject, Pattern::any(&patterns))
        }
    })
}

type Known<'n, 'a> = Vec<(&'n str, Value<'a>)>;

fn run<'n, 'a>(
    node: &'n Node,
    facts: &Facts<'a>,
    known: &mut Known<'n, 'a>,
    item: Option<&Value<'a>>,
) -> Option<Value<'a>> {
    let owned = |text: &[u8]| Value::Text(Cow::Owned(text.to_vec()));
    Some(match node {
        Node::Text(text) => owned(text),
        Node::Number(number) => Value::Number(*number),
        Node::Truth(truth) => Value::Truth(*truth),
        Node::List(nodes) => Value::List(
            nodes.iter().map(|node| run(node, facts, known, item)).collect::<Option<_>>()?,
        ),
        Node::Item => item?.clone(),
        Node::Name(name) => known.iter().rev().find(|one| one.0 == name)?.1.clone(),
        Node::Let(name, value, rest) => {
            let value = run(value, facts, known, item)?;
            known.push((name, value));
            let result = run(rest, facts, known, item);
            known.pop();
            result?
        }
        Node::Choice(nodes) => {
            let test = truth(run(&nodes[0], facts, known, item)?)?;
            run(&nodes[if test { 1 } else { 2 }], facts, known, item)?
        }
        Node::Not(node) => Value::Truth(!truth(run(node, facts, known, item)?)?),
        Node::Binary(sign, nodes) => {
            let left = run(&nodes[0], facts, known, item)?;
            match (*sign, &left) {
                ("||", Value::Truth(true)) => return Some(Value::Truth(true)),
                ("&&", Value::Truth(false)) => return Some(Value::Truth(false)),
                _ => {}
            }
            binary(sign, left, run(&nodes[1], facts, known, item)?)?
        }
        Node::Index(nodes) => {
            if let (Node::Name(name), Node::Text(key)) = (&nodes[0], &nodes[1]) {
                return fact(name, key, facts);
            }
            let list = run(&nodes[0], facts, known, item)?;
            let at = number(run(&nodes[1], facts, known, item)?)? as usize;
            let Value::List(mut list) = list else { return None };
            (at < list.len()).then(|| list.swap_remove(at))?
        }
        Node::Slice(node, from, to) => {
            let value = run(node, facts, known, item)?;
            let size = size(&value)?;
            let mut edge = |node: &'n Option<Box<Node>>, usual: usize| match node {
                Some(node) => Some(number(run(node, facts, known, item)?)? as usize),
                None => Some(usual),
            };
            let to = edge(to, size)?.min(size);
            let from = edge(from, 0)?.min(to);
            match value {
                Value::Text(Cow::Borrowed(text)) => Value::Text(Cow::Borrowed(&text[from..to])),
                Value::Text(Cow::Owned(text)) => owned(&text[from..to]),
                Value::List(mut list) => {
                    list.truncate(to);
                    Value::List(list.split_off(from))
                }
                _ => return None,
            }
        }
        Node::Matches(node, pattern) => {
            let subject = text(run(node, facts, known, item)?)?;
            Value::Truth(pattern.fits(&subject)?.is_match(&subject))
        }
        Node::Find(node, pattern) => {
            let subject = text(run(node, facts, known, item)?)?;
            let found = pattern.fits(&subject)?.find(&subject).map(|found| found.range());
            owned(&subject[found.unwrap_or(0..0)])
        }
        Node::Contains(node, terms) => {
            let subject = text(run(node, facts, known, item)?)?.to_ascii_lowercase();
            Value::Truth(terms.iter().any(|term| holds(&subject, term)))
        }
        Node::Call(name, nodes) if name == "map" => {
            let Value::List(list) = run(nodes.first()?, facts, known, item)? else { return None };
            let body = nodes.get(1)?;
            let each = list.iter().map(|one| run(body, facts, known, Some(one)));
            Value::List(each.collect::<Option<_>>()?)
        }
        Node::Call(name, nodes) => {
            let values = nodes.iter().map(|node| run(node, facts, known, item));
            called(name, values.collect::<Option<Vec<_>>>()?, facts)?
        }
    })
}

fn fact<'a>(name: &str, key: &[u8], facts: &Facts<'a>) -> Option<Value<'a>> {
    let borrowed = |text: &'a [u8]| Some(Value::Text(Cow::Borrowed(text)));
    let place = |at: usize| Some(Value::Number(at as f64));
    match (name, key) {
        ("attributes", b"path") => borrowed(facts.path),
        ("finding", b"secret") => borrowed(facts.secret),
        ("finding", b"match") => borrowed(facts.found),
        ("finding", b"line") => borrowed(facts.line),
        ("finding", b"fragment_raw") => borrowed(facts.raw),
        ("finding", b"match_start_idx") => place(facts.range[0]),
        ("finding", b"match_end_idx") => place(facts.range[1]),
        ("finding", b"match_line_start_idx") => place(facts.line_range[0]),
        ("finding", b"match_line_end_idx") => place(facts.line_range[1]),
        _ => None,
    }
}

fn binary<'a>(sign: &str, left: Value<'a>, right: Value<'a>) -> Option<Value<'a>> {
    use Value::{Number, Text, Truth};
    Some(match (sign, left, right) {
        ("||" | "&&", Truth(_), Truth(right)) => Truth(right),
        ("==", Text(one), Text(two)) => Truth(one == two),
        ("!=", Text(one), Text(two)) => Truth(one != two),
        ("contains", Text(one), Text(two)) => Truth(holds(&one, &two)),
        ("endsWith", Text(one), Text(two)) => Truth(one.ends_with(&two)),
        ("startsWith", Text(one), Text(two)) => Truth(one.starts_with(&two)),
        ("+", Text(one), Text(two)) => Text(Cow::Owned([&one[..], &two[..]].concat())),
        ("==", Number(one), Number(two)) => Truth(one == two),
        ("!=", Number(one), Number(two)) => Truth(one != two),
        ("<", Number(one), Number(two)) => Truth(one < two),
        ("<=", Number(one), Number(two)) => Truth(one <= two),
        (">", Number(one), Number(two)) => Truth(one > two),
        (">=", Number(one), Number(two)) => Truth(one >= two),
        ("+", Number(one), Number(two)) => Number(one + two),
        ("-", Number(one), Number(two)) => Number(one - two),
        ("*", Number(one), Number(two)) => Number(one * two),
        ("/", Number(one), Number(two)) => Number(one / two),
        ("%", Number(one), Number(two)) => Number(one % two),
        _ => return None,
    })
}

fn called<'a>(name: &str, values: Vec<Value<'a>>, facts: &Facts<'a>) -> Option<Value<'a>> {
    let mut values = values.into_iter();
    let made = |text: Vec<u8>| Value::Text(Cow::Owned(text));
    let first = values.next()?;
    Some(match name {
        "entropy" => Value::Number(entropy(&text(first)?)),
        "tokenRatio" => Value::Number(tokens::ratio(&text(first)?)),
        "len" => Value::Number(match &first {
            Value::Text(text) if std::ptr::eq(&raw const **text, facts.raw) => facts.raw_size,
            Value::Text(text) => characters(text),
            Value::List(list) => list.len(),
            _ => return None,
        } as f64),
        "lower" => {
            let text = text(first)?;
            made(match str::from_utf8(&text) {
                Ok(text) => text.to_lowercase().into_bytes(),
                Err(_) => text.to_ascii_lowercase(),
            })
        }
        "max" => Value::Number(number(first)?.max(number(values.next()?)?)),
        "min" => Value::Number(number(first)?.min(number(values.next()?)?)),
        "repeat" => made(text(first)?.repeat(number(values.next()?)? as usize)),
        "fromBase64" => made(super::decode::base64(&text(first)?)?),
        "setConfidence" => {
            let level = text(first)?.into_owned();
            facts.confidence.replace(String::from_utf8(level).ok());
            Value::Truth(true)
        }
        "startsWithAny" => {
            let subject = text(first)?;
            let Value::List(list) = values.next()? else { return None };
            Value::Truth(list.into_iter().filter_map(text).any(|one| subject.starts_with(&one)))
        }
        "split" => {
            let subject = text(first)?;
            let mark = text(values.next()?)?;
            let parts = parts(&subject, &mark).into_iter().map(|part| match &subject {
                Cow::Borrowed(subject) => Value::Text(Cow::Borrowed(&subject[part])),
                Cow::Owned(subject) => made(subject[part].to_vec()),
            });
            Value::List(parts.collect())
        }
        "join" => {
            let Value::List(list) = first else { return None };
            let mark = text(values.next()?)?;
            let list = list.into_iter().map(text).collect::<Option<Vec<_>>>()?;
            made(list.join(&mark[..]))
        }
        "replace" => {
            let (subject, old, new) = (text(first)?, text(values.next()?)?, text(values.next()?)?);
            let most = values.next().and_then(number).map_or(usize::MAX, |most| most as usize);
            let mut result = Vec::new();
            for (index, part) in parts(&subject, &old).into_iter().enumerate() {
                if index > 0 {
                    result.extend_from_slice(if index <= most { &new } else { &old });
                }
                result.extend_from_slice(&subject[part]);
            }
            made(result)
        }
        _ => return None,
    })
}

fn parts(subject: &[u8], mark: &[u8]) -> Vec<std::ops::Range<usize>> {
    let (mut parts, mut from) = (Vec::new(), 0);
    if !mark.is_empty() {
        for at in memchr::memmem::find_iter(subject, mark) {
            parts.push(from..at);
            from = at + mark.len();
        }
    }
    parts.push(from..subject.len());
    parts
}

fn holds(text: &[u8], part: &[u8]) -> bool {
    memchr::memmem::find(text, part).is_some()
}

fn text(value: Value) -> Option<Text> {
    match value {
        Value::Text(text) => Some(text),
        _ => None,
    }
}

fn number(value: Value) -> Option<f64> {
    match value {
        Value::Number(number) => Some(number),
        _ => None,
    }
}

fn truth(value: Value) -> Option<bool> {
    match value {
        Value::Truth(truth) => Some(truth),
        _ => None,
    }
}

fn size(value: &Value) -> Option<usize> {
    match value {
        Value::Text(text) => Some(text.len()),
        Value::List(list) => Some(list.len()),
        _ => None,
    }
}

pub fn characters(text: &[u8]) -> usize {
    text.utf8_chunks().map(|chunk| chunk.valid().chars().count() + chunk.invalid().len()).sum()
}

fn entropy(text: &[u8]) -> f64 {
    let mut counts = [0_u32; 256];
    text.iter().for_each(|byte| counts[usize::from(*byte)] += 1);
    let shares = counts.iter().filter(|count| **count > 0);
    -shares
        .map(|count| {
            let share = f64::from(*count) / text.len() as f64;
            share * share.log2()
        })
        .sum::<f64>()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(source: &str, secret: &[u8]) -> Option<bool> {
        let raw = [b"let key = '", secret, b"';\n"].concat();
        let end = 11 + secret.len();
        Program::new(source).unwrap_or_else(|| panic!("{source}")).holds(&Facts {
            secret: &raw[11..end],
            found: &raw[4..end],
            line: &raw[..end + 2],
            raw: &raw,
            raw_size: characters(&raw),
            range: [4, end],
            line_range: [0, end + 2],
            path: b"0/file.js",
            confidence: RefCell::new(None),
        })
    }

    #[test]
    fn a_filter_is_worked_out() {
        for source in [
            r#"finding["secret"] == "Ab1-Cd2""#,
            r#"len(finding["secret"]) == 7 && !(len(finding["secret"]) > 7)"#,
            r#"lower(finding["secret"]) startsWith 'ab' && finding["secret"] endsWith `d2`"#,
            r#"finding["secret"] matches "^[A-Z][a-z]\\d-" // why"#,
            r#"matchesAny(finding["secret"], ["^x", "(?i)CD2$"])"#,
            r#"containsAny(finding["line"], ["none", "LET"])"#,
            r#"let parts = split(finding["secret"], "-"); parts[1] == "Cd2" && len(parts) == 2"#,
            r#"join(split(finding["secret"], "-")[1:], "") == "Cd2""#,
            r#"join(map(split(finding["secret"], "-"), {lower(#)}), "+") == "ab1+cd2""#,
            r#"replace(finding["secret"], "-", "") == "Ab1Cd2""#,
            r#"findMatch(finding["fragment_raw"], "[a-z]+ =") == "key =""#,
            r#"finding["fragment_raw"][finding["match_start_idx"]:finding["match_start_idx"] + 3] == "key""#,
            r#"finding["fragment_raw"][:finding["match_line_start_idx"]] == """#,
            r#"min(3, max(1, 2)) * 2 - 1 == 3 && 7 % 4 == 3 && 6 / 4 == 1.5"#,
            r#"(attributes["path"] contains ".js") ? true : false"#,
            r#"startsWithAny(finding["match"], ["a", "key"]) || entropy(finding["secret"]) < 1"#,
            r#"fromBase64("YWI") + repeat("c", 2) == "abcc""#,
        ] {
            assert_eq!(told(source, b"Ab1-Cd2"), Some(true), "{source}");
        }
    }

    #[test]
    fn what_is_not_understood_filters_nothing() {
        for source in ["", "1 +", "finding[", "\"open", "a b", "len(1", "@"] {
            assert!(Program::new(source).is_none(), "{source}");
        }
        for source in ["unknown", "len(1)", "other(\"a\")", "finding[\"other\"] == \"\"", "1"] {
            assert_eq!(told(source, b"a"), None, "{source}");
        }
    }

    #[test]
    fn lengths_are_in_characters() {
        let source = r#"len(finding["secret"]) == 3 && len(finding["fragment_raw"]) == 17"#;
        for secret in ["abc".as_bytes(), "ñañ".as_bytes(), b"\xf1a\xf1"] {
            assert_eq!(told(source, secret), Some(true), "{secret:?}");
        }
    }
}
