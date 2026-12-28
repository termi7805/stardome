use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Map, Value, json};
use toml::de::{DeTable, DeValue};

use super::kinds::{CODE, Reader};
use super::scanner::plain;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Declared {
    pub named: BTreeMap<String, Vec<String>>,
    pub lines: BTreeMap<String, usize>,
    pub elsewhere: BTreeSet<String>,
}

const LOCAL: [&str; 5] = ["workspace:", "file:", "link:", "portal:", "path:"];

impl Declared {
    fn add(&mut self, name: &str, wanted: &str) {
        if LOCAL.iter().any(|start| wanted.starts_with(start)) {
            self.elsewhere.insert(name.to_string());
        } else {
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
    understood(reader, bytes).unwrap_or_else(|| {
        let text = String::from_utf8_lossy(bytes);
        let marks = if let Reader::Lines(marks) = reader { marks } else { CODE };
        lines(text.trim_start_matches('\u{feff}'), marks)
    })
}

pub fn understood(reader: Reader, bytes: &[u8]) -> Option<Declared> {
    let text = String::from_utf8_lossy(bytes);
    let text = text.trim_start_matches('\u{feff}');
    match reader {
        Reader::Npm => json(text, npm),
        Reader::Composer => json(text, composer),
        Reader::Cargo => toml(text, cargo),
        Reader::Python => toml(text, python),
        Reader::Pipfile => toml(text, pipfile),
        Reader::Lines(_) => None,
    }
}

pub fn requirements(text: &str) -> Declared {
    let mut declared = Declared::default();
    let Pinned { text, loose } = pinned(text);
    for line in text.lines().chain(loose.iter().map(String::as_str)).map(str::trim) {
        let is_name = |c: char| c.is_ascii_alphanumeric() || "-_.".contains(c);
        let after = line.trim_start_matches(is_name).trim_start().chars().next();
        let starts = line.starts_with(|c: char| c.is_ascii_alphanumeric());
        if starts && after.is_none_or(|next| "[<>=!~;@(".contains(next)) {
            requirement(line, &mut declared);
        } else if !line.is_empty() && !line.starts_with('-') {
            *declared.lines.entry(line.to_string()).or_default() += 1;
        }
    }
    declared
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
    declared.elsewhere.extend(value["name"].as_str().map(str::to_string));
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
    for table in [&value["overrides"], &value["resolutions"], &value["pnpm"]["overrides"]] {
        replaced(table, "", &mut declared.elsewhere);
    }
}

fn replaced(table: &Value, parent: &str, elsewhere: &mut BTreeSet<String>) {
    for (key, wanted) in table.as_object().into_iter().flatten() {
        let name = if key == "." { parent } else { replaced_name(key) };
        match wanted.as_str() {
            Some(wanted) if wanted.contains([':', '/']) => _ = elsewhere.insert(name.to_string()),
            _ => replaced(wanted, name, elsewhere),
        }
    }
}

pub fn replaced_name(key: &str) -> &str {
    let key = key.rsplit('>').next().unwrap_or(key).trim();
    let key = key
        .rfind('@')
        .filter(|at| *at > 0 && !key[..*at].ends_with('/'))
        .map_or(key, |at| &key[..at]);
    match key.rfind("/@").or_else(|| if key.starts_with('@') { None } else { key.rfind('/') }) {
        Some(at) => &key[at + 1..],
        None => key,
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Wanted {
    pub name: String,
    pub written: String,
    pub lowest: String,
    pub below: Option<String>,
    pub is_exact: bool,
    pub only_development: bool,
}

pub fn wanted_versions(bytes: &[u8]) -> Vec<Wanted> {
    let text = String::from_utf8_lossy(bytes);
    let value: Value =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).unwrap_or_default();
    let mut found: Vec<Wanted> = Vec::new();
    let mut names = BTreeSet::new();
    for section in ["dependencies", "optionalDependencies", "devDependencies"] {
        for (name, wanted) in value[section].as_object().into_iter().flatten() {
            let written = wanted.as_str().unwrap_or_default().trim();
            let (name, range) = match written.strip_prefix("npm:") {
                Some(real) => match real.rfind('@').filter(|at| *at > 0) {
                    Some(at) => (&real[..at], &real[at + 1..]),
                    None => continue,
                },
                None => (&name[..], written),
            };
            let is_name = |c: char| c.is_ascii_alphanumeric() || "@/-_.~".contains(c);
            if name.is_empty() || !name.chars().all(is_name) {
                continue;
            }
            let Some((lowest, below)) = limits(range) else { continue };
            if names.insert(name.to_string()) {
                found.push(Wanted {
                    name: name.to_string(),
                    written: range.to_string(),
                    is_exact: below.as_ref() == Some(&lowest),
                    lowest,
                    below,
                    only_development: section == "devDependencies",
                });
            }
        }
    }
    found
}

fn limits(range: &str) -> Option<(String, Option<String>)> {
    if let Some(rest) = range.strip_prefix(">=") {
        let mut parts = rest.split_whitespace();
        let (lowest, _) = number(parts.next()?)?;
        let below = match parts.next() {
            Some(end) => {
                let end = end.strip_prefix('<').filter(|end| !end.starts_with('='))?;
                Some(number(end)?.0)
            }
            None => None,
        };
        return parts.next().is_none().then_some((lowest, below));
    }
    let (sign, rest) = match range.chars().next()? {
        sign @ ('^' | '~') => (sign, &range[1..]),
        '=' | 'v' => (' ', &range[1..]),
        _ => (' ', range),
    };
    let (lowest, parts) = number(rest.trim())?;
    if sign == ' ' && parts.len() == 3 {
        return Some((lowest.clone(), Some(lowest)));
    }
    let changes = match sign {
        '^' => parts.iter().position(|part| *part > 0).unwrap_or(parts.len() - 1),
        _ => 1.min(parts.len() - 1),
    };
    let part = |at: usize| match at.cmp(&changes) {
        Ordering::Less => parts[at],
        Ordering::Equal => parts[at].saturating_add(1),
        Ordering::Greater => 0,
    };
    Some((lowest, Some(format!("{}.{}.{}", part(0), part(1), part(2)))))
}

fn number(text: &str) -> Option<(String, Vec<u64>)> {
    let text = text.strip_prefix(['v', '=']).unwrap_or(text);
    let text = text.split('+').next().unwrap_or_default();
    let (core, more) = text.split_once('-').map_or((text, None), |(core, more)| (core, Some(more)));
    let mut parts = Vec::new();
    let mut written = core.split('.').peekable();
    while let Some(part) = written.next_if(|part| !matches!(*part, "x" | "X" | "*")) {
        parts.push(part.parse::<u64>().ok()?);
    }
    let is_open = written.all(|part| matches!(part, "x" | "X" | "*"));
    let is_plain = |c: char| c.is_ascii_alphanumeric() || c == '-' || c == '.';
    let has_ending = more.is_some_and(|more| more.is_empty() || !more.chars().all(is_plain));
    if !is_open || has_ending || !(1..=3).contains(&parts.len()) {
        return None;
    }
    if more.is_some() && parts.len() < 3 {
        return None;
    }
    let part = |at: usize| parts.get(at).copied().unwrap_or(0);
    let more = more.map_or(String::new(), |more| format!("-{more}"));
    Some((format!("{}.{}.{}{more}", part(0), part(1), part(2)), parts))
}

pub fn as_lock(wanted: &[Wanted]) -> String {
    let package = |one: &Wanted| {
        let entry = json!({"version": one.lowest, "dev": one.only_development});
        (format!("node_modules/{}", one.name), entry)
    };
    let packages: Map<String, Value> = wanted.iter().map(package).collect();
    json!({"name": "-", "lockfileVersion": 3, "packages": packages}).to_string()
}

fn composer(value: &Value, declared: &mut Declared) {
    let own = value["name"].as_str();
    declared.elsewhere.extend(own.map(|name| plain("Packagist", name).into_owned()));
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

fn text_in(table: &DeTable, path: &[&str], key: &str) -> Option<String> {
    Some(inside(table, path)?.get(key)?.get_ref().as_str()?.to_string())
}

fn cargo(table: &DeTable, declared: &mut Declared) {
    declared.elsewhere.extend(text_in(table, &["package"], "name"));
    let replaced = inside(table, &["replace"]).into_iter().flatten();
    declared.elsewhere.extend(replaced.filter_map(|(name, _)| {
        let name = name.get_ref().rsplit('#').next()?;
        Some(name.split([':', '@']).next()?.to_string())
    }));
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
        match value.get_ref() {
            DeValue::String(text) => declared.add(&name, text),
            DeValue::Array(several) => {
                let several = several.iter().map(|one| one.get_ref());
                several.for_each(|one| option(&name, one, declared));
            }
            one => option(&name, one, declared),
        }
    }
}

fn option(name: &str, value: &DeValue, declared: &mut Declared) {
    let DeValue::Table(options) = value else {
        return declared.add(name, value.as_str().unwrap_or_default());
    };
    let key = |key: &str| Some(options.get(key)?.get_ref().as_str()?.to_string());
    let name = key("package").unwrap_or_else(|| name.to_string());
    if options.contains_key("path") {
        declared.elsewhere.insert(name);
        return;
    }
    if options.contains_key("workspace") {
        return;
    }
    let places = ["git", "branch", "tag", "rev", "url", "registry", "registry-index"];
    let places = places.iter().chain(&["source", "index", "file"]);
    let places = places.filter_map(|one| Some(format!("{one}:{}", key(one)?)));
    let all = key("version").into_iter().chain(places).collect::<Vec<_>>();
    declared.add(&name, &all.join(" "));
}

fn python(table: &DeTable, declared: &mut Declared) {
    for path in [&["project"][..], &["tool", "poetry"]] {
        let own = text_in(table, path, "name");
        declared.elsewhere.extend(own.map(|name| plain("PyPI", &name).into_owned()));
    }
    let sources = inside(table, &["tool", "uv", "sources"]).into_iter().flatten();
    let sources = sources.map(|(name, _)| plain("PyPI", name.get_ref()).into_owned());
    declared.elsewhere.extend(sources);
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
    if name.is_empty() {
        return;
    }
    let name = plain("PyPI", name);
    if wanted.contains("file:") {
        declared.elsewhere.insert(name.into_owned());
    } else {
        declared.add(&name, wanted.trim());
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
    fn the_versions_that_a_range_allows_are_known() {
        for (range, lowest, below) in [
            ("1.2.3", "1.2.3", Some("1.2.3")),
            ("=1.2.3", "1.2.3", Some("1.2.3")),
            ("v1.2.3-beta.1", "1.2.3-beta.1", Some("1.2.3-beta.1")),
            ("^1.2.3", "1.2.3", Some("2.0.0")),
            ("^0.2.3", "0.2.3", Some("0.3.0")),
            ("^0.0.3", "0.0.3", Some("0.0.4")),
            ("^0.0", "0.0.0", Some("0.1.0")),
            ("~1.2.3", "1.2.3", Some("1.3.0")),
            ("~1", "1.0.0", Some("2.0.0")),
            ("1", "1.0.0", Some("2.0.0")),
            ("1.2.x", "1.2.0", Some("1.3.0")),
            (">=1.2.3", "1.2.3", None),
            (">= 1.2.3 <2", "1.2.3", Some("2.0.0")),
        ] {
            let found = limits(range).unwrap();
            assert_eq!((&found.0[..], found.1.as_deref()), (lowest, below), "{range}");
        }
        for range in [
            "",
            "*",
            "x",
            "latest",
            "1 || 2",
            "1.0.0 - 2.0.0",
            "<2",
            ">1",
            "<=2",
            ">=1 <=2",
            "workspace:*",
            "catalog:",
            "file:../a",
            "a/b#1",
            "https://x.org/1.tgz",
            "1.2.3.4",
            "1.2.3-é",
            "^",
            "99999999999999999999.0.0",
        ] {
            assert_eq!(limits(range), None, "{range}");
        }
        let text = r#"{"dependencies": {"a": "^1", "b": "*", "c\"d": "1.0.0"},
            "devDependencies": {"a": "2.0.0", "e": "npm:@s/real@1.0.0", "f": 3}}"#;
        let found = wanted_versions(text.as_bytes());
        let names: Vec<_> = found.iter().map(|one| (&one.name[..], one.only_development)).collect();
        assert_eq!(names, [("a", false), ("@s/real", true)]);
        assert!(wanted_versions(b"{ broken").is_empty());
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
