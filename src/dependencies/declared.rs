use std::collections::BTreeMap;

use serde_json::Value;
use toml::de::{DeTable, DeValue};

use super::kinds::{CODE, Reader};
use super::scanner::plain;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Declared {
    pub named: BTreeMap<String, Vec<String>>,
    pub lines: BTreeMap<String, usize>,
}

const LOCAL: [&str; 5] = ["workspace:", "file:", "link:", "portal:", "path:"];

impl Declared {
    fn add(&mut self, name: &str, wanted: &str) {
        if !LOCAL.iter().any(|start| wanted.starts_with(start)) {
            self.named.entry(name.to_string()).or_default().push(wanted.to_string());
        }
    }

    pub fn is_empty(&self) -> bool {
        self.named.is_empty() && self.lines.is_empty()
    }

    pub fn added(mut self, before: &Self) -> Self {
        self.named.retain(|name, wanted| {
            let known = before.named.get(name).map_or(&[][..], Vec::as_slice);
            wanted.iter().any(|one| !known.contains(one))
        });
        self.lines.retain(|line, count| before.lines.get(line).is_none_or(|known| known < count));
        self
    }
}

pub fn read(reader: Reader, bytes: &[u8]) -> Declared {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    let read = match reader {
        Reader::Npm => json(text, npm),
        Reader::Composer => json(text, composer),
        Reader::Cargo => toml(text, cargo),
        Reader::Python => toml(text, python),
        Reader::Pipfile => toml(text, pipfile),
        Reader::Lines(_) => None,
    };
    read.unwrap_or_else(|| match reader {
        Reader::Lines(marks) => lines(text, marks),
        _ => lines(text, CODE),
    })
}

fn lines(text: &str, marks: &[&str]) -> Declared {
    let mut declared = Declared::default();
    let comment = |line: &&str| {
        line.is_empty() || ["#", "//", "*", "/*", "<!--", "--"].iter().any(|s| line.starts_with(s))
    };
    let telling = |line: &&str| marks.iter().any(|mark| line.contains(mark));
    for line in text.lines().map(str::trim).filter(|line| !comment(line)).filter(telling) {
        *declared.lines.entry(line.to_string()).or_default() += 1;
    }
    declared
}

fn json(text: &str, read: fn(&Value, &mut Declared)) -> Option<Declared> {
    let value: Value = serde_json::from_str(text).ok()?;
    let mut declared = Declared::default();
    value.is_object().then(|| read(&value, &mut declared))?;
    Some(declared)
}

fn npm(value: &Value, declared: &mut Declared) {
    for section in ["dependencies", "devDependencies", "optionalDependencies"] {
        for (name, wanted) in value[section].as_object().into_iter().flatten() {
            let wanted = wanted.as_str().unwrap_or_default();
            let real = wanted.strip_prefix("npm:").map(|real| match real.rfind('@') {
                Some(at) if at > 0 => &real[..at],
                _ => real,
            });
            declared.add(real.unwrap_or(name), wanted);
        }
    }
    for section in ["overrides", "resolutions"] {
        for (name, wanted) in value[section].as_object().into_iter().flatten() {
            *declared.lines.entry(format!("{section} {name} {wanted}")).or_default() += 1;
        }
    }
}

fn composer(value: &Value, declared: &mut Declared) {
    for section in ["require", "require-dev"] {
        let wanted = value[section].as_object().into_iter().flatten();
        for (name, wanted) in wanted.filter(|(name, _)| name.contains('/')) {
            declared.add(&plain("Packagist", name), wanted.as_str().unwrap_or_default());
        }
    }
}

fn toml(text: &str, read: fn(&DeTable, &mut Declared)) -> Option<Declared> {
    let table = DeTable::parse(text).ok()?;
    let mut declared = Declared::default();
    read(table.get_ref(), &mut declared);
    Some(declared)
}

fn inside<'a, 'b>(table: &'a DeTable<'b>, path: &[&str]) -> Option<&'a DeTable<'b>> {
    path.iter().try_fold(table, |table, key| table.get(*key)?.get_ref().as_table())
}

fn cargo(table: &DeTable, declared: &mut Declared) {
    crates(table, declared);
    inside(table, &["workspace"]).into_iter().for_each(|table| crates(table, declared));
    for (_, target) in inside(table, &["target"]).into_iter().flatten() {
        target.get_ref().as_table().into_iter().for_each(|table| crates(table, declared));
    }
    for (_, source) in inside(table, &["patch"]).into_iter().flatten() {
        source.get_ref().as_table().into_iter().for_each(|table| wanted(table, declared, false));
    }
}

fn crates(table: &DeTable, declared: &mut Declared) {
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        inside(table, &[section]).into_iter().for_each(|table| wanted(table, declared, false));
    }
}

fn wanted(table: &DeTable, declared: &mut Declared, python: bool) {
    for (name, value) in table {
        let mut name = name.get_ref().to_string();
        if python {
            name = plain("PyPI", &name).into_owned();
            if name == "python" {
                continue;
            }
        }
        let text = match value.get_ref() {
            DeValue::String(text) => text.to_string(),
            DeValue::Table(options) => {
                let key = |key: &str| Some(options.get(key)?.get_ref().as_str()?.to_string());
                if options.contains_key("path") || options.contains_key("workspace") {
                    continue;
                }
                name = key("package").unwrap_or(name);
                let keys = ["version", "git", "branch", "tag", "rev", "url"];
                keys.iter().filter_map(|one| key(one)).collect::<Vec<_>>().join(" ")
            }
            _ => String::new(),
        };
        declared.add(&name, &text);
    }
}

fn python(table: &DeTable, declared: &mut Declared) {
    let list = |value: &DeValue, declared: &mut Declared| {
        for one in value.as_array().into_iter().flatten() {
            if let Some(text) = one.get_ref().as_str() {
                requirement(text, declared);
            }
        }
    };
    if let Some(project) = inside(table, &["project"]) {
        project.get("dependencies").iter().for_each(|one| list(one.get_ref(), declared));
        let extras = inside(project, &["optional-dependencies"]).into_iter().flatten();
        extras.for_each(|(_, extra)| list(extra.get_ref(), declared));
    }
    let groups = [&["dependency-groups"][..], &["tool", "pdm", "dev-dependencies"]];
    for group in groups.iter().filter_map(|path| inside(table, path)).flatten() {
        list(group.1.get_ref(), declared);
    }
    if let Some(uv) = inside(table, &["tool", "uv"]) {
        uv.get("dev-dependencies").iter().for_each(|one| list(one.get_ref(), declared));
    }
    if let Some(poetry) = inside(table, &["tool", "poetry"]) {
        for section in ["dependencies", "dev-dependencies"] {
            inside(poetry, &[section]).into_iter().for_each(|one| wanted(one, declared, true));
        }
        for (_, group) in inside(poetry, &["group"]).into_iter().flatten() {
            let group = group.get_ref().as_table();
            let group = group.and_then(|group| inside(group, &["dependencies"]));
            group.into_iter().for_each(|one| wanted(one, declared, true));
        }
    }
}

fn requirement(text: &str, declared: &mut Declared) {
    let text = text.trim();
    let end = text.find(|c: char| !c.is_ascii_alphanumeric() && !"-_.".contains(c));
    let (name, wanted) = text.split_at(end.unwrap_or(text.len()));
    if !name.is_empty() && !wanted.contains("file:") {
        declared.add(&plain("PyPI", name), wanted.trim());
    }
}

fn pipfile(table: &DeTable, declared: &mut Declared) {
    for section in ["packages", "dev-packages"] {
        inside(table, &[section]).into_iter().for_each(|one| wanted(one, declared, true));
    }
}

pub struct Pinned {
    pub text: String,
    pub loose: Vec<String>,
}

pub fn pinned(text: &str) -> Pinned {
    let (mut kept, mut loose) = (String::new(), Vec::new());
    let mut lines = text.lines();
    while let Some(first) = lines.next() {
        let (mut whole, mut count) = (String::new(), 1);
        let mut line = first;
        loop {
            let bare = without_comment(line);
            match bare.trim_end().strip_suffix('\\') {
                Some(part) => whole += part,
                None => {
                    whole += bare;
                    break;
                }
            }
            match lines.next() {
                Some(next) => (line, count) = (next, count + 1),
                None => break,
            }
        }
        let wanted = whole.trim();
        if is_pinned(wanted) {
            kept += wanted;
        } else if !wanted.is_empty() && !is_option(wanted) {
            loose.push(wanted.to_string());
        }
        kept += &"\n".repeat(count);
    }
    Pinned { text: kept, loose }
}

fn without_comment(line: &str) -> &str {
    match line.trim_start().starts_with('#') {
        true => "",
        false => line.find(" #").or(line.find("\t#")).map_or(line, |at| &line[..at]),
    }
}

fn is_option(wanted: &str) -> bool {
    let harmless = ["-i", "--index-url", "--extra-index-url", "--no-index", "-f", "--find-links"];
    let harmless = harmless.iter().chain(&[
        "--no-binary",
        "--only-binary",
        "--prefer-binary",
        "--require-hashes",
        "--pre",
        "--trusted-host",
        "--use-feature",
    ]);
    let first = wanted.split(|c: char| c.is_whitespace() || c == '=').next().unwrap_or_default();
    harmless.into_iter().any(|option| first == *option)
}

fn is_pinned(wanted: &str) -> bool {
    let wanted = wanted.split([';']).next().unwrap_or_default();
    let wanted = wanted.split(" --").next().unwrap_or_default().trim();
    let Some((name, version)) = wanted.split_once("==") else { return false };
    let version = version.trim_start_matches('=').trim();
    let name = name.trim().split('[').next().unwrap_or_default().trim();
    let plain = |text: &str, more: &str| {
        !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c))
    };
    plain(name, "-_.") && plain(version, "-_.+!")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn named(reader: Reader, text: &str) -> Vec<String> {
        let declared = read(reader, text.as_bytes());
        assert!(declared.lines.is_empty(), "{declared:?}");
        declared.named.into_keys().collect()
    }

    #[test]
    fn the_dependencies_of_a_manifest_are_read() {
        let npm = r#"{"scripts": {"a": "b"}, "dependencies": {"a": "^1", "own": "workspace:*"},
            "devDependencies": {"alias": "npm:@s/real@1"}}"#;
        assert_eq!(named(Reader::Npm, npm), ["@s/real", "a"]);
        let cargo = "[package]\nname = \"x\"\nversion = \"1.0.0\"\n[dependencies]\na = \"1\"\n\
            b = { path = \"../b\" }\nc = { workspace = true }\nd = { package = \"e\", git = \"u\" }\n\
            [target.'cfg(unix)'.dependencies]\nf = { version = \"1\" }\n\
            [workspace.dependencies]\ng = \"1\"\n";
        assert_eq!(named(Reader::Cargo, cargo), ["a", "e", "f", "g"]);
        let python = "[project]\nversion = \"1\"\ndependencies = [\"Flask_Cors[x]>=1\", \"b\"]\n\
            [project.optional-dependencies]\nx = [\"c==1\"]\n[dependency-groups]\nt = [\"d\"]\n\
            [tool.poetry.dependencies]\npython = \"^3\"\ne = \"^1\"\n\
            [tool.poetry.group.dev.dependencies]\nf = \"^1\"\n";
        assert_eq!(named(Reader::Python, python), ["b", "c", "d", "e", "f", "flask-cors"]);
        assert_eq!(named(Reader::Pipfile, "[packages]\na = \"*\"\n"), ["a"]);
        let composer = r#"{"require": {"php": "8", "ext-json": "*", "A/b": "1"}}"#;
        assert_eq!(named(Reader::Composer, composer), ["a/b"]);
    }

    #[test]
    fn only_what_is_added_counts() {
        let of = |text: &str| read(Reader::Npm, text.as_bytes());
        let before = of(r#"{"dependencies": {"a": "1", "b": "1"}}"#);
        assert!(of(r#"{"version": "2", "dependencies": {"a": "1"}}"#).added(&before).is_empty());
        let added = of(r#"{"dependencies": {"a": "2", "b": "1"}}"#).added(&before);
        assert_eq!(added.named.into_keys().collect::<Vec<_>>(), ["a"]);
        assert!(!of("{ broken: ").added(&before).is_empty());
        let gradle = |text: &str| read(Reader::Lines(CODE), text.as_bytes());
        let (one, two) = (gradle("api 'a:b:1'\n"), gradle("// 'x'\n api 'a:b:1'\n\n"));
        assert!(two.added(&one).is_empty());
    }

    #[test]
    fn only_exact_versions_are_sent() {
        let text = "a==1.0\nb>=2\n-r other.txt\nc[x] == 1.0 ; python_version < '3' # d\n\
            e==1.0 \\\n    --hash=sha256:aa \\\n    --hash=sha256:bb\nf==1.*\n--index-url https://x\n\
            g===1.0\nh==1.0,>0\ni==${X}\n-e .\n";
        let Pinned { text: kept, loose } = pinned(text);
        let lines: Vec<_> = kept.lines().collect();
        assert_eq!((lines[0], lines[1], lines[2]), ("a==1.0", "", ""));
        assert_eq!(lines[3], "c[x] == 1.0 ; python_version < '3'");
        assert!(lines[4].starts_with("e==1.0") && lines[9] == "g===1.0", "{lines:?}");
        assert_eq!(loose, ["b>=2", "-r other.txt", "f==1.*", "h==1.0,>0", "i==${X}", "-e ."]);
        assert_eq!(kept.lines().count(), text.lines().count());
    }
}
