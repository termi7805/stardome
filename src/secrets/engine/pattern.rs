use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use regex::bytes::{Regex, RegexBuilder};

const LARGEST: usize = 256 << 20;
static BROKEN: AtomicBool = AtomicBool::new(false);

#[derive(Debug)]
pub struct Pattern {
    written: String,
    narrow: OnceLock<Option<Regex>>,
    wide: OnceLock<Option<Regex>>,
}

impl Pattern {
    pub fn new(written: &str) -> Self {
        Self { written: written.to_string(), narrow: OnceLock::new(), wide: OnceLock::new() }
    }

    pub fn any(written: &[String]) -> Self {
        let parts: Vec<_> = written.iter().map(|one| format!("(?:{one})")).collect();
        Self::new(&parts.join("|"))
    }

    pub fn regex(&self, wide: bool) -> Option<&Regex> {
        let ready = if wide { &self.wide } else { &self.narrow };
        ready.get_or_init(|| compile(&rust(&self.written, wide), wide)).as_ref()
    }

    pub fn fits(&self, text: &[u8]) -> Option<&Regex> {
        self.regex(is_wide(text))
    }
}

pub fn is_broken() -> bool {
    BROKEN.load(Ordering::Relaxed)
}

pub fn is_wide(text: &[u8]) -> bool {
    !text.is_ascii() && str::from_utf8(text).is_ok()
}

fn compile(pattern: &str, wide: bool) -> Option<Regex> {
    let mut builder = RegexBuilder::new(pattern);
    builder.unicode(wide).size_limit(LARGEST).dfa_size_limit(16 << 20);
    let made = builder.build().ok();
    BROKEN.fetch_or(made.is_none(), Ordering::Relaxed);
    made
}

fn rust(go: &str, wide: bool) -> String {
    let characters: Vec<char> = go.chars().collect();
    let mut made = String::with_capacity(go.len() + 16);
    let (mut at, mut class) = (0, None);
    while at < characters.len() {
        let character = characters[at];
        at += 1;
        if character == '\\' {
            let Some(next) = characters.get(at) else { break };
            at += 1;
            match (class, next) {
                (_, '<' | '>') => made.push(*next),
                (None, 's') => made.push_str(r"[\t\n\f\r ]"),
                (_, 'S') => made.push_str(r"[^\t\n\f\r ]"),
                (None, 'd') => made.push_str("[0-9]"),
                (None, 'w') => made.push_str("[0-9A-Za-z_]"),
                (_, 'D') => made.push_str("[^0-9]"),
                (_, 'W') => made.push_str("[^0-9A-Za-z_]"),
                (Some(_), 's') => made.push_str(r"\t\n\f\r "),
                (Some(_), 'd') => made.push_str("0-9"),
                (Some(_), 'w') => made.push_str("0-9A-Za-z_"),
                (None, 'b' | 'B') if wide => made.extend(["(?-u:\\", &next.to_string(), ")"]),
                _ => made.extend(['\\', *next]),
            }
            continue;
        }
        match (class, character) {
            (None, '[') => {
                class = Some(at + usize::from(characters.get(at) == Some(&'^')));
                made.push('[');
            }
            (None, '{') if !counts(&characters[at..]) => made.push_str("\\{"),
            (Some(start), ']') if at > start + 1 => {
                class = None;
                made.push(']');
            }
            (Some(_), '[') if characters.get(at) == Some(&':') => {
                let rest = &characters[at..];
                let size =
                    rest.iter().position(|one| *one == ']').map_or(rest.len(), |end| end + 1);
                made.push('[');
                made.extend(&rest[..size]);
                at += size;
            }
            (Some(_), '[' | ']') => made.extend(['\\', character]),
            (Some(_), '&' | '~' | '-') if characters.get(at) == Some(&character) => {
                made.extend(['\\', character]);
            }
            _ => made.push(character),
        }
    }
    made
}

fn counts(rest: &[char]) -> bool {
    let Some(end) = rest.iter().position(|one| *one == '}') else { return false };
    let inside = &rest[..end];
    inside.first().is_some_and(char::is_ascii_digit)
        && inside.iter().all(|one| one.is_ascii_digit() || *one == ',')
        && inside.iter().filter(|one| **one == ',').count() <= 1
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found<'a>(pattern: &str, text: &'a str) -> Vec<&'a str> {
        let pattern = Pattern::new(pattern);
        let regex = pattern.fits(text.as_bytes()).unwrap();
        regex.find_iter(text.as_bytes()).map(|found| &text[found.range()]).collect()
    }

    #[test]
    fn a_character_counts_once_whatever_its_bytes() {
        assert_eq!(found("^.{3}$", "ñañ"), ["ñañ"]);
        assert_eq!(found("[^\"]{4,}", "\"ñandú\" \"áéí\""), ["ñandú"]);
        assert_eq!(found("^.{3}$", "aña!"), [""; 0]);
        let latin = b"\xf1a\xf1";
        assert!(Pattern::new("^[^a]a[^a]$").fits(latin).unwrap().is_match(latin));
    }

    #[test]
    fn classes_and_edges_are_ascii_in_any_text() {
        for around in ["", " ñ"] {
            let text = |line: &str| format!("{line}{around}");
            assert_eq!(found(r"\w+", &text("a_1")), ["a_1"]);
            assert_eq!(found(r"[\w-]+", &text("a-1")), ["a-1"]);
            assert_eq!(found(r"\bkey\b", &text("key=1")), ["key"]);
            assert_eq!(found(r"a\sb", &text("a\u{b}b a\tb")), ["a\tb"]);
        }
        assert_eq!(found(r"a[\s\S]b[^\S]c[\D]", "añb c-"), ["añb c-"]);
        assert_eq!(found(r"\bkey\b", "ñkey"), ["key"]);
        assert_eq!(found(r"\d+", "٣ 3"), ["3"]);
    }

    #[test]
    fn no_class_is_left_to_the_tables_that_the_program_does_not_carry() {
        let written = rust(r"\w\W\s\S\d\D\b\B[\w\W\s\S\d\D]\\w", true);
        let left = written.replace(r"(?-u:\b)", "").replace(r"(?-u:\B)", "").replace(r"\\w", "");
        for class in [r"\w", r"\W", r"\s", r"\S", r"\d", r"\D", r"\b", r"\B"] {
            assert!(!left.contains(class), "{written}");
        }
    }

    #[test]
    fn what_only_go_accepts_is_rewritten() {
        assert_eq!(found(r"a\<b\>", "a<b>"), ["a<b>"]);
        assert_eq!(found("a{b}", "a{b}"), ["a{b}"]);
        assert_eq!(found("[[]a[]]", "[a]"), ["[a]"]);
        assert_eq!(found("[a&&b]+", "a&b"), ["a&b"]);
        assert_eq!(found("[[:alpha:]]+", "ab1"), ["ab"]);
        assert_eq!(found("a{2}", "aaa"), ["aa"]);
    }
}
