use std::sync::LazyLock;

use regex::Regex;

use crate::content::RepoPath;
use crate::dependencies::declared::{self, Declared, Pinned};

const DIGEST: usize = 32;
const USUAL: [&str; 44] = [
    "all",
    "app",
    "base",
    "build",
    "ci",
    "common",
    "constraints",
    "core",
    "cpu",
    "cuda",
    "deploy",
    "dev",
    "develop",
    "development",
    "doc",
    "docs",
    "documentation",
    "extra",
    "extras",
    "full",
    "gpu",
    "lint",
    "linting",
    "local",
    "lock",
    "main",
    "min",
    "minimal",
    "minimum",
    "optional",
    "pinned",
    "prod",
    "production",
    "project",
    "python",
    "release",
    "runtime",
    "server",
    "stage",
    "staging",
    "test",
    "testing",
    "tests",
    "tools",
];

static ENTRY: LazyLock<Regex> = LazyLock::new(|| {
    let version = r"(?:===?|~=|!=|<=?|>=?)\s*[A-Za-z0-9.*+!_-]+";
    let versions = format!(r"{version}(?:\s*,\s*{version})*\s*,?");
    let name = r"[A-Za-z0-9](?:[A-Za-z0-9._-]*[A-Za-z0-9])?(?:\s*\[[A-Za-z0-9._,\s-]*\])?";
    let wanted = format!(r"{versions}|\(\s*{versions}\s*\)|@\s*\S.*");
    Regex::new(&format!(r"^{name}\s*(?P<wanted>{wanted})?\s*(?:;.*)?(?:\s--.*)?$"))
        .unwrap_or_else(|_| unreachable!())
});

pub enum Read {
    List(Declared),
    Text { usual_name: bool },
}

pub fn read(path: &RepoPath, bytes: &[u8]) -> Option<Read> {
    let text = str::from_utf8(bytes).ok()?.trim_start_matches('\u{feff}');
    let Pinned { text, loose } = declared::pinned(text);
    let lines = text.lines().chain(loose.iter().map(String::as_str)).map(str::trim);
    let mut found = Declared::default();
    let (mut bare, mut versioned, mut odd) = (Vec::new(), 0, 0);
    for line in lines.filter(|line| !line.is_empty() && !line.starts_with('-')) {
        match ENTRY.captures(line) {
            Some(parts) if parts.name("wanted").is_some() => {
                versioned += 1;
                declared::requirement(line, &mut found);
            }
            Some(_) if !is_digest(line) => bare.push(line),
            _ if is_place(line) => versioned += 1,
            _ => {
                odd += 1;
                *found.lines.entry(line.to_string()).or_default() += 1;
            }
        }
    }
    let usual_name = is_usual(path);
    if odd > 0 && versioned <= odd || versioned == 0 && !bare.is_empty() && !usual_name {
        return Some(Read::Text { usual_name });
    }
    for line in bare {
        match odd {
            0 => declared::requirement(line, &mut found),
            _ => *found.lines.entry(line.to_string()).or_default() += 1,
        }
    }
    Some(Read::List(found))
}

fn is_place(line: &str) -> bool {
    line.contains("://") || line.starts_with(['.', '/']) && !line.contains(char::is_whitespace)
}

fn is_digest(word: &str) -> bool {
    word.len() >= DIGEST && word.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn is_usual(path: &RepoPath) -> bool {
    let path = path.shown().to_lowercase();
    let mut parts = path.rsplit('/');
    let name = parts.next().unwrap_or_default();
    let (stem, extension) = name.rsplit_once('.').unwrap_or((name, ""));
    let mut words = stem.split(['-', '_', '.', ' ']).filter(|word| !word.is_empty()).peekable();
    let is_named = |word: &str| word == "requirements";
    if extension == "in" || words.peek().is_some_and(|word| is_named(word)) {
        return true;
    }
    let is_inside = parts.next() == Some("requirements");
    let is_version = |word: &str| {
        word.trim_start_matches("python")
            .trim_start_matches("py")
            .bytes()
            .all(|b| b.is_ascii_digit())
    };
    let mut is_there = is_inside;
    words.all(|word| {
        is_there |= is_named(word);
        is_named(word) || is_version(word) || USUAL.contains(&word)
    }) && is_there
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(path: &str, text: &str) -> Option<Vec<String>> {
        match read(&RepoPath::new(path), text.as_bytes()) {
            Some(Read::List(found)) => Some(found.named.into_keys().collect()),
            _ => None,
        }
    }

    #[test]
    fn the_usual_files_are_lists() {
        for path in [
            "requirements.txt",
            "a/requirements-dev.txt",
            "requirements_test_all.txt",
            "dev-requirements.txt",
            "test_requirements.txt",
            "requirements/base.txt",
            "requirements/py311.txt",
            "requirements/anything.in",
            "docs/requirements.txt",
        ] {
            assert_eq!(names(path, "flask\n# x\n-r a.txt\n"), Some(vec!["flask".into()]), "{path}");
        }
        let text = "a==1 \\\n    --hash=sha256:aa\nb [x, y] >= 1, <2 ; python_version < '3' # c\n\
            c (>=1.0)\nd~=1.0\n-e ./e\n./f\ng @ https://x.example/g.whl\ngit+https://h.example/i\nj";
        let all = ["a", "b", "c", "d", "g", "j"].map(str::to_string).to_vec();
        assert_eq!(names("requirements.txt", text), Some(all.clone()));
        assert_eq!(names("things-requirements.txt", text), Some(all));
        assert_eq!(names("requirements.txt", "# nothing\n"), Some(vec![]));
    }

    #[test]
    fn loose_text_is_not_a_list() {
        let digest = "0123456789abcdef0123456789abcdef";
        for (path, text) in [
            ("doc/images/output_of-providers-requirements.txt", digest),
            ("requirements.txt", digest),
            ("functional-requirements.txt", "Introduction\n"),
            ("functional-requirements.txt", "Introduction\nPython (3.11 or later)\nIt is fast\n"),
            ("functional-requirements.txt", "Python >= 3.11\nIt is fast\nIt is small\n"),
            ("requirements/introduction.txt", "Overview\n"),
            ("requirements.txt", "The program is fast\nOverview\n"),
        ] {
            assert_eq!(names(path, text), None, "{path} {text}");
        }
        assert!(read(&RepoPath::new("requirements.txt"), b"\xff\xfe").is_none());
    }

    #[test]
    fn a_word_next_to_loose_text_is_told_and_not_taken() {
        let text = "a==1\nb==2\nInstall it all\nflask\n";
        let Some(Read::List(found)) = read(&RepoPath::new("requirements.txt"), text.as_bytes())
        else {
            panic!()
        };
        assert_eq!(found.named.into_keys().collect::<Vec<_>>(), ["a", "b"]);
        assert_eq!(found.lines.into_keys().collect::<Vec<_>>(), ["Install it all", "flask"]);
    }
}
