use std::sync::LazyLock;

use regex::Regex;

const MOST_CALLS: usize = 20;
const TOOLS: [&str; 3] = ["setuptools", "distutils", "skbuild"];
const PLAIN: &str = r#"["']([A-Za-z0-9][A-Za-z0-9._-]*)["']"#;

static CALL: LazyLock<Regex> = LazyLock::new(|| pattern(r"(?:^|[^\w])(def\s+)?setup\s*\("));
static NAMES: LazyLock<Regex> =
    LazyLock::new(|| pattern(&format!(r#"(?:\bname\s*=|["']name["']\s*:)\s*{PLAIN}"#)));
static VALUE: LazyLock<Regex> = LazyLock::new(|| pattern(&format!(r"^\s*{PLAIN}\s*(?:#.*)?$")));
static WORD: LazyLock<Regex> = LazyLock::new(|| pattern(r"^\s*([A-Za-z_]\w*)\s*(?:#.*)?$"));

fn pattern(text: &str) -> Regex {
    Regex::new(text).unwrap_or_else(|_| unreachable!())
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Named {
    pub names: Vec<String>,
    pub is_unclear: bool,
}

pub fn script(text: &str) -> Named {
    let mut named = Named::default();
    if !TOOLS.iter().any(|tool| text.contains(tool)) {
        return named;
    }
    named.names = NAMES.captures_iter(text).map(|found| found[1].to_string()).collect();
    let calls = CALL.captures_iter(text).filter(|call| call.get(1).is_none());
    for (number, call) in calls.enumerate() {
        if number == MOST_CALLS {
            named.is_unclear = true;
            break;
        }
        let start = call.get(0).map_or(0, |whole| whole.end());
        match argument(&text[start..]) {
            Argument::Missing => {}
            Argument::Unclear => {
                named.is_unclear |= named.names.is_empty() || text.contains("Extension(");
            }
            Argument::Is(value) => {
                if let Some(plain) = VALUE.captures(value) {
                    named.names.push(plain[1].to_string());
                    continue;
                }
                let before = named.names.len();
                if let Some(word) = WORD.captures(value) {
                    let given =
                        format!(r"(?m)^\s*{}\s*(?::[^=\n]*)?=\s*{PLAIN}\s*(?:#.*)?$", &word[1]);
                    let given = pattern(&given);
                    named.names.extend(given.captures_iter(text).map(|one| one[1].to_string()));
                }
                named.is_unclear |= named.names.len() == before;
            }
        }
    }
    named
}

enum Argument<'a> {
    Missing,
    Unclear,
    Is(&'a str),
}

fn argument(call: &str) -> Argument<'_> {
    let bytes = call.as_bytes();
    let (mut at, mut depth, mut start) = (0, 0_usize, 0);
    let mut spreads = false;
    while at < bytes.len() {
        match bytes[at] {
            b'#' => {
                at += memchr::memchr(b'\n', &bytes[at..]).unwrap_or(bytes.len() - at);
                continue;
            }
            quote @ (b'"' | b'\'') => {
                at = after_text(bytes, at, quote);
                continue;
            }
            b'(' | b'[' | b'{' => depth += 1,
            byte @ (b')' | b']' | b'}' | b',') if depth == 0 => {
                let one = without_notes(&call[start..at]);
                if let Some(rest) = one.strip_prefix("name") {
                    let value = rest.trim_start().strip_prefix('=');
                    if let Some(value) = value.filter(|value| !value.starts_with('=')) {
                        return Argument::Is(value);
                    }
                }
                spreads |= one.starts_with("**");
                if byte != b',' {
                    return if spreads { Argument::Unclear } else { Argument::Missing };
                }
                start = at + 1;
            }
            b')' | b']' | b'}' => depth -= 1,
            _ => {}
        }
        at += 1;
    }
    Argument::Unclear
}

fn without_notes(mut text: &str) -> &str {
    loop {
        text = text.trim_start();
        match text.strip_prefix('#') {
            Some(rest) => text = rest.split_once('\n').map_or("", |(_, rest)| rest),
            None => return text,
        }
    }
}

fn after_text(bytes: &[u8], start: usize, quote: u8) -> usize {
    let is_long = bytes[start..].starts_with(&[quote; 3]);
    let mut at = start + if is_long { 3 } else { 1 };
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 1,
            byte if byte == quote && !is_long => return at + 1,
            byte if byte == quote && bytes[at..].starts_with(&[quote; 3]) => return at + 3,
            b'\n' if !is_long => return at,
            _ => {}
        }
        at += 1;
    }
    bytes.len()
}

pub fn settings(text: &str) -> Option<String> {
    let mut is_inside = false;
    text.lines().find_map(|line| {
        if line.starts_with('[') {
            is_inside = line.trim() == "[metadata]";
        }
        let (key, value) = line.split_once(['=', ':']).filter(|_| is_inside)?;
        (key.trim() == "name").then(|| value.trim().to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(text: &str) -> (Vec<String>, bool) {
        let Named { names, is_unclear } = script(&format!("from setuptools import setup\n{text}"));
        (names, is_unclear)
    }

    #[test]
    fn the_name_of_the_project_is_read_without_running_it() {
        for text in [
            "setup(name='inner', version='1')",
            "setuptools.setup(\n    version='1, )',\n    # name='no\n    name = \"inner\",  # x\n)",
            "NAME = 'inner'\nsetup(packages=find_packages(where='a'), name=NAME)",
            "NAME: str = \"inner\"\nif True:\n    setup(name=NAME)",
            "args = {'name': 'inner'}\nsetup(**args)",
            "args = dict(name='inner')\nsetup(**args)",
            "setup(description=\"\"\"it's (odd\n\"\"\", name='inner')",
        ] {
            let (names, is_unclear) = seen(text);
            assert!(names.contains(&"inner".to_string()) && !is_unclear, "{text} {names:?}");
        }
    }

    #[test]
    fn a_name_that_cannot_be_told_is_unclear() {
        for text in [
            "setup(name=read('name.txt'))",
            "setup(name=f'inner-{x}')",
            "setup(name='inner' + x)",
            "setup(name=NAME)",
            "from x import NAME\nsetup(name=NAME, ext_modules=[Extension(name='a.b')])",
            "setup(**read())",
            "x = [Extension(name='a.b')]\nsetup(**read())",
            "setup('",
            &"setup(name='a')\n".repeat(21),
        ] {
            assert!(seen(text).1, "{text}");
        }
        for text in ["setup()", "setup(version='1', packages=['é'])", "def setup(app, name): x", ""]
        {
            assert_eq!(seen(text), (vec![], false), "{text}");
        }
        let other = "def setup(hass, name=None):\n    pass\nsetup(name=name)\n";
        assert_eq!(script(other), Named::default());
    }

    #[test]
    fn the_name_in_the_settings_is_read() {
        let text = "[options]\nname = no\n[metadata]\nversion = 1\nname = inner\n";
        assert_eq!(settings(text).as_deref(), Some("inner"));
        assert_eq!(settings("[metadata]\nversion = 1\n[x]\nname = no\n"), None);
    }
}
