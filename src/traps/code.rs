use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use super::form::{self, Form};
use super::lexer::{Kind, Language, Source, digest};
use super::{Fact, Mark};

const LONGEST_NAME: usize = 80;
const NEAR: usize = 200;
const SMALL: usize = 80;
const FAR: usize = 5000;

#[derive(Default)]
pub struct Analysis {
    pub functions: Vec<Function>,
    pub marks: Vec<Mark>,
    pub defined: HashSet<u64>,
    pub loaded: HashSet<u64>,
    pub unloaded: Vec<(String, Range<usize>)>,
    pub outside: u64,
}

pub struct Function {
    pub name: String,
    pub is_test: bool,
    pub in_tests: bool,
    pub off: Option<Off>,
    pub conditions: Vec<Condition>,
    pub empty: bool,
    pub start: usize,
    pub head: usize,
    pub body: u64,
    pub lines: Vec<u64>,
    pub checks: Vec<Check>,
    pub words: Vec<u64>,
    pub shape: u64,
    pub frame: u64,
    pub end: usize,
    content: Range<usize>,
    can_be_empty: bool,
}

#[derive(Clone)]
pub struct Off {
    pub range: Range<usize>,
    pub reasoned: bool,
    pub pending: bool,
    pub cut: bool,
}

#[derive(Clone)]
pub struct Condition {
    pub text: u64,
    pub range: Range<usize>,
    pub in_ci: bool,
}

pub struct Check {
    pub text: u64,
    pub range: Range<usize>,
    pub trivial: bool,
    pub idle: bool,
    pub exact: bool,
    pub form: Option<Form>,
}

impl Check {
    pub fn is_real(&self) -> bool {
        !self.trivial && !self.idle
    }
}

impl Function {
    pub fn real_checks(&self) -> usize {
        self.checks.iter().filter(|check| check.is_real()).count()
    }
}

struct Swallowed {
    mark: usize,
    range: Range<usize>,
    protected: Range<usize>,
    broad: bool,
    emptied: bool,
    chain: usize,
}

struct Reader<'a> {
    source: &'a Source<'a>,
    language: Language,
    test_file: bool,
    analysis: Analysis,
    regions: Vec<Range<usize>>,
    swallowed: Vec<Swallowed>,
    inner: Vec<(usize, Condition)>,
}

pub fn analyse(source: &Source, language: Language, test_file: bool) -> Analysis {
    let mut reader = Reader {
        source,
        language,
        test_file,
        analysis: Analysis::default(),
        regions: Vec::new(),
        swallowed: Vec::new(),
        inner: Vec::new(),
    };
    match language {
        Language::Rust => reader.rust(),
        Language::Go => reader.go(),
        Language::Python => reader.python(),
        Language::TypeScript | Language::JavaScript => reader.javascript(),
    }
    reader.measure();
    reader.leaves();
    reader.look_outside();
    reader.inner_conditions();
    reader.errors();
    reader.silences();
    reader.analysis
}

impl Reader<'_> {
    fn function(&mut self, name: Range<usize>, start: usize, content: Range<usize>) -> Function {
        let name = &self.source.bytes[name];
        Function {
            name: shorten(name),
            is_test: false,
            in_tests: false,
            off: None,
            conditions: Vec::new(),
            empty: false,
            start,
            head: start,
            body: 0,
            lines: Vec::new(),
            checks: Vec::new(),
            words: Vec::new(),
            shape: 0,
            frame: 0,
            end: self.source.range(content.end.saturating_sub(1)).end,
            content,
            can_be_empty: true,
        }
    }

    fn mark(&mut self, fact: Fact, text: u64, at: usize, range: Range<usize>) {
        self.analysis.marks.push(Mark { fact, text, at, range, was: None });
    }

    fn line_end(&self, at: usize) -> usize {
        let rest = &self.source.bytes[at..];
        at + rest.iter().take(400).position(|byte| *byte == b'\n').unwrap_or(0)
    }

    fn in_region(&self, index: usize) -> bool {
        let after = self.regions.partition_point(|region| region.start <= index);
        after > 0 && self.regions[after - 1].contains(&index)
    }

    fn define(&mut self, index: usize) {
        if !self.test_file && !self.in_region(index) {
            self.analysis.defined.insert(digest(self.source.text(index)));
        }
    }

    fn rust(&mut self) {
        let source = self.source;
        let mut attributes: Vec<Range<usize>> = Vec::new();
        let mut at = 0;
        while at < source.len() {
            if source.is(at, b'#') {
                let inner = source.is(at + 1, b'!');
                let open = at + 1 + usize::from(inner);
                if source.is(open, b'[') {
                    let close = source.close(open);
                    if inner {
                        self.allow(open + 1..close, at, at);
                    } else {
                        attributes.push(open + 1..close);
                    }
                    at = close + 1;
                    continue;
                }
            }
            if !attributes.is_empty() {
                let modifier = [&b"pub"[..], b"async", b"unsafe", b"const", b"extern", b"default"];
                let scope = source.is(at, b'(') && source.is_word(at.wrapping_sub(1), "pub");
                let named = source.is_word(at, "const") && !is_modifier(source, at + 1);
                if scope {
                    at = source.close(at) + 1;
                    continue;
                }
                let is_modifier = source.word(at).is_some_and(|word| modifier.contains(&word));
                if (is_modifier && !named) || source.kind(at) == Some(Kind::Text) {
                    at += 1;
                    continue;
                }
            }
            let declares = source.word(at + 1).is_some();
            match source.word(at) {
                Some(b"fn") if declares => self.rust_function(at, &attributes),
                Some(b"mod") if declares => {
                    let for_tests = attributes.iter().any(|attribute| {
                        source.follows(attribute.start, "cfg ( test")
                            || source.follows(attribute.start, "cfg ( all ( test")
                    });
                    if for_tests && source.is(at + 2, b'{') && !self.in_region(at) {
                        self.regions.push(at..source.close(at + 2));
                    }
                    self.define(at + 1);
                }
                Some(b"struct" | b"enum" | b"trait" | b"const" | b"static" | b"type")
                    if declares =>
                {
                    self.define(at + 1);
                }
                _ => {}
            }
            for attribute in std::mem::take(&mut attributes) {
                self.allow(attribute.clone(), attribute.start.saturating_sub(2), at);
            }
            at += 1;
        }
    }

    fn rust_function(&mut self, at: usize, attributes: &[Range<usize>]) {
        let source = self.source;
        let mut open = at + 2;
        loop {
            match source.kind(open) {
                Some(Kind::Sign(b'(' | b'[')) => open = source.close(open) + 1,
                Some(Kind::Sign(b'{')) => break,
                Some(Kind::Word)
                    if source.is_word(open, "fn") && source.word(open + 1).is_some() =>
                {
                    return;
                }
                Some(Kind::Sign(b';' | b'}')) | None => return,
                _ => open += 1,
            }
        }
        let first = attributes.first().map_or(at, |attribute| attribute.start.saturating_sub(2));
        let content = open + 1..source.close(open);
        let mut function = self.function(source.range(at + 1), source.range(first).start, content);
        function.head = source.range(at + 1).end;
        for attribute in attributes {
            let mut last = attribute.start;
            while source.follows(last + 1, ": :") && source.word(last + 3).is_some() {
                last += 3;
            }
            let start = attribute.start;
            function.is_test |= matches!(
                source.text(last),
                b"test" | b"rstest" | b"test_case" | b"wasm_bindgen_test" | b"quickcheck"
            );
            let never = ["cfg ( any ( )", "cfg ( FALSE )", "cfg ( false )", "cfg_attr ( all ( )"];
            if source.is_word(start, "ignore") || never.iter().any(|way| source.follows(start, way))
            {
                let range = source.range(start.saturating_sub(2)).start..function.head;
                let reasoned = source.is(start + 1, b'=') || self.has_reason(range.start);
                function.off = Some(Off { range, reasoned, pending: false, cut: false });
            }
            if source.is_word(start, "cfg_attr") {
                let ignored = (start..attribute.end.min(start + NEAR))
                    .find(|at| source.is(*at, b',') && source.is_word(at + 1, "ignore"));
                if let Some(comma) = ignored.filter(|_| function.off.is_none()) {
                    let range = source.range(start.saturating_sub(2)).start..function.head;
                    function.conditions.push(self.condition(start + 2..comma, range));
                }
            }
            if source.is_word(start, "should_panic") {
                let range = source.range(start).start..source.range(attribute.end).start;
                function.checks.push(Check {
                    text: self.hash(attribute.clone()),
                    range,
                    trivial: false,
                    idle: false,
                    exact: false,
                    form: None,
                });
            }
        }
        if !function.is_test {
            self.define(at + 1);
        }
        self.analysis.functions.push(function);
    }

    fn go(&mut self) {
        let source = self.source;
        for at in 0..source.len() {
            match source.word(at) {
                Some(b"func") if self.is_top_level(at) => self.go_function(at),
                Some(b"type" | b"var" | b"const")
                    if source.word(at + 1).is_some() && self.is_top_level(at) =>
                {
                    self.define(at + 1);
                }
                Some(b"if") => self.go_condition(at),
                _ => {}
            }
        }
    }

    fn go_function(&mut self, at: usize) {
        let source = self.source;
        let method = source.is(at + 1, b'(');
        let name = if method { source.close(at + 1) + 1 } else { at + 1 };
        let Some(word) = source.word(name) else { return };
        let mut open = name + 1;
        if source.is(open, b'[') {
            open = source.close(open) + 1;
        }
        let parameters = open;
        loop {
            match source.kind(open) {
                Some(Kind::Sign(b'(' | b'[')) => open = source.close(open) + 1,
                Some(Kind::Sign(b'{')) => {
                    let of_type = matches!(source.text(open - 1), b"interface" | b"struct")
                        && open > name + 1;
                    if !of_type {
                        break;
                    }
                    open = source.close(open) + 1;
                }
                None => return,
                _ if self.is_top_level(open) => return,
                _ => open += 1,
            }
        }
        let content = open + 1..source.close(open);
        let start = source.range(at).start;
        let mut function = self.function(source.range(name), start, content);
        function.head = source.range(name).end;
        let named = |start: &str| {
            let rest = word.strip_prefix(start.as_bytes());
            rest.is_some_and(|rest| !rest.first().is_some_and(u8::is_ascii_lowercase))
        };
        let takes = |kind: &str| source.follows(parameters + 2, kind);
        function.is_test = self.test_file
            && match method {
                true => named("Test") && source.is(parameters + 1, b')'),
                false => {
                    (named("Test") && takes("* testing . T"))
                        || (named("Fuzz") && takes("* testing . F"))
                }
            };
        if !function.is_test {
            self.define(name);
        }
        self.analysis.functions.push(function);
    }

    fn go_block(&self, at: usize) -> Option<usize> {
        let source = self.source;
        let mut open = at + 1;
        while open < at + NEAR {
            match source.kind(open)? {
                Kind::Sign(b'{') => return Some(open),
                Kind::Sign(b'(' | b'[') => open = source.close(open) + 1,
                Kind::Sign(b'}') => return None,
                _ => open += 1,
            }
        }
        None
    }

    fn go_condition(&mut self, at: usize) {
        let source = self.source;
        let Some(open) = self.go_block(at) else { return };
        let close = source.close(open);
        let is_error = self.preceded(open, "! = nil")
            && source
                .word(open.wrapping_sub(4))
                .is_some_and(|word| word.to_ascii_lowercase().ends_with(b"err"));
        if close == open + 1 && is_error && !source.is_word(close + 1, "else") {
            let start = source.range(at).start;
            self.swallow(at, start..source.range(close).end, start..start, [true, false]);
        }
        if !self.test_file {
            return;
        }
        let skip = (open + 1..close.min(open + SMALL)).find(|at| self.go_skips(*at));
        if let Some(skip) = skip {
            let range = source.range(at).start..source.range(source.close(skip + 1)).end;
            self.inner.push((skip, self.condition(at + 1..open, range)));
        }
    }

    fn preceded(&self, at: usize, pattern: &str) -> bool {
        let first = at.checked_sub(pattern.split(' ').count());
        first.is_some_and(|first| self.source.follows(first, pattern))
    }

    fn go_calls(&self, at: usize, names: &[&str]) -> bool {
        let source = self.source;
        let near = |word: &[u8]| word.len() <= 2 || matches!(word, b"suite" | b"tst");
        source.is(at + 1, b'(')
            && source.word(at).is_some_and(|word| names.iter().any(|name| word == name.as_bytes()))
            && source.is(at.wrapping_sub(1), b'.')
            && (source.word(at.wrapping_sub(2)).is_some_and(near) || self.preceded(at, "T ( ) ."))
    }

    fn go_skips(&self, at: usize) -> bool {
        self.go_calls(at, &["Skip", "Skipf", "SkipNow"])
    }

    fn go_fails(&self, at: usize) -> bool {
        let ways = ["Error", "Errorf", "Fatal", "Fatalf", "Fail", "FailNow", "Failf", "FailNowf"];
        self.go_calls(at, &ways)
    }

    fn go_check(&self, at: usize) -> Option<usize> {
        let source = self.source;
        let word = source.text(at);
        if word == b"if" {
            let open = self.go_block(at)?;
            let close = source.close(open);
            let small = close - open <= SMALL && !source.is_word(close + 1, "else");
            return (small && (open + 1..close).any(|at| self.go_fails(at))).then_some(close + 1);
        }
        if source.is(at.wrapping_sub(1), b'.') {
            let known = [
                "Contains",
                "ElementsMatch",
                "Empty",
                "Equal",
                "EqualError",
                "EqualValues",
                "ErrorAs",
                "ErrorContains",
                "ErrorIs",
                "False",
                "Greater",
                "GreaterOrEqual",
                "InDelta",
                "JSONEq",
                "Len",
                "Less",
                "LessOrEqual",
                "Nil",
                "NoError",
                "NotContains",
                "NotEmpty",
                "NotEqual",
                "NotNil",
                "NotPanics",
                "NotZero",
                "Panics",
                "Regexp",
                "Subset",
                "True",
                "WithinDuration",
                "Zero",
            ];
            let of_suite = self.preceded(at, "Require ( ) .")
                || self.preceded(at, "Assert ( ) .")
                || matches!(source.text(at.wrapping_sub(2)), b"s" | b"suite" | b"ts" | b"is");
            let named = known.iter().any(|name| word == name.as_bytes());
            let found = self.go_fails(at) || (of_suite && named);
            return self.call_end(at, found && source.is(at + 1, b'('));
        }
        if matches!(word, b"assert" | b"require") && source.is(at + 1, b'.') {
            let checks = source.is(at + 3, b'(') && !source.is_word(at + 2, "New");
            return self.call_end(at + 2, checks);
        }
        let chained = matches!(word, b"Expect" | b"Eventually" | b"Consistently");
        if chained && source.is(at + 1, b'(') {
            let mut end = source.close(at + 1) + 1;
            while source.is(end, b'.') && source.word(end + 1).is_some() && source.is(end + 2, b'(')
            {
                end = source.close(end + 2) + 1;
            }
            return (end <= source.len()).then_some(end);
        }
        let ways = ["assert", "check", "verify", "expect", "require"];
        let helper = ways.iter().any(|way| {
            word.len() >= way.len() && word[..way.len()].eq_ignore_ascii_case(way.as_bytes())
        });
        self.call_end(at, helper && source.is(at + 1, b'('))
    }

    fn leaves(&mut self) {
        let mut functions = std::mem::take(&mut self.analysis.functions);
        for function in &mut functions {
            let checked = function.checks.iter().any(Check::is_real);
            if !function.is_test || function.off.is_some() || !checked {
                continue;
            }
            let Some((at, past, cut)) = self.leave(function.content.clone()) else { continue };
            let (from, past) = (self.source.range(at).start, self.source.range(past).start);
            let mut left = 0;
            for check in function.checks.iter_mut().filter(|check| check.is_real()) {
                if check.range.start >= past {
                    check.idle = true;
                    left += 1;
                }
            }
            if left > 0 && !function.checks.iter().any(Check::is_real) {
                let end = self.line_end(from).max(from);
                let text = !cut && (at..at + 8).any(|at| self.source.kind(at) == Some(Kind::Text));
                let reasoned = text || self.has_reason(from);
                function.off =
                    Some(Off { range: function.start..end, reasoned, pending: false, cut });
            }
        }
        self.analysis.functions = functions;
    }

    fn leave(&self, content: Range<usize>) -> Option<(usize, usize, bool)> {
        let source = self.source;
        if self.language == Language::Python {
            let Some(Kind::Line(body)) = source.kind(content.start) else { return None };
            let line = |at: &usize| matches!(source.kind(*at), Some(Kind::Line(_)));
            let own = |at: &usize| matches!(source.kind(*at), Some(Kind::Line(in_)) if in_ <= body);
            for start in content.clone().filter(own) {
                let mut at = start + 1;
                if source.follows(at, "if True :") || source.follows(at, "if 1 :") {
                    at += 3 + usize::from(line(&(at + 3)));
                }
                let cut = source.is_word(at, "return") || source.follows(at, "os . _exit ( 0 )");
                let ways = [
                    "pytest . skip (",
                    "self . skipTest (",
                    "raise unittest . SkipTest",
                    "raise SkipTest",
                ];
                if cut || ways.iter().any(|way| source.follows(at, way)) {
                    let past = (at..content.end).find(own).unwrap_or(content.end);
                    return Some((at, past, cut));
                }
            }
            return None;
        }
        let breaks = |at: usize| {
            let (before, after) = (source.range(at - 1).end, source.range(at).start);
            self.language != Language::Rust && source.bytes[before..after].contains(&b'\n')
        };
        let mut at = content.start;
        while at < content.end {
            let starts = at == content.start
                || source.is(at - 1, b';')
                || (source.is(at - 1, b'}') && self.language != Language::JavaScript)
                || (breaks(at) && !self.goes_on(at - 1));
            if starts && let Some((past, cut)) = self.leaving(at, content.end, &breaks) {
                let hoisted =
                    |at: usize| source.is_word(at, "function") && source.word(at + 1).is_some();
                return (!(past..content.end.min(past + FAR)).any(hoisted))
                    .then_some((at, past, cut));
            }
            at = self.next(at);
        }
        None
    }

    fn next(&self, at: usize) -> usize {
        match self.source.kind(at) {
            Some(Kind::Sign(b'(' | b'[' | b'{')) => self.source.close(at) + 1,
            _ => at + 1,
        }
    }

    fn goes_on(&self, last: usize) -> bool {
        let source = self.source;
        match source.kind(last) {
            Some(Kind::Sign(b')')) => source.open(last).is_some_and(|open| {
                matches!(source.text(open.wrapping_sub(1)), b"if" | b"while" | b"for")
            }),
            Some(Kind::Sign(sign)) => !matches!(sign, b']' | b'}' | b';'),
            _ => source.is_word(last, "else"),
        }
    }

    fn leaving(
        &self,
        at: usize,
        end: usize,
        breaks: &dyn Fn(usize) -> bool,
    ) -> Option<(usize, bool)> {
        let source = self.source;
        let always = [("if true {", 2), ("if ( true ) {", 4), ("if ( true ) return", 3)];
        for (way, last) in always {
            if source.follows(at, way) {
                let block = source.is(at + last, b'{');
                let returns = !block || source.is_word(at + last + 1, "return");
                let past = if block { source.close(at + last) + 1 } else { at + last + 2 };
                return returns.then_some((past.min(end), true));
            }
        }
        let exits = [
            "process . exit ( 0 )",
            "std : : process : : exit ( 0 )",
            "process : : exit ( 0 )",
            "os . Exit ( 0 )",
        ];
        if let Some(way) = exits.iter().find(|way| source.follows(at, way)) {
            return Some((at + way.split(' ').count(), true));
        }
        let ways = ["this . skip (", "t . skip (", "ctx . skip (", "context . skip ("];
        let skips = match self.language {
            Language::Go => [at + 2, at + 5].into_iter().find(|call| {
                self.go_skips(*call) && (*call == at + 2 || source.follows(at + 1, ". T ( ) ."))
            }),
            _ => ways.iter().any(|way| source.follows(at, way)).then_some(at + 2),
        };
        if let Some(call) = skips {
            return Some(((source.close(call + 1) + 1).min(end), false));
        }
        if !source.is_word(at, "return") {
            return None;
        }
        let mut past = at + 1;
        while past < end {
            if source.is(past, b';') {
                return Some((past + 1, true));
            }
            let joined = source.kind(past).is_some_and(
                |kind| matches!(kind, Kind::Sign(sign) if b".?:+-*/&|,=<>".contains(&sign)),
            );
            let last = past - 1;
            let open = last > at && self.goes_on(last);
            if breaks(past) && !joined && !open {
                return Some((past, true));
            }
            past = self.next(past);
        }
        Some((end, true))
    }

    fn look_outside(&mut self) {
        let source = self.source;
        let tests = self.analysis.functions.iter().filter(|function| function.is_test);
        let mut tests: Vec<_> = tests.map(|test| test.start..test.end).collect();
        tests.sort_unstable_by_key(|test| test.start);
        let (mut next, mut past, mut outside) = (0, 0, 0);
        for at in 0..source.len() {
            let start = source.range(at).start;
            while let Some(test) = tests.get(next).filter(|test| test.start <= start) {
                past = past.max(test.end);
                next += 1;
            }
            let counts = matches!(source.kind(at), Some(Kind::Word | Kind::Number | Kind::Text));
            if start >= past && counts {
                outside = digest((outside, source.text(at)));
            }
        }
        self.analysis.outside = outside;
    }

    fn inner_conditions(&mut self) {
        let source = self.source;
        if self.language == Language::Python {
            let ways = ["pytest . skip (", "self . skipTest (", "raise unittest . SkipTest"];
            for at in 0..source.len() {
                if source.word(at).is_some() && ways.iter().any(|way| source.follows(at, way)) {
                    let mut line = at;
                    while line > 0 && !matches!(source.kind(line), Some(Kind::Line(_))) {
                        line -= 1;
                    }
                    let mut first = line;
                    while first > 0
                        && line - first < NEAR
                        && (first == line || !matches!(source.kind(first), Some(Kind::Line(_))))
                    {
                        first -= 1;
                    }
                    if source.is_word(first + 1, "if") || source.is_word(line + 1, "if") {
                        let from = if source.is_word(line + 1, "if") { line } else { first };
                        let range = source.range(from + 1).start..source.range(at + 3).end;
                        self.inner.push((at, self.condition(from + 1..at, range)));
                    }
                }
            }
        }
        let inner = std::mem::take(&mut self.inner);
        if inner.is_empty() {
            return;
        }
        let mut tests: Vec<_> =
            self.analysis.functions.iter_mut().filter(|function| function.is_test).collect();
        tests.sort_by_key(|test| test.content.start);
        for (at, condition) in inner {
            let after = tests.partition_point(|test| test.content.start <= at);
            if let Some(test) = after.checked_sub(1).map(|index| &mut tests[index])
                && test.content.contains(&at)
                && test.off.is_none()
            {
                test.conditions.push(condition);
            }
        }
    }

    fn condition(&self, tokens: Range<usize>, range: Range<usize>) -> Condition {
        let near = tokens.start..tokens.end.min(tokens.start + NEAR);
        let is_ci = |at: usize| {
            let text = self.source.text(at).trim_ascii().to_ascii_lowercase();
            let text = text.trim_ascii_start();
            let inner = text.strip_prefix(b"\"").or(text.strip_prefix(b"'")).unwrap_or(text);
            let inner = inner.strip_suffix(b"\"").or(inner.strip_suffix(b"'")).unwrap_or(inner);
            let ways = [
                "ci",
                "github_actions",
                "isci",
                "is_ci",
                "in_ci",
                "on_ci",
                "running_in_ci",
                "in_github",
                "in_github_actions",
            ];
            ways.iter().any(|way| inner == way.as_bytes())
        };
        let unset = |at: usize| self.source.is(at + 1, b'=') && self.source.text(at + 2) == b"\"\"";
        let inverted = near.clone().any(|at| match self.source.text(at) {
            b"!" if self.language == Language::Go => !unset(at),
            b"=" if self.language == Language::Go => {
                !self.source.is(at.wrapping_sub(1), b'!') && unset(at)
            }
            word => matches!(word, b"not" | b"!" | b"None" | b"undefined" | b"null"),
        });
        let in_ci = !inverted && near.clone().any(is_ci);
        Condition { text: self.hash(near), range, in_ci }
    }

    fn allow(&mut self, attribute: Range<usize>, first: usize, item: usize) {
        let source = self.source;
        let direct = matches!(source.text(attribute.start), b"allow" | b"expect");
        let conditional = source.is_word(attribute.start, "cfg_attr")
            && (attribute.start..attribute.end.min(attribute.start + NEAR))
                .any(|at| source.is_word(at, "allow") && source.is(at + 1, b'('));
        if !(direct || conditional) {
            return;
        }
        let text = self.slice(attribute.clone());
        let has = |lint: &str| text.windows(lint.len()).any(|window| window == lint.as_bytes());
        let everything = has("warnings") || has("clippy::all") || has("(unused)");
        let fact = if has("unsafe_code") || has("clippy::suspicious") {
            Fact::SecuritySilenced(shorten(text))
        } else if first == item && everything {
            Fact::FileSilenced(shorten(text))
        } else {
            Fact::Silenced(shorten(text))
        };
        if matches!(fact, Fact::Silenced(_)) && (self.test_file || self.in_region(item)) {
            return;
        }
        let start = source.range(first).start;
        let end = self
            .line_end(source.range(item).end.min(source.bytes.len()))
            .max(source.range(attribute.end).end);
        self.mark(fact, self.hash(attribute), start, start..end);
    }

    fn python(&mut self) {
        let source = self.source;
        let lines: Vec<_> = (0..source.len())
            .filter(|at| matches!(source.kind(*at), Some(Kind::Line(_))))
            .collect();
        let mut blocks: Vec<Block> = Vec::new();
        let mut tries: BTreeMap<u32, usize> = BTreeMap::new();
        let mut decorators: Vec<Range<usize>> = Vec::new();
        for (number, line) in lines.iter().enumerate() {
            let Some(Kind::Line(indent)) = source.kind(*line) else { continue };
            let next = lines.get(number + 1).copied().unwrap_or(source.len());
            while let Some(block) = blocks.pop_if(|block| block.indent >= indent) {
                self.end_block(&block, *line);
            }
            if let Some(Block { function: Some(index), body, .. }) = blocks.last_mut() {
                let first = *body.get_or_insert(indent) == indent;
                if first && self.analysis.functions[*index].is_test {
                    self.skip_inside(*index, line + 1);
                }
            }
            tries.split_off(&(indent + 1));
            let first = line + 1;
            let keyword = first + usize::from(source.is_word(first, "async"));
            match source.word(keyword) {
                _ if source.is(first, b'@') => {
                    decorators.push(first..next);
                    continue;
                }
                Some(b"def") => {
                    let block = self.python_function(keyword, first, next, &decorators, &blocks);
                    blocks.push(Block { indent, ..block });
                }
                Some(b"class") => {
                    let cases = (keyword..next)
                        .any(|at| source.word(at).is_some_and(|word| word.ends_with(b"TestCase")));
                    let off = self.python_off(&decorators, keyword + 1);
                    if let Some(off) = off {
                        self.group_off(keyword + 1, off);
                    }
                    self.define(keyword + 1);
                    blocks.push(Block { indent, cases, function: None, body: None });
                }
                Some(b"try") => {
                    tries.insert(indent, source.range(first).start);
                }
                Some(b"except") => {
                    self.python_except(first, next, &lines[number..], tries.get(&indent))
                }
                Some(b"pytestmark") if source.is(first + 1, b'=') => {
                    let slot = first + 2..next;
                    if let Some(off) = self.python_off(std::slice::from_ref(&slot), first) {
                        self.group_off(first, off);
                    }
                }
                Some(_) if indent == 0 && source.is(first + 1, b'=') => self.define(first),
                _ => {}
            }
            decorators.clear();
        }
        for block in &blocks {
            self.end_block(block, source.len());
        }
        self.analysis.functions.retain(|function| !function.content.is_empty());
    }

    fn end_block(&mut self, block: &Block, end: usize) {
        if let Some(function) = block.function.map(|index| &mut self.analysis.functions[index]) {
            function.content.end = end.max(function.content.start);
            function.end = self.source.range(end.saturating_sub(1)).end;
        }
    }

    fn python_function(
        &mut self,
        def: usize,
        first: usize,
        next: usize,
        decorators: &[Range<usize>],
        blocks: &[Block],
    ) -> Block {
        let source = self.source;
        let mut colon = def + 2;
        while colon < next && !source.is(colon, b':') {
            colon = if source.is(colon, b'(') || source.is(colon, b'[') {
                source.close(colon) + 1
            } else {
                colon + 1
            };
        }
        let start = decorators.first().map_or(first, |decorator| decorator.start);
        let content = (colon + 1).min(source.len())..source.len();
        let mut function = self.function(source.range(def + 1), source.range(start).start, content);
        function.head = source.range(def + 1).end;
        let cases = blocks.last().is_some_and(|block| block.cases);
        let nested = blocks.iter().any(|block| block.function.is_some());
        function.is_test =
            source.text(def + 1).starts_with(b"test") && (self.test_file || cases) && !nested;
        if function.is_test {
            function.off = self.python_off(decorators, def + 1);
            if function.off.is_none() {
                function.conditions = self.python_conditions(decorators, def + 1);
            }
        } else {
            self.define(def + 1);
        }
        self.analysis.functions.push(function);
        let index = self.analysis.functions.len() - 1;
        Block { indent: 0, cases: false, function: Some(index), body: None }
    }

    fn python_off(&self, places: &[Range<usize>], name: usize) -> Option<Off> {
        let source = self.source;
        places.iter().find_map(|place| {
            for at in place.clone().take(NEAR) {
                let arguments = source.is(at + 1, b'(');
                let first = at + 2;
                let always = arguments
                    && (source.is_word(first, "True")
                        || source.kind(first) == Some(Kind::Number) && source.is(first + 1, b','));
                let of_tests = source.is(at.wrapping_sub(1), b'.') || at == place.start + 1;
                let named = first < source.len() && source.is(first + 1, b'=');
                let off = match source.word(at) {
                    Some(b"skip") => of_tests,
                    Some(b"skipif" | b"skipIf") => always,
                    Some(b"xfail" | b"expectedFailure") => {
                        !arguments || always || named || source.is(first, b')')
                    }
                    _ => false,
                };
                if off {
                    let range = source.range(place.start).start..source.range(name).end;
                    let text =
                        (at..place.end).take(NEAR).any(|at| source.kind(at) == Some(Kind::Text));
                    let reasoned = text || self.has_reason(range.start);
                    let range = range.start.min(range.end)..range.end.max(source.range(at).end);
                    return Some(Off { range, reasoned, pending: false, cut: false });
                }
            }
            None
        })
    }

    fn python_conditions(&self, places: &[Range<usize>], name: usize) -> Vec<Condition> {
        let source = self.source;
        let found = places.iter().filter_map(|place| {
            let at = (place.clone().take(NEAR)).find(|at| source.is(at + 1, b'('))?;
            let inside = at + 2..source.close(at + 1);
            let conditional = match source.word(at)? {
                b"skipif" | b"skipIf" | b"skipUnless" => true,
                b"xfail" => inside.start < inside.end && !source.is(inside.start + 1, b'='),
                b"flaky" => source.follows(inside.start, "condition = True"),
                _ => false,
            };
            let range = source.range(place.start).start..source.range(name).end;
            let mut condition = self.condition(inside, range);
            condition.in_ci &= !source.is_word(at, "skipUnless");
            conditional.then_some(condition)
        });
        found.collect()
    }

    fn skip_inside(&mut self, index: usize, first: usize) {
        let source = self.source;
        let ways =
            ["pytest . skip (", "self . skipTest (", "raise unittest . SkipTest", "raise SkipTest"];
        let function = &self.analysis.functions[index];
        if function.off.is_none() && ways.iter().any(|way| source.follows(first, way)) {
            let end = self.line_end(source.range(first).end);
            let reasoned = (first..first + 6).any(|at| source.kind(at) == Some(Kind::Text));
            let off = Off { range: function.start..end, reasoned, pending: false, cut: false };
            self.analysis.functions[index].off = Some(off);
        }
    }

    fn group_off(&mut self, name: usize, off: Off) {
        let title = shorten(self.source.text(name));
        let text = digest((self.source.text(name), "off"));
        let fact = Fact::GroupOff { name: title, reasoned: off.reasoned };
        self.mark(fact, text, off.range.start, off.range);
    }

    fn python_except(
        &mut self,
        except: usize,
        next: usize,
        lines: &[usize],
        start: Option<&usize>,
    ) {
        let source = self.source;
        let mut colon = except + 1;
        while colon < next && !source.is(colon, b':') {
            colon += 1;
        }
        let mut body = colon + 1;
        let mut end = next;
        if body == next && body < source.len() {
            body += 1;
            end = lines.get(2).copied().unwrap_or(source.len());
        }
        let Some(Kind::Line(indent)) = source.kind(lines[0]) else { return };
        let alone = match source.kind(end) {
            Some(Kind::Line(after)) => after <= indent || end == next,
            _ => true,
        };
        let nothing = (body + 1 == end && source.is_word(body, "pass"))
            || (body + 3 == end && source.follows(body, ". . ."));
        let emptied = source.is_word(body, "return") && self.is_nothing(body + 1..end);
        if !(alone && (nothing || emptied)) {
            return;
        }
        let words: Vec<_> = (except + 1..colon).filter_map(|at| source.word(at)).collect();
        let broad = words.is_empty()
            || words.iter().any(|word| matches!(*word, b"Exception" | b"BaseException"));
        let mark = source.range(except).start;
        let protected = start.copied().unwrap_or(mark)..mark;
        self.swallow(except, mark..source.range(end - 1).end, protected, [broad, emptied]);
    }

    fn swallow(
        &mut self,
        at: usize,
        range: Range<usize>,
        protected: Range<usize>,
        [broad, emptied]: [bool; 2],
    ) {
        let chain = self.chain_start(at);
        self.swallowed.push(Swallowed { mark: at, range, protected, broad, emptied, chain });
    }

    fn is_nothing(&self, value: Range<usize>) -> bool {
        const EMPTY: [&str; 21] = [
            "",
            "None",
            "null",
            "undefined",
            "[ ]",
            "{ }",
            "( )",
            "''",
            "\"\"",
            "set ( )",
            "dict ( )",
            "list ( )",
            "tuple ( )",
            "( { } )",
            "( [ ] )",
            "void 0",
            "vec ! [ ]",
            "Vec : : new ( )",
            "String : : new ( )",
            "Default : : default ( )",
            "HashMap : : new ( )",
        ];
        let end = value.end - usize::from(!value.is_empty() && self.source.is(value.end - 1, b';'));
        let words = value.start..end;
        words.len() <= 7
            && EMPTY.contains(
                &&String::from_utf8_lossy(
                    &words.map(|at| self.source.text(at)).collect::<Vec<_>>().join(&b' '),
                )[..],
            )
    }

    fn chain_start(&self, at: usize) -> usize {
        let mut first = at;
        while let Some(before) = first.checked_sub(1).filter(|_| at - first < NEAR) {
            first = match self.source.open(before) {
                Some(open) if open < before => open,
                Some(_) => break,
                None if self.source.is(before, b'.') || self.source.word(before).is_some() => {
                    before
                }
                None => break,
            };
        }
        self.source.range(first).start
    }

    fn javascript(&mut self) {
        let source = self.source;
        for at in 0..source.len() {
            let Some(word) = source.word(at) else { continue };
            let member = at > 0 && source.is(at - 1, b'.');
            match word {
                b"it" | b"test" | b"specify" | b"xit" | b"xtest" | b"xspecify" | b"fit"
                | b"describe" | b"suite" | b"context" | b"xdescribe" | b"fdescribe"
                | b"xcontext"
                    if !member =>
                {
                    self.javascript_test(at);
                }
                b"function" | b"class" | b"const" | b"let" | b"interface" | b"type" | b"enum"
                    if source.word(at + 1).is_some() && self.is_top_level(at) =>
                {
                    self.define(at + 1);
                }
                b"catch" => self.javascript_catch(at, member),
                b"import" if self.test_file && source.kind(at + 1) == Some(Kind::Text) => {
                    self.analysis.loaded.insert(digest(shorten(source.text(at + 1))));
                }
                word if self.test_file
                    && !member
                    && source.is(at + 1, b'(')
                    && source.kind(at + 2) == Some(Kind::Text)
                    && word.windows(4).any(|part| part.eq_ignore_ascii_case(b"test")) =>
                {
                    self.javascript_test(at);
                }
                _ => {}
            }
        }
    }

    fn is_top_level(&self, at: usize) -> bool {
        let start = self.source.range(at).start;
        let first = start.checked_sub(1).is_none_or(|before| self.source.bytes[before] == b'\n');
        first || self.source.is_word(at.wrapping_sub(1), "export")
    }

    fn javascript_test(&mut self, at: usize) {
        let source = self.source;
        let base = source.text(at);
        let mut group = matches!(
            base,
            b"describe" | b"suite" | b"context" | b"xdescribe" | b"fdescribe" | b"xcontext"
        );
        let mut off = matches!(base, b"xit" | b"xtest" | b"xspecify" | b"xdescribe" | b"xcontext");
        let mut only = matches!(base, b"fit" | b"fdescribe");
        let mut pending = false;
        let mut explained = false;
        let mut conditions: Vec<Range<usize>> = Vec::new();
        let mut open = at + 1;
        while source.is(open, b'.') {
            let Some(word) = source.word(open + 1) else { return };
            open += 2;
            match word {
                b"skip" => off = true,
                b"only" => only = true,
                b"todo" => pending = true,
                b"concurrent" | b"serial" | b"sequential" | b"failing" | b"fails" | b"parallel"
                | b"effect" | b"live" | b"scoped" => {}
                b"describe" => group = true,
                b"each" | b"for" | b"skipIf" | b"runIf" | b"if" => {
                    let fixed = (word == b"skipIf" && source.is_word(open + 1, "true"))
                        || (word == b"runIf" && source.is_word(open + 1, "false"));
                    off |= fixed && source.is(open + 2, b')');
                    if source.is(open, b'(') {
                        let close = source.close(open);
                        if !fixed && matches!(word, b"skipIf" | b"runIf" | b"if") {
                            conditions.push(open + 1..close);
                        }
                        open = close + 1;
                    }
                    while source.kind(open) == Some(Kind::Text) || source.is(open, b'{') {
                        open =
                            if source.is(open, b'{') { source.close(open) + 1 } else { open + 1 };
                    }
                }
                _ => {
                    let marked = source.is(open, b'.')
                        && (source.is_word(open + 1, "skip") || source.is_word(open + 1, "only"));
                    if !(self.test_file && marked) {
                        return;
                    }
                }
            }
        }
        if !source.is(open, b'(') {
            return;
        }
        let close = source.close(open);
        let title = open + 1;
        let start = source.range(at).start;
        let end = source.range(close).end;
        if off && !group && (title == close || source.is_word(title, "true")) {
            let name = shorten(self.slice(at..title + 1));
            let line = self.line_end(end);
            let reasoned = title != close || self.has_reason(start);
            self.mark(Fact::GroupOff { name, reasoned }, digest("inline"), start, start..line);
            return;
        }
        let conditional = off
            && !group
            && source.kind(title) != Some(Kind::Text)
            && self.arguments(title..close).is_none_or(|(_, callback)| callback.is_none());
        if conditional {
            let first = (title..close).find(|at| source.is(*at, b',')).unwrap_or(close);
            self.inner.push((at, self.condition(title..first, start..end)));
            return;
        }
        let usual = matches!(base, b"it" | b"test" | b"specify" | b"fit") || off || group;
        let found = self.arguments(title..close);
        let Some((comma, callback)) = found.filter(|(_, callback)| usual || callback.is_some())
        else {
            if pending && source.kind(title) == Some(Kind::Text) {
                let range = source.range(title).start..source.range(close).start;
                let mut test = self.function(range, start, close..close);
                test.is_test = true;
                test.can_be_empty = false;
                test.head = end;
                test.off = Some(Off { range: start..end, reasoned: true, pending, cut: false });
                self.analysis.functions.push(test);
            }
            return;
        };
        let literal = source.kind(title) == Some(Kind::Text);
        if !literal && !(self.test_file && callback.is_some()) {
            return;
        }
        let head = source.range(comma).start;
        let name = source.range(title).start..head;
        if source.is(comma + 1, b'{') && source.is(source.close(comma + 1) + 1, b',') {
            let options = comma + 2..source.close(comma + 1);
            for (key, value) in self.options(options) {
                let on = source.is_word(value.start, "true") && value.len() == 1;
                let text = value.len() == 1 && source.kind(value.start) == Some(Kind::Text);
                let never = matches!(source.text(value.start), b"false" | b"undefined" | b"null")
                    && value.len() == 1;
                match key {
                    b"skip" if on || text => {
                        off = true;
                        explained |= text;
                    }
                    b"skip" if !never => conditions.push(value),
                    b"todo" if on || text => pending = true,
                    b"only" if on => only = true,
                    _ => {}
                }
            }
        }
        let reasoned = explained || self.has_reason(start);
        let named = Off { range: start..head, reasoned, pending, cut: false };
        if only {
            let text = digest(("only", &source.bytes[name.clone()]));
            self.mark(Fact::Only(shorten(&source.bytes[name.clone()])), text, start, start..head);
        }
        if group {
            if off {
                let text = digest(("off", &source.bytes[name.clone()]));
                let fact =
                    Fact::GroupOff { name: shorten(&source.bytes[name]), reasoned: named.reasoned };
                self.mark(fact, text, start, named.range);
            }
            return;
        }
        let content = callback.clone().unwrap_or(comma + 1..close);
        let mut test = self.function(name, start, content);
        test.is_test = true;
        test.can_be_empty = callback.is_some();
        test.head = head;
        test.end = end;
        if !(off || pending) {
            let of = |tokens: Range<usize>| self.condition(tokens, start..head);
            test.conditions = conditions.into_iter().map(of).collect();
        }
        test.off = (off || pending).then_some(named);
        self.analysis.functions.push(test);
    }

    fn options(&self, inside: Range<usize>) -> Vec<(&[u8], Range<usize>)> {
        let source = self.source;
        let mut found = Vec::new();
        let mut at = inside.start;
        while at < inside.end {
            let start = at;
            while at < inside.end && !source.is(at, b',') {
                let opens = matches!(source.kind(at), Some(Kind::Sign(b'(' | b'[' | b'{')));
                at = if opens { source.close(at) + 1 } else { at + 1 };
            }
            let end = at.min(inside.end);
            if source.is(start + 1, b':') && start + 2 < end {
                found.push((source.text(start), start + 2..end));
            }
            at += 1;
        }
        found
    }

    fn arguments(&self, inside: Range<usize>) -> Option<(usize, Option<Range<usize>>)> {
        let source = self.source;
        let (mut comma, mut at) = (None, inside.start);
        while at < inside.end {
            let arrow = source.is(at, b'=') && source.is(at + 1, b'>');
            match source.kind(at) {
                Some(Kind::Sign(b',')) if comma.is_none() => comma = Some(at),
                _ if arrow && comma.is_none() => return None,
                _ if arrow => {
                    let body = at + 2;
                    let block = source.is(body, b'{');
                    let content =
                        if block { body + 1..source.close(body) } else { body..inside.end };
                    return comma.map(|comma| (comma, Some(content)));
                }
                Some(Kind::Word) if comma.is_some() && source.is_word(at, "function") => {
                    let mut body = at + 1;
                    while body < inside.end && !source.is(body, b'{') {
                        body =
                            if source.is(body, b'(') { source.close(body) + 1 } else { body + 1 };
                    }
                    let content = body + 1..source.close(body);
                    return comma.filter(|_| body < inside.end).map(|comma| (comma, Some(content)));
                }
                Some(Kind::Sign(b'(' | b'[' | b'{')) => at = source.close(at),
                _ => {}
            }
            at += 1;
        }
        comma.map(|comma| (comma, None))
    }

    fn javascript_catch(&mut self, at: usize, member: bool) {
        let source = self.source;
        if member {
            let open = at + 1;
            let close = source.close(open);
            if !source.is(open, b'(') || close > open + 12 || self.cleans_up(at - 1) {
                return;
            }
            let inside: Vec<u8> = self
                .slice(open + 1..close)
                .iter()
                .copied()
                .filter(|b| !b.is_ascii_whitespace())
                .collect();
            let body =
                inside.windows(2).position(|pair| pair == b"=>").map(|arrow| &inside[arrow + 2..]);
            let nothing = [&b"{}"[..], b"undefined", b"null", b"void0"];
            let ignored = body.is_some_and(|body| nothing.contains(&body))
                || matches!(&inside[..], b"noop" | b"_.noop" | b"function(){}");
            let empty = [&b"[]"[..], b"({})", b"([])", b"''", b"\"\""];
            let emptied = body.is_some_and(|body| empty.contains(&body));
            let call = at.checked_sub(2).and_then(|end| source.open(end)).unwrap_or(0);
            let reads = call > 0 && matches!(source.text(call - 1), b"json" | b"text");
            if emptied && reads {
                return;
            }
            if (ignored || emptied) && close < source.len() {
                let start = source.range(at).start;
                self.swallow(at, start..source.range(close).end, start..start, [true, emptied]);
            }
            return;
        }
        let open = if source.is(at + 1, b'(') { source.close(at + 1) + 1 } else { at + 1 };
        let close = source.close(open);
        let emptied = source.is_word(open + 1, "return") && close < source.len();
        let emptied = emptied && self.is_nothing(open + 2..close);
        if source.is(open, b'{') && (close == open + 1 || emptied) {
            let start = source.range(at).start;
            let block = at.checked_sub(1).and_then(|end| source.open(end));
            if emptied && block.is_some_and(|open| self.only_reads(open..at)) {
                return;
            }
            let protected = block.map_or(start, |open| source.range(open).start)..start;
            self.swallow(at, start..source.range(close).end, protected, [true, emptied]);
        }
    }

    fn only_reads(&self, block: Range<usize>) -> bool {
        let source = self.source;
        let reads = |at: usize| {
            source.is(at + 1, b'(')
                && matches!(
                    source.text(at),
                    b"parse"
                        | b"URL"
                        | b"RegExp"
                        | b"BigInt"
                        | b"atob"
                        | b"decodeURI"
                        | b"decodeURIComponent"
                        | b"resolve"
                )
        };
        block.len() <= SMALL
            && block.clone().any(reads)
            && !block.clone().any(|at| source.is_word(at, "await"))
    }

    fn cleans_up(&self, dot: usize) -> bool {
        let call = dot.checked_sub(1).and_then(|end| self.source.open(end));
        let name = call.and_then(|open| open.checked_sub(1)).and_then(|at| self.source.word(at));
        name.is_some_and(|name| {
            let ways =
                ["cancel", "close", "destroy", "abort", "dispose", "disconnect", "unlink", "kill"];
            ways.iter().any(|way| name == way.as_bytes()) || name == b"rm"
        })
    }

    fn rust_errors(&mut self) {
        let source = self.source;
        for at in 0..source.len() {
            if !source.is_word(at, "Err") || !source.is(at + 1, b'(') || !source.is(at + 3, b')') {
                continue;
            }
            if !source.word(at + 2).is_some_and(|word| word.starts_with(b"_")) {
                continue;
            }
            let after = at + 4;
            let block = if source.follows(after, "= >") {
                after + 2
            } else if source.is(after, b'=') && source.is_word(at.wrapping_sub(1), "let") {
                let mut open = after + 1;
                let limit = after + NEAR;
                while open < limit && !source.is(open, b'{') && !source.is(open, b';') {
                    open = if source.is(open, b'(') { source.close(open) + 1 } else { open + 1 };
                }
                open
            } else {
                continue;
            };
            let ends = |at: &usize| source.is(*at, b',') || source.is(*at, b'}');
            let end = (block..block + 8).find(ends).unwrap_or(block);
            let value = block + usize::from(source.is_word(block, "return"));
            if source.follows(after, "= >")
                && value < end
                && !source.is(value, b'(')
                && self.is_nothing(value..end)
            {
                let start = source.range(at).start;
                self.swallow(at, start..source.range(end - 1).end, start..start, [true, true]);
                continue;
            }
            let empty = (source.is(block, b'{') || source.is(block, b'('))
                && source.close(block) == block + 1;
            if empty && !source.is_word(block + 2, "else") {
                let start = source.range(at).start;
                self.swallow(at, start..source.range(block + 1).end, start..start, [true, false]);
            }
        }
    }

    fn errors(&mut self) {
        if self.language == Language::Rust {
            self.rust_errors();
        }
        let mut tests: Vec<_> =
            self.analysis.functions.iter().filter(|function| function.is_test).collect();
        tests.sort_by_key(|test| test.start);
        let mut functions: Vec<_> = self.analysis.functions.iter().collect();
        functions.sort_by_key(|function| function.start);
        let mut marks = Vec::new();
        for Swallowed { mark, range, protected, broad, emptied, chain } in
            std::mem::take(&mut self.swallowed)
        {
            let after = tests.partition_point(|test| test.start <= range.start);
            let test = after.checked_sub(1).map(|index| tests[index]);
            let test = test.filter(|test| test.end >= range.end);
            let hides = test.is_some_and(|test| {
                let first =
                    test.checks.partition_point(|check| check.range.start < protected.start);
                test.checks.get(first).is_some_and(|check| check.range.end <= protected.end)
            });
            let in_tests = self.test_file || test.is_some() || self.in_region(mark);
            if !hides && (in_tests || !broad) {
                continue;
            }
            let above = self.previous_line(self.line_start(range.start));
            let comment = self.source.has_comment(above..self.line_end(range.end));
            if emptied && comment && !hides {
                continue;
            }
            let after = functions.partition_point(|function| function.start <= range.start);
            let mut around = functions[..after].iter().rev().take(NEAR);
            let around = around.find(|function| function.end >= range.end);
            let first = match self.language {
                Language::Rust | Language::Go => {
                    around.map_or(range.start, |function| function.start)
                }
                Language::Python => protected.start,
                _ => protected.start.min(chain),
            };
            let inside = first.min(range.start)..range.end;
            let fact = match hides {
                true => {
                    Fact::CheckNeverFails(test.map(|test| test.name.clone()).unwrap_or_default())
                }
                false => Fact::ErrorIgnored {
                    minor: emptied || comment || self.source.is(mark.wrapping_sub(1), b'.'),
                    emptied,
                    inside,
                },
            };
            let start = self.previous_line(range.start);
            let text = digest(self.slice(mark..mark + 4));
            marks.push(Mark { fact, text, at: range.start, range: start..range.end, was: None });
        }
        self.analysis.marks.extend(marks);
    }

    fn previous_line(&self, at: usize) -> usize {
        let start = at.saturating_sub(400);
        let before = &self.source.bytes[start..at];
        let Some(line) = before.iter().rposition(|byte| *byte == b'\n') else { return at };
        let previous = before[..line].trim_ascii_end();
        let from = previous.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
        let spaces = previous[from..].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
        start + from + spaces
    }

    fn silences(&mut self) {
        let source = self.source;
        for comment in &source.comments {
            let text = &source.bytes[comment.clone()];
            if let Some(path) = unloaded(text).filter(|_| self.test_file) {
                self.analysis.unloaded.push((path, comment.clone()));
            }
            let left_out = self.language == Language::Go
                && self.test_file
                && matches!(text, b"//go:build ignore" | b"// +build ignore");
            let fact = match left_out {
                true => Some(Fact::GroupOff { name: shorten(&text[2..]), reasoned: false }),
                false => silence(text, self.language),
            };
            let Some(fact) = fact else { continue };
            let line = source.bytes[..comment.start].iter().rev().take(400);
            let alone =
                line.take_while(|byte| **byte != b'\n').all(|byte| byte.is_ascii_whitespace());
            if self.test_file && matches!(fact, Fact::Silenced(_)) {
                continue;
            }
            let whole = matches!(fact, Fact::FileSilenced(_));
            let mut range = comment.clone();
            if alone && !whole {
                let next = source.tokens.partition_point(|token| token.end() <= comment.end);
                range.end = self.line_end(source.range(next).start).max(comment.end);
            } else if !alone {
                range.start = self.line_start(comment.start);
            }
            let hash = digest(text.trim_ascii());
            self.mark(fact, hash, comment.start, range);
        }
    }

    fn line_start(&self, at: usize) -> usize {
        let from = at.saturating_sub(400);
        let line = &self.source.bytes[from..at];
        let start = line.iter().rposition(|byte| *byte == b'\n').map_or(0, |at| at + 1);
        let spaces = line[start..].iter().take_while(|byte| byte.is_ascii_whitespace()).count();
        from + start + spaces
    }

    fn has_reason(&self, start: usize) -> bool {
        let line = self.line_start(start);
        let above = self.previous_line(line);
        self.source.has_comment(above..self.line_end(start))
    }

    fn slice(&self, tokens: Range<usize>) -> &[u8] {
        let start = self.source.range(tokens.start).start;
        let end = self.source.range(tokens.end.saturating_sub(1)).end;
        &self.source.bytes[start.min(end)..end]
    }

    fn hash(&self, tokens: Range<usize>) -> u64 {
        let texts = tokens.map(|at| self.source.text(at)).filter(|text| !text.is_empty());
        digest(texts.collect::<Vec<_>>())
    }

    fn measure(&mut self) {
        let source = self.source;
        let mut functions = std::mem::take(&mut self.analysis.functions);
        functions.sort_by_key(|function| function.content.start);
        let mut open: Vec<usize> = Vec::new();
        let mut next = 0;
        let mut regions = self.regions.iter().peekable();
        let mut state: Vec<Totals> = functions.iter().map(|_| Totals::default()).collect();
        let (mut line, mut end, mut skip) = (Vec::new(), 0, 0);
        let mut owner = None;
        for at in 0..=source.len() {
            let range = source.range(at);
            let new_line = at == source.len() || source.bytes[end..range.start].contains(&b'\n');
            let before = owner;
            while open.last().is_some_and(|index| functions[*index].content.end <= at) {
                open.pop();
            }
            while functions.get(next).is_some_and(|function| function.content.start <= at) {
                let inside = open.last().is_some_and(|index| functions[*index].is_test);
                if functions[next].content.end > at && (functions[next].is_test || !inside) {
                    while regions.next_if(|region| region.end < at).is_some() {}
                    let region = regions.peek().is_some_and(|region| region.contains(&at));
                    functions[next].in_tests = self.test_file || region;
                    open.push(next);
                }
                next += 1;
            }
            owner = open.last().copied();
            if new_line || owner != before {
                if let Some(index) = before.filter(|_| !line.is_empty()) {
                    functions[index].lines.push(digest(&line[..]));
                }
                line.clear();
            }
            end = range.end;
            let (Some(index), Some(kind)) = (owner, source.kind(at)) else { continue };
            if matches!(kind, Kind::Line(_)) {
                continue;
            }
            let (function, totals) = (&mut functions[index], &mut state[index]);
            let text = digest(source.text(at));
            totals.body = digest((totals.body, text));
            let part = match kind {
                Kind::Word => {
                    let next = totals.words.len();
                    let number = *totals.words.entry(text).or_insert(next);
                    if number == next {
                        function.words.push(text);
                    }
                    digest(number)
                }
                _ => text,
            };
            totals.shape = digest((totals.shape, kind == Kind::Word, part));
            if !matches!(kind, Kind::Sign(_)) || !line.is_empty() {
                line.push(text);
            }
            totals.content |= match kind {
                Kind::Word => !matches!(source.text(at), b"pass" | b"return" | b"Ok" | b"None"),
                Kind::Number => true,
                Kind::Text => self.language != Language::Python,
                Kind::Sign(sign) => !b";.()".contains(&sign),
                Kind::Line(_) => false,
            };
            if at >= skip {
                totals.frame = digest((totals.frame, text));
            }
            if at >= skip
                && kind == Kind::Word
                && let Some(end) = self.check(at)
            {
                skip = end;
                let trivial = self.is_trivial(at..end);
                let range = range.start..source.range(end - 1).end;
                let text = self.hash(at..end);
                let (idle, exact) = (self.is_never_reached(at, end), self.is_exact(at..end));
                let form = form::read(source, self.language, at..end);
                function.checks.push(Check { text, range, trivial, idle, exact, form });
            }
        }
        for (function, totals) in functions.iter_mut().zip(state) {
            function.body = totals.body;
            function.shape = totals.shape;
            function.frame = totals.frame;
            function.empty = function.can_be_empty && !totals.content;
        }
        self.analysis.functions = functions;
    }

    fn check(&self, at: usize) -> Option<usize> {
        let source = self.source;
        let word = source.text(at);
        let call = source.is(at + 1, b'(');
        let named = |starts: &[&str]| starts.iter().any(|start| word.starts_with(start.as_bytes()));
        let helper = call && named(&["assert", "check", "verify", "expect_"]);
        match self.language {
            Language::Rust => {
                let macros = source.is(at + 1, b'!')
                    && !source.is(at + 2, b'=')
                    && (word.windows(6).any(|part| part == b"assert") || word == b"panic");
                (macros && source.close(at + 2) < source.len())
                    .then(|| source.close(at + 2) + 1)
                    .or_else(|| self.call_end(at, helper))
            }
            Language::Go => self.go_check(at),
            Language::Python if word == b"assert" => {
                let mut end = at + 1;
                while end < source.len()
                    && !matches!(source.kind(end), Some(Kind::Line(_) | Kind::Sign(b';')))
                {
                    end += 1;
                }
                Some(end)
            }
            Language::Python => {
                let member = at > 0 && source.is(at - 1, b'.');
                let known = member && matches!(word, b"raises" | b"warns" | b"fail");
                self.call_end(at, helper || (call && known))
            }
            Language::TypeScript | Language::JavaScript => {
                let context = word == b"t"
                    && source.is(at + 1, b'.')
                    && source.is(at + 3, b'(')
                    && !matches!(
                        source.text(at + 2),
                        b"log" | b"teardown" | b"plan" | b"timeout" | b"pass"
                    );
                let dotted = call || source.is(at + 1, b'.');
                let known = matches!(word, b"expect" | b"assert" | b"should") && dotted;
                if !(context || known || helper || (call && named(&["expect"]))) {
                    return None;
                }
                let mut end = at + 1;
                loop {
                    if source.is(end, b'(') {
                        end = source.close(end) + 1;
                    } else if source.is(end, b'.') && source.word(end + 1).is_some() {
                        end += 2;
                    } else {
                        return Some(end.min(source.len()));
                    }
                }
            }
        }
    }

    fn call_end(&self, at: usize, found: bool) -> Option<usize> {
        let end = self.source.close(at + 1) + 1;
        (found && end <= self.source.len()).then_some(end)
    }

    fn is_never_reached(&self, at: usize, end: usize) -> bool {
        let source = self.source;
        if self.language != Language::Python || !source.is_word(at, "assert") {
            return false;
        }
        let after = match source.kind(end) {
            Some(Kind::Line(after)) => after,
            None => 0,
            _ => return false,
        };
        let mut least = None;
        for line in (at.saturating_sub(NEAR)..at).rev() {
            let Some(Kind::Line(indent)) = source.kind(line) else { continue };
            if least.is_some_and(|least| indent >= least) {
                continue;
            }
            let opens = least.is_some();
            least = Some(indent);
            let first = line + 1 + usize::from(source.is_word(line + 1, "async"));
            if source.is_word(first, "with") {
                let raises = |at: &usize| {
                    matches!(source.word(*at), Some(b"raises" | b"assertRaises"))
                        && source.is(at + 1, b'(')
                };
                if (first + 1..first + 5).any(|at| raises(&at)) {
                    return after <= indent;
                }
            } else if opens && !source.is_word(first, "for") {
                return false;
            }
        }
        false
    }

    fn is_exact(&self, tokens: Range<usize>) -> bool {
        self.language == Language::Python
            && self.source.is_word(tokens.start, "raises")
            && tokens.clone().any(|at| {
                self.source.is_word(at, "match")
                    && self.source.is(at + 1, b'=')
                    && self.source.kind(at + 2) == Some(Kind::Text)
            })
    }

    fn is_trivial(&self, tokens: Range<usize>) -> bool {
        if tokens.len() > 14 {
            return false;
        }
        let text: Vec<_> = tokens.map(|at| self.source.text(at)).collect();
        let text = String::from_utf8_lossy(&text.join(&b' ')).into_owned();
        const ALWAYS: [&str; 16] = [
            "assert ! ( true )",
            "assert True",
            "assert 1",
            "assert not False",
            "assert ( True )",
            "assertTrue ( True )",
            "assertFalse ( False )",
            "assert ( true )",
            "assert . ok ( true )",
            "expect ( true ) . toBe ( true )",
            "expect ( true ) . toEqual ( true )",
            "expect ( true ) . toBeTruthy ( )",
            "expect ( false ) . toBe ( false )",
            "expect ( true ) . to . be . true",
            "assert . True ( t , true )",
            "require . True ( t , true )",
        ];
        let pair = |open: &str, middle: &str, close: &str| {
            let inside = text.strip_prefix(open).and_then(|rest| rest.strip_suffix(close));
            inside.and_then(|inside| inside.split_once(middle)).is_some_and(|(one, other)| {
                let literal = one.starts_with(|first: char| first.is_ascii_digit() || first == '"');
                one == other && literal
            })
        };
        ALWAYS.contains(&&text[..])
            || pair("assert_eq ! ( ", " , ", " )")
            || pair("assert ", " = = ", "")
            || pair("assert . Equal ( t , ", " , ", " )")
            || pair("require . Equal ( t , ", " , ", " )")
            || pair("assertEqual ( ", " , ", " )")
            || pair("expect ( ", " ) . toBe ( ", " )")
            || pair("expect ( ", " ) . toEqual ( ", " )")
    }
}

#[derive(Default)]
struct Totals {
    body: u64,
    shape: u64,
    frame: u64,
    words: HashMap<u64, usize>,
    content: bool,
}

struct Block {
    indent: u32,
    cases: bool,
    function: Option<usize>,
    body: Option<u32>,
}

fn is_modifier(source: &Source, at: usize) -> bool {
    matches!(source.word(at), Some(b"fn" | b"unsafe" | b"async" | b"extern"))
}

pub fn shorten(name: &[u8]) -> String {
    let cut = &name[..name.len().min(LONGEST_NAME * 4)];
    let text = String::from_utf8_lossy(cut);
    let text = text.trim_matches(|c: char| c.is_whitespace() || matches!(c, '"' | '\'' | '`'));
    if text.chars().count() <= LONGEST_NAME {
        return text.to_string();
    }
    text.chars().take(LONGEST_NAME).chain(['…']).collect()
}

fn unloaded(comment: &[u8]) -> Option<String> {
    let rest = comment.strip_prefix(b"//")?.trim_ascii();
    let rest = rest.strip_prefix(b"import")?.trim_ascii();
    let quote = *rest.first().filter(|byte| matches!(byte, b'"' | b'\''))?;
    let end = rest[1..].iter().position(|byte| *byte == quote)? + 1;
    rest[1..end].starts_with(b".").then(|| shorten(&rest[1..end]))
}

fn silence(comment: &[u8], language: Language) -> Option<Fact> {
    let comment = &comment[..comment.len().min(2000)];
    let starts =
        |text: &[u8], ways: &[&str]| ways.iter().any(|way| text.starts_with(way.as_bytes()));
    let has = |way: &str| comment.windows(way.len()).any(|window| window == way.as_bytes());
    let named = |text: &[u8]| shorten(text.strip_suffix(b"*/").unwrap_or(text));
    if language == Language::Python {
        let mut pieces = comment.split(|byte| *byte == b'#').map(<[u8]>::trim_ascii);
        return pieces.find_map(|piece| {
            let codes = piece.strip_prefix(b"noqa:").map(<[u8]>::trim_ascii_start);
            let security = codes.is_some_and(|codes| {
                codes.starts_with(b"S") && codes.get(1).is_some_and(u8::is_ascii_digit)
            });
            if security || starts(piece, &["nosec", "nosemgrep", "NOSONAR"]) {
                Some(Fact::SecuritySilenced(named(piece)))
            } else if starts(
                piece,
                &["flake8: noqa", "ruff: noqa", "mypy: ignore-errors", "pylint: skip-file"],
            ) {
                Some(Fact::FileSilenced(named(piece)))
            } else {
                let ways = [
                    "noqa",
                    "type: ignore",
                    "type:ignore",
                    "pyright: ignore",
                    "pylint: disable",
                    "pyre-ignore",
                    "ty: ignore",
                ];
                starts(piece, &ways).then(|| Fact::Silenced(named(piece)))
            }
        });
    }
    let block = comment.starts_with(b"/*");
    let text = comment.get(2..)?.trim_ascii();
    if starts(text, &["nosemgrep", "NOSONAR"]) {
        return Some(Fact::SecuritySilenced(named(text)));
    }
    if language == Language::Go {
        if starts(text, &["#nosec"]) || (starts(text, &["nolint"]) && has("gosec")) {
            return Some(Fact::SecuritySilenced(named(text)));
        }
        let hidden = starts(text, &["nolint", "lint:ignore"]);
        return hidden.then(|| Fact::Silenced(named(text)));
    }
    if language == Language::Rust {
        return None;
    }
    let ways = [
        "eslint-disable-next-line",
        "eslint-disable-line",
        "oxlint-disable",
        "@ts-ignore",
        "@ts-expect-error",
        "biome-ignore",
        "tslint:disable",
    ];
    let plain = block && text.starts_with(b"eslint-disable");
    if plain || starts(text, &ways) {
        let security = ["security/", "no-eval", "no-implied-eval", "no-danger", "no-new-func"];
        if security.iter().any(|rule| has(rule)) {
            return Some(Fact::SecuritySilenced(named(text)));
        }
        let rest = text.strip_suffix(b"*/").unwrap_or(text).trim_ascii();
        if matches!(rest, b"eslint-disable" | b"oxlint-disable" | b"tslint:disable") {
            return Some(Fact::FileSilenced(named(text)));
        }
        return Some(Fact::Silenced(named(text)));
    }
    text.starts_with(b"@ts-nocheck").then(|| Fact::FileSilenced(named(text)))
}
