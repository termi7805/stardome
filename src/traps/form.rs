use std::ops::Range;

use super::lexer::{Kind, Language, Source, digest};

const LONGEST: usize = 200;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Strength {
    Present,
    Partial,
    Exact,
}

#[derive(Debug)]
pub struct Form {
    strength: Strength,
    way: u64,
    sides: Vec<Side>,
}

#[derive(Debug)]
struct Side {
    text: u64,
    frame: u64,
    plain: bool,
    named: bool,
}

struct Reader<'a> {
    source: &'a Source<'a>,
    language: Language,
}

impl Form {
    pub fn is_looser_than(&self, before: &Self) -> bool {
        let shares = |side: &Side| {
            side.named && before.sides.iter().any(|other| other.named && other.text == side.text)
        };
        self.strength < before.strength
            && !self.is_opposite_of(before)
            && self.sides.iter().any(shares)
    }

    fn is_opposite_of(&self, before: &Self) -> bool {
        let same = |(new, old): (&Side, &Side)| new.text == old.text;
        self.sides.len() == before.sides.len()
            && self.sides.len() > 1
            && self.sides.iter().zip(&before.sides).all(same)
            && (self.strength == Strength::Present) != (before.strength == Strength::Present)
    }

    pub fn expects_other_than(&self, before: &Self) -> bool {
        if self.is_opposite_of(before) {
            return true;
        }
        let ([one, two], [old_one, old_two]) = (&self.sides[..], &before.sides[..]) else {
            return false;
        };
        let changed = |new: &Side, old: &Side, other: &Side, old_other: &Side| {
            let same = other.named && other.text == old_other.text;
            same && new.text != old.text && new.frame == old.frame && new.plain && old.plain
        };
        self.way == before.way
            && (changed(one, old_one, two, old_two) || changed(two, old_two, one, old_one))
    }
}

pub fn read(source: &Source, language: Language, tokens: Range<usize>) -> Option<Form> {
    if tokens.len() > LONGEST || tokens.end > source.len() {
        return None;
    }
    let reader = Reader { source, language };
    let form = match language {
        Language::Rust => reader.rust(tokens),
        Language::Go => reader.go(tokens),
        Language::Python => reader.python(tokens),
        Language::TypeScript | Language::JavaScript => reader.javascript(tokens),
    };
    form.filter(|form| !form.sides.is_empty())
}

impl Reader<'_> {
    fn next(&self, at: usize) -> usize {
        match self.source.kind(at) {
            Some(Kind::Sign(b'(' | b'[' | b'{')) => self.source.close(at) + 1,
            _ => at + 1,
        }
    }

    fn split(&self, tokens: Range<usize>, sign: u8) -> Vec<Range<usize>> {
        let (mut parts, mut start, mut at) = (Vec::new(), tokens.start, tokens.start);
        while at < tokens.end {
            if self.source.is(at, sign) {
                parts.push(start..at);
                start = at + 1;
            }
            at = self.next(at);
        }
        if start < tokens.end {
            parts.push(start..tokens.end);
        }
        parts
    }

    fn arguments(&self, open: usize) -> Vec<Range<usize>> {
        let close = self.source.close(open);
        if !self.source.is(open, b'(') || close >= self.source.len() {
            return Vec::new();
        }
        self.split(open + 1..close, b',')
    }

    fn side(&self, tokens: &Range<usize>) -> Side {
        let source = self.source;
        let is_value = |at: usize| match source.kind(at) {
            Some(Kind::Number | Kind::Text) => true,
            Some(Kind::Word) => matches!(
                source.text(at),
                b"true" | b"false" | b"True" | b"False" | b"None" | b"null" | b"undefined" | b"nil"
            ),
            _ => false,
        };
        let calls = |at: usize| {
            let wraps = self.language == Language::Rust
                && source.text(at.wrapping_sub(1)).first().is_some_and(u8::is_ascii_uppercase);
            source.is(at, b'(') && at > tokens.start && source.word(at - 1).is_some() && !wraps
        };
        let text = |blank: bool| {
            let texts =
                tokens.clone().filter(|at| !matches!(source.kind(*at), Some(Kind::Line(_))));
            let texts = texts.map(|at| if blank && is_value(at) { b"0" } else { source.text(at) });
            digest(texts.collect::<Vec<&[u8]>>())
        };
        Side {
            text: text(false),
            frame: text(true),
            plain: !tokens.clone().any(calls),
            named: tokens.clone().any(|at| source.word(at).is_some() && !is_value(at)),
        }
    }

    fn form(&self, strength: Strength, way: &str, sides: &[Range<usize>]) -> Option<Form> {
        let sides = sides.iter().filter(|side| !side.is_empty());
        let sides = sides.map(|side| self.side(side)).collect();
        Some(Form { strength, way: digest(way), sides })
    }

    fn compared(&self, tokens: Range<usize>, fails: bool) -> Option<Form> {
        let source = self.source;
        let spaced = |at: usize| {
            let start = source.range(at).start;
            start > 0 && source.bytes[start - 1].is_ascii_whitespace()
        };
        let mut found = None;
        let mut at = tokens.start;
        while at < tokens.end {
            let double = source.is(at, b'&') && source.is(at + 1, b'&')
                || source.is(at, b'|') && source.is(at + 1, b'|');
            if double || matches!(source.word(at), Some(b"and" | b"or" | b"if")) {
                return None;
            }
            let equals = |at: usize| source.is(at, b'=');
            let sign = if !spaced(at) || at == tokens.start || found.is_some() {
                None
            } else if equals(at) && equals(at + 1) {
                Some(("==", 2 + usize::from(equals(at + 2))))
            } else if source.is(at, b'!') && equals(at + 1) {
                Some(("!=", 2 + usize::from(equals(at + 2))))
            } else if source.is(at, b'<') || source.is(at, b'>') {
                Some(("<>", 1 + usize::from(equals(at + 1))))
            } else if self.language != Language::Python {
                None
            } else if source.follows(at, "is not") || source.follows(at, "not in") {
                Some(("!=", 2))
            } else if source.is_word(at, "is") {
                Some(("==", 1))
            } else if source.is_word(at, "in") {
                Some(("in", 1))
            } else {
                None
            };
            found = found.or(sign.map(|(sign, length)| (at, sign, length)));
            at = self.next(at);
        }
        let Some((at, sign, length)) = found else {
            return self.bare(tokens);
        };
        let sides = [tokens.start..at, (at + length).min(tokens.end)..tokens.end];
        let written = String::from_utf8_lossy(
            &(at..at + length).map(|at| source.text(at)).collect::<Vec<_>>().concat(),
        )
        .into_owned();
        let strength = match (sign, fails) {
            ("==", false) | ("!=", true) => Strength::Exact,
            ("==", true) | ("!=", false) => Strength::Present,
            _ => Strength::Partial,
        };
        self.form(strength, &written, &sides)
    }

    fn bare(&self, mut tokens: Range<usize>) -> Option<Form> {
        let source = self.source;
        if source.is(tokens.start, b'!') || source.is_word(tokens.start, "not") {
            tokens.start += 1;
        }
        if self.language == Language::Python && source.follows(tokens.start, "isinstance (") {
            let arguments = self.arguments(tokens.start + 1);
            return self.form(Strength::Partial, "isinstance", arguments.get(..1)?);
        }
        let last = tokens.end.saturating_sub(4);
        let asks = ["is_some", "is_ok", "is_empty", "is_none", "is_err"];
        if self.language == Language::Rust
            && last > tokens.start
            && source.is(last, b'.')
            && source.is(last + 2, b'(')
            && asks.iter().any(|ask| source.is_word(last + 1, ask))
        {
            tokens.end = last;
        }
        self.form(Strength::Present, "bare", &[tokens])
    }

    fn rust(&self, tokens: Range<usize>) -> Option<Form> {
        let word = self.source.word(tokens.start)?;
        if !self.source.is(tokens.start + 1, b'!') {
            return None;
        }
        let arguments = self.arguments(tokens.start + 2);
        if word.ends_with(b"assert_eq") {
            return self.form(Strength::Exact, "eq", arguments.get(..2)?);
        }
        if word.ends_with(b"assert_ne") {
            return self.form(Strength::Present, "ne", arguments.get(..2)?);
        }
        let plain = matches!(word, b"assert" | b"debug_assert");
        plain.then(|| self.compared(arguments.first()?.clone(), false))?
    }

    fn python(&self, tokens: Range<usize>) -> Option<Form> {
        use Strength::{Exact, Partial, Present};
        let source = self.source;
        let word = source.word(tokens.start)?;
        if word == b"assert" {
            let whole = self.split(tokens.start + 1..tokens.end, b',').first()?.clone();
            return self.compared(whole, false);
        }
        let arguments = self.arguments(tokens.start + 1);
        let one = || arguments.get(..1);
        let two = || arguments.get(..2);
        match word {
            b"assertEqual" | b"assertEquals" | b"assertDictEqual" | b"assertListEqual"
            | b"assertIs" | b"assertSetEqual" | b"assertTupleEqual" => {
                self.form(Exact, "eq", two()?)
            }
            b"assertTrue" => self.compared(one()?.first()?.clone(), false),
            b"assertIsNotNone" => self.form(Present, "some", one()?),
            b"assertNotEqual" => self.form(Present, "ne", two()?),
            b"assertIn"
            | b"assertGreater"
            | b"assertGreaterEqual"
            | b"assertLess"
            | b"assertLessEqual" => self.form(Partial, &String::from_utf8_lossy(word), two()?),
            b"assertIsInstance" => self.form(Partial, "isinstance", one()?),
            b"raises" | b"assertRaises" | b"assertRaisesRegex" => {
                let wide = one()?.first()?.clone();
                let any = wide.len() == 1
                    && matches!(source.text(wide.start), b"Exception" | b"BaseException");
                let exact = word == b"assertRaisesRegex"
                    || arguments.iter().any(|one| source.follows(one.start, "match ="));
                let strength = match (any, exact) {
                    (_, true) => Exact,
                    (true, _) => Present,
                    _ => Partial,
                };
                let name = tokens.start..tokens.start + 1;
                let mut form = self.form(strength, "raises", &[name])?;
                form.sides[0].text = digest("raises");
                Some(form)
            }
            _ => None,
        }
    }

    fn javascript(&self, tokens: Range<usize>) -> Option<Form> {
        use Strength::{Exact, Partial, Present};
        let source = self.source;
        let word = source.word(tokens.start)?;
        if word == b"expect" {
            let subject = self.arguments(tokens.start + 1).first()?.clone();
            let mut at = source.close(tokens.start + 1) + 1;
            let mut denied = false;
            let mut last = None;
            while at + 1 < tokens.end && source.is(at, b'.') {
                let name = source.word(at + 1)?;
                denied |= name == b"not";
                last = Some((name, at + 2));
                at += 2;
                if source.is(at, b'(') {
                    break;
                }
            }
            let (name, open) = last?;
            let given = self.arguments(open).first().cloned();
            let strength = match name {
                b"toBe" | b"toEqual" | b"toStrictEqual" | b"toBeNull" | b"toBeUndefined"
                | b"equal" | b"eql" | b"equals"
                    if denied =>
                {
                    Present
                }
                _ if denied => return None,
                b"toBe"
                | b"toEqual"
                | b"toStrictEqual"
                | b"equal"
                | b"eql"
                | b"equals"
                | b"toBeCloseTo"
                | b"toHaveLength"
                | b"lengthOf"
                | b"toBeNull"
                | b"toBeUndefined"
                | b"toHaveBeenCalledWith"
                | b"toHaveBeenCalledTimes" => Exact,
                b"toThrow" | b"toThrowError" | b"toHaveBeenCalled" if given.is_none() => Present,
                b"toThrow" | b"toThrowError" => Exact,
                b"toBeTruthy" | b"toBeDefined" | b"exist" | b"ok" => Present,
                b"toContain"
                | b"toMatch"
                | b"toMatchObject"
                | b"toContainEqual"
                | b"contain"
                | b"include"
                | b"match"
                | b"toBeGreaterThan"
                | b"toBeGreaterThanOrEqual"
                | b"toBeLessThan"
                | b"toBeLessThanOrEqual"
                | b"toBeInstanceOf"
                | b"above"
                | b"least"
                | b"below"
                | b"most" => Partial,
                _ => return None,
            };
            let way = format!("{denied} {}", String::from_utf8_lossy(name));
            let sides: Vec<_> = [subject].into_iter().chain(given).collect();
            return self.form(strength, &way, &sides);
        }
        if !matches!(word, b"assert" | b"t") {
            return None;
        }
        if source.is(tokens.start + 1, b'(') {
            return self.compared(self.arguments(tokens.start + 1).first()?.clone(), false);
        }
        let arguments = self.arguments(tokens.start + 3);
        match source.word(tokens.start + 2)? {
            b"equal" | b"strictEqual" | b"deepEqual" | b"deepStrictEqual" | b"is" => {
                self.form(Exact, "eq", arguments.get(..2)?)
            }
            b"ok" | b"true" | b"truthy" | b"isTrue" => {
                self.compared(arguments.first()?.clone(), false)
            }
            b"notEqual" | b"notStrictEqual" | b"not" => {
                self.form(Present, "ne", arguments.get(..2)?)
            }
            b"exists" | b"isDefined" => self.form(Present, "some", arguments.get(..1)?),
            _ => None,
        }
    }

    fn go(&self, tokens: Range<usize>) -> Option<Form> {
        use Strength::{Exact, Partial, Present};
        let source = self.source;
        let word = source.word(tokens.start)?;
        if word == b"if" {
            let mut open = tokens.start + 1;
            while open < tokens.end && !source.is(open, b'{') {
                open = self.next(open);
            }
            let condition = self.split(tokens.start + 1..open, b';').pop()?;
            return self.compared(condition, true);
        }
        let packaged = matches!(word, b"assert" | b"require") && source.is(tokens.start + 1, b'.');
        let at = tokens.start + if packaged { 2 } else { 0 };
        let mut arguments = self.arguments(at + 1);
        let with_test = |one: &Range<usize>| {
            one.len() == 1 && matches!(source.text(one.start), b"t" | b"tb" | b"tt")
                || source.follows(one.start + 1, ". T ( )")
        };
        if arguments.first().is_some_and(with_test) {
            arguments.remove(0);
        }
        let name = source.word(at)?;
        match name {
            b"Equal" | b"EqualValues" | b"Exactly" | b"JSONEq" | b"ElementsMatch" | b"Len" => {
                let way = String::from_utf8_lossy(name);
                self.form(Exact, &way, arguments.get(..2)?)
            }
            b"EqualError" => self.form(Exact, "error", arguments.get(..2)?),
            b"ErrorIs" | b"ErrorContains" | b"ErrorAs" => {
                self.form(Partial, "error", arguments.get(..2)?)
            }
            b"Error" if packaged => self.form(Present, "error", arguments.get(..1)?),
            b"Contains" | b"Greater" | b"GreaterOrEqual" | b"Less" | b"LessOrEqual"
            | b"InDelta" | b"Subset" | b"Regexp" => {
                let way = String::from_utf8_lossy(name);
                self.form(Partial, &way, arguments.get(..2)?)
            }
            b"NotNil" | b"NotEmpty" | b"NotZero" => self.form(Present, "some", arguments.get(..1)?),
            b"NotEqual" => self.form(Present, "ne", arguments.get(..2)?),
            b"True" => self.compared(arguments.first()?.clone(), false),
            _ => None,
        }
    }
}
