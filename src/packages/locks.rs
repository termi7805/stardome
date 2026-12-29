use std::collections::BTreeSet;

use serde_json::{Map, Value};
use toml::de::DeTable;

use super::sources::is_official;
use super::{CRATES, NPM, PACKAGIST, PYPI};

const CODE_HOSTS: [&str; 6] = [
    "github.com",
    "codeload.github.com",
    "api.github.com",
    "raw.githubusercontent.com",
    "gitlab.com",
    "bitbucket.org",
];
const LONGEST_KEY: usize = 4 << 10;
const LONGEST_NAME: usize = 300;
const CRATES_INDEX: &str = "https://github.com/rust-lang/crates.io-index";
const LOCAL_SOURCES: [&str; 6] = ["git", "url", "path", "directory", "editable", "virtual"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lock {
    Npm,
    Yarn,
    Pnpm,
    Bun,
    BunBytes,
    Python,
    Pipfile,
    Cargo,
    Composer,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Told {
    pub others: BTreeSet<String>,
    pub elsewhere: BTreeSet<String>,
    pub repositories: Vec<(String, String)>,
}

enum From {
    Usual,
    Asked,
    Other,
}

impl Lock {
    pub fn of(name: &str) -> Option<Self> {
        Some(match name {
            "package-lock.json" | "npm-shrinkwrap.json" => Self::Npm,
            "yarn.lock" => Self::Yarn,
            "pnpm-lock.yaml" => Self::Pnpm,
            "bun.lock" => Self::Bun,
            "bun.lockb" => Self::BunBytes,
            "uv.lock" | "poetry.lock" | "pdm.lock" | "pylock.toml" => Self::Python,
            "Pipfile.lock" => Self::Pipfile,
            "Cargo.lock" => Self::Cargo,
            "composer.lock" => Self::Composer,
            _ => return None,
        })
    }

    pub fn ecosystem(self) -> &'static str {
        match self {
            Self::Npm | Self::Yarn | Self::Pnpm | Self::Bun | Self::BunBytes => NPM,
            Self::Python | Self::Pipfile => PYPI,
            Self::Cargo => CRATES,
            Self::Composer => PACKAGIST,
        }
    }

    pub fn read(self, bytes: &[u8]) -> Option<Told> {
        let text = str::from_utf8(bytes).ok()?.trim_start_matches('\u{feff}');
        if text.trim().is_empty() {
            return Some(Told::default());
        }
        let json = || serde_json::from_str::<Map<String, Value>>(text).ok();
        let toml = || DeTable::parse(text).ok();
        let mut told = Told::default();
        match self {
            Self::Npm => npm(&json()?, &mut told),
            Self::Yarn => yarn(text, &mut told)?,
            Self::Pnpm => pnpm(text, &mut told)?,
            Self::Bun => bun(text, &mut told)?,
            Self::BunBytes => return None,
            Self::Python => python(toml()?.get_ref(), &mut told),
            Self::Pipfile => pipfile(&json()?, &mut told),
            Self::Cargo => cargo(toml()?.get_ref(), &mut told),
            Self::Composer => composer(&json()?, &mut told),
        }
        Some(told)
    }
}

impl Told {
    fn add(&mut self, name: &str, address: &str, is_asked: bool) {
        match origin(address, is_asked) {
            From::Usual => {}
            From::Asked => self.own(name),
            From::Other => self.other(name),
        }
    }

    fn own(&mut self, name: &str) {
        if name.len() <= LONGEST_NAME && !self.elsewhere.contains(name) {
            self.elsewhere.insert(name.to_string());
        }
    }

    fn other(&mut self, name: &str) {
        self.own(name);
        self.others.insert(if name.len() <= LONGEST_NAME {
            name.to_string()
        } else {
            String::new()
        });
    }
}

fn origin(address: &str, is_asked: bool) -> From {
    let address = address.trim();
    if is_official(address) {
        return From::Usual;
    }
    let lower = address.to_lowercase();
    let web = lower.strip_prefix("https://").or(lower.strip_prefix("http://"));
    let Some(rest) = web else {
        return if lower.contains("${") { From::Other } else { From::Asked };
    };
    let host = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let is_code = CODE_HOSTS.contains(&host);
    let is_served = ["/-/", "/packages/", "/download/"].iter().any(|part| rest.contains(part));
    if is_asked || is_code && !is_served { From::Asked } else { From::Other }
}

fn npm(lock: &Map<String, Value>, told: &mut Told) {
    let mut asked = BTreeSet::new();
    let packages = || lock.get("packages").and_then(Value::as_object).into_iter().flatten();
    for (_, entry) in packages() {
        for section in ["dependencies", "devDependencies", "optionalDependencies"] {
            let wanted = entry[section].as_object().into_iter().flat_map(Map::values);
            asked.extend(wanted.filter_map(Value::as_str).filter(|one| one.contains("://")));
        }
    }
    for (place, entry) in packages() {
        let inside = place.rsplit_once("node_modules/").map(|(_, name)| name);
        let Some(name) = entry["name"].as_str().or(inside) else { continue };
        if inside.is_none() || entry["link"] == true {
            told.own(name);
        } else if let Some(address) = entry["resolved"].as_str() {
            told.add(name, address, asked.contains(address));
        }
    }
    let mut left: Vec<_> = lock.get("dependencies").into_iter().collect();
    while let Some(entries) = left.pop() {
        for (name, entry) in entries.as_object().into_iter().flatten() {
            let version = entry["version"].as_str().unwrap_or_default();
            let is_asked = version.contains([':', '/']) && !version.starts_with("npm:");
            if let Some(address) = entry["resolved"].as_str().or(is_asked.then_some(version)) {
                told.add(name, address, is_asked);
            }
            left.extend(entry.get("dependencies"));
        }
    }
}

fn named(entry: &str) -> &str {
    let entry = entry.trim().trim_matches(['"', '\'']);
    let at = entry.char_indices().skip(1).find(|(_, one)| *one == '@');
    at.map_or(entry, |(at, _)| &entry[..at])
}

fn short(key: &str) -> &str {
    if key.len() > LONGEST_KEY { "" } else { key }
}

fn yarn(text: &str, told: &mut Told) -> Option<()> {
    let is_one = text.contains("# yarn lockfile v") || text.contains("__metadata:");
    let mut key = "";
    for line in text.lines() {
        if !line.starts_with([' ', '\t', '#']) {
            key = short(line.trim_end().trim_end_matches(':'));
            continue;
        }
        let line = line.trim();
        if let Some(address) = line.strip_prefix("resolved ") {
            let address = address.trim_matches('"');
            let address = address.split('#').next().unwrap_or_default();
            told.add(named(key), address, key.contains(address));
        } else if let Some(found) = line.strip_prefix("resolution: ") {
            let found = found.trim_matches('"');
            let name = named(found);
            let place = found[name.len()..].trim_start_matches('@');
            match place.split_once("__archiveUrl=") {
                Some((_, address)) => {
                    let address = address.split('&').next().unwrap_or_default();
                    let address = [("%3A", ":"), ("%3a", ":"), ("%2F", "/"), ("%2f", "/")]
                        .iter()
                        .fold(address.to_string(), |text, (from, to)| text.replace(from, to));
                    told.add(name, &address, false);
                }
                None if !place.starts_with("npm:") && !place.starts_with("patch:") => {
                    told.own(name);
                }
                None => {}
            }
        }
    }
    is_one.then_some(())
}

fn pnpm(text: &str, told: &mut Told) -> Option<()> {
    let is_one = text.contains("lockfileVersion:") || text.contains("shrinkwrapVersion:");
    let (mut key, mut in_packages) = ("", false);
    for line in text.lines() {
        let indent = line.len() - line.trim_start().len();
        let line = line.trim();
        if indent == 0 && !line.is_empty() {
            in_packages = line == "packages:";
        } else if indent == 2 && in_packages {
            key = line.split(": ").next().unwrap_or_default();
            key = short(key.trim_end_matches(':').trim_matches(['"', '\'']));
            let host = key.split_once('/').map(|(host, _)| host);
            let host = host.filter(|host| host.contains('.') && !host.contains('@'));
            if let Some(host) = host {
                told.add(key, &format!("https://{host}/"), false);
            }
        }
        for mark in ["tarball: ", "registry: "] {
            let Some((start, address)) = line.split_once(mark) else { continue };
            if !start.is_empty() && !start.trim_end().ends_with(['{', ',']) {
                continue;
            }
            let address = address.split([',', '}', ' ']).next().unwrap_or_default();
            let address = address.trim_matches(['"', '\'']);
            let bare = address.split_once("://").map_or(address, |(_, rest)| rest);
            let is_asked = mark == "tarball: " && !bare.is_empty() && key.contains(bare);
            told.add(named(key.trim_start_matches('/')), address, is_asked);
        }
    }
    is_one.then_some(())
}

fn bun(text: &str, told: &mut Told) -> Option<()> {
    for line in text.lines().map(|line| line.trim().trim_end_matches(',')) {
        let Some((_, entry)) = line.split_once(": [") else { continue };
        let Ok(entry) = serde_json::from_str::<Value>(&format!("[{entry}")) else { continue };
        let Some(found) = entry[0].as_str() else { continue };
        let (name, address) = (named(found), entry[1].as_str().unwrap_or_default());
        let place = found[name.len()..].trim_start_matches('@');
        if !address.is_empty() {
            told.add(name, address, false);
        } else if place.contains([':', '/']) {
            told.own(name);
        }
    }
    text.contains("\"lockfileVersion\"").then_some(())
}

fn tables<'a, 'b>(
    table: &'a DeTable<'b>,
    keys: &'a [&str],
) -> impl Iterator<Item = &'a DeTable<'b>> {
    let lists = keys.iter().filter_map(|key| table.get(*key)?.get_ref().as_array());
    lists.flatten().filter_map(|one| one.get_ref().as_table())
}

fn text_of<'a>(table: &'a DeTable, key: &str) -> Option<&'a str> {
    table.get(key)?.get_ref().as_str()
}

fn python(table: &DeTable, told: &mut Told) {
    for package in tables(table, &["package", "packages"]) {
        let name = text_of(package, "name").unwrap_or_default();
        let source = package.get("source").and_then(|source| source.get_ref().as_table());
        let is_legacy = source.is_some_and(|source| text_of(source, "type") == Some("legacy"));
        let index = source.and_then(|source| match is_legacy {
            true => text_of(source, "url"),
            false => text_of(source, "registry"),
        });
        if let Some(index) = index.or(text_of(package, "index")) {
            if !is_official(index) {
                told.other(name);
            }
        } else if source.is_some_and(|source| {
            source.contains_key("type") || LOCAL_SOURCES.iter().any(|key| source.contains_key(*key))
        }) || ["vcs", "directory", "archive", "git", "path", "url"]
            .iter()
            .any(|key| package.contains_key(*key))
        {
            told.own(name);
        } else {
            for file in tables(package, &["files", "wheels"]) {
                if let Some(address) = text_of(file, "url").filter(|one| !is_official(one)) {
                    told.add(name, address, false);
                }
            }
        }
    }
}

fn pipfile(lock: &Map<String, Value>, told: &mut Told) {
    let sources = lock.get("_meta").and_then(|meta| meta["sources"].as_array());
    for source in sources.into_iter().flatten() {
        if !source["url"].as_str().is_some_and(is_official) {
            told.other("");
        }
    }
}

fn cargo(table: &DeTable, told: &mut Told) {
    for package in tables(table, &["package"]) {
        let name = text_of(package, "name").unwrap_or_default();
        let source = text_of(package, "source").unwrap_or_default();
        let index = source.strip_prefix("registry+").or(source.strip_prefix("sparse+"));
        match index {
            Some(index) if index.trim_end_matches('/') == CRATES_INDEX || is_official(index) => {}
            Some(_) => {
                told.other(name);
            }
            None => told.own(name),
        }
    }
}

fn composer(lock: &Map<String, Value>, told: &mut Told) {
    let lists = ["packages", "packages-dev"].iter().filter_map(|key| lock.get(*key)?.as_array());
    for package in lists.flatten() {
        let name = package["name"].as_str().unwrap_or_default();
        if let Some(address) = package["source"]["url"].as_str() {
            told.repositories.push((address.to_string(), name.to_string()));
        }
        match package["notification-url"].as_str() {
            Some(address) if is_official(address) => {}
            Some(_) => {
                told.other(name);
            }
            None => {
                let dist = package["dist"]["url"].as_str().unwrap_or_default();
                told.add(name, dist, package["dist"]["type"] == "path");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn told(file: &str, text: &str) -> (Vec<String>, Vec<String>) {
        let found = Lock::of(file).unwrap().read(text.as_bytes());
        let found = found.unwrap_or_else(|| panic!("{file} {text}"));
        (found.others.into_iter().collect(), found.elsewhere.into_iter().collect())
    }

    #[test]
    fn a_registry_of_ones_own_is_seen_in_every_lockfile() {
        for (file, text) in [
            (
                "package-lock.json",
                r#"{"packages": {"node_modules/a": {"resolved": "https://n.example/a/-/a-1.tgz"}}}"#,
            ),
            (
                "package-lock.json",
                r#"{"dependencies": {"b": {"dependencies": {"a": {"version": "1.0.0", "resolved": "http://n.example/a.tgz"}}}}}"#,
            ),
            (
                "npm-shrinkwrap.json",
                r#"{"dependencies": {"a": {"resolved": "https://gitlab.com/api/v4/packages/npm/a/-/a-1.tgz"}}}"#,
            ),
            (
                "yarn.lock",
                "# yarn lockfile v1\n\na@^1, a@^1.1:\n  version \"1.1.0\"\n  resolved \"https://n.example/a/-/a-1.1.0.tgz#aa\"\n",
            ),
            (
                "yarn.lock",
                "__metadata:\n  version: 8\n\n\"a@npm:^1\":\n  resolution: \"a@npm:1.0.0::__archiveUrl=https%3A%2F%2Fn.example%2Fa.tgz\"\n",
            ),
            (
                "pnpm-lock.yaml",
                "lockfileVersion: '9.0'\npackages:\n  a@1.0.0:\n    resolution: {integrity: sha512-x, tarball: https://n.example/a/-/a-1.0.0.tgz}\n",
            ),
            (
                "pnpm-lock.yaml",
                "lockfileVersion: 5.4\npackages:\n  n.example/a/1.0.0:\n    resolution: {integrity: x}\n",
            ),
            (
                "pnpm-lock.yaml",
                "lockfileVersion: 5.1\npackages:\n  /a/1.0.0:\n    resolution:\n      integrity: x\n      registry: 'https://n.example/'\n",
            ),
            (
                "bun.lock",
                "{\n  \"lockfileVersion\": 1,\n  \"packages\": {\n    \"a\": [\"a@1.0.0\", \"https://n.example/a/-/a-1.0.0.tgz\", {}, \"x\"],\n  }\n}",
            ),
            (
                "uv.lock",
                "[[package]]\nname = \"a\"\nsource = { registry = \"https://p.example/simple\" }\n",
            ),
            ("uv.lock", "[[package]]\nname = \"a\"\nsource = { registry = \"../wheels\" }\n"),
            (
                "poetry.lock",
                "[[package]]\nname = \"a\"\n[package.source]\ntype = \"legacy\"\nurl = \"https://p.example/simple\"\nreference = \"x\"\n",
            ),
            ("pylock.toml", "[[packages]]\nname = \"a\"\nindex = \"https://p.example/simple\"\n"),
            (
                "pdm.lock",
                "[[package]]\nname = \"a\"\nfiles = [{ url = \"https://p.example/a.whl\" }]\n",
            ),
            (
                "Pipfile.lock",
                r#"{"_meta": {"sources": [{"url": "https://pypi.org/simple"}, {"url": "https://$U:$P@p.example/simple"}]}}"#,
            ),
            (
                "Cargo.lock",
                "[[package]]\nname = \"a\"\nsource = \"registry+https://c.example/index\"\n",
            ),
            (
                "Cargo.lock",
                "[[package]]\nname = \"a\"\nsource = \"sparse+https://c.example/index/\"\n",
            ),
            (
                "composer.lock",
                r#"{"packages": [{"name": "v/a", "dist": {"type": "zip", "url": "https://c.example/v/a.zip"}}]}"#,
            ),
            (
                "composer.lock",
                r#"{"packages-dev": [{"name": "v/a", "notification-url": "https://c.example/downloads"}]}"#,
            ),
        ] {
            assert_eq!(told(file, text).0.len(), 1, "{file} {text}");
        }
    }

    #[test]
    fn the_usual_registry_and_what_has_its_own_address_close_nothing() {
        for (file, text, elsewhere) in [
            (
                "package-lock.json",
                r#"{"packages": {"": {"name": "own", "dependencies": {"x": "https://cdn.example/x.tgz"}}, "node_modules/x": {"resolved": "https://cdn.example/x.tgz"}, "node_modules/a": {"resolved": "https://registry.npmjs.org/a/-/a-1.tgz", "funding": {"url": "https://a.example"}}, "node_modules/l": {"resolved": "packages/l", "link": true}, "node_modules/g": {"resolved": "git+ssh://git@h.example/g.git#a"}}}"#,
                vec!["g", "l", "own", "x"],
            ),
            (
                "package-lock.json",
                r#"{"dependencies": {"x": {"version": "https://cdn.example/x.tgz"}, "a": {"version": "1.0.0", "resolved": "https://registry.yarnpkg.com/a/-/a-1.tgz"}}}"#,
                vec!["x"],
            ),
            (
                "yarn.lock",
                "# yarn lockfile v1\n\na@^1:\n  resolved \"https://registry.yarnpkg.com/a/-/a-1.tgz#aa\"\n\n\"x@https://cdn.example/x.tgz\":\n  resolved \"https://cdn.example/x.tgz#aa\"\n\n\"@s/g@u/g\":\n  resolved \"https://codeload.github.com/u/g/tar.gz/aa\"\n",
                vec!["@s/g", "x"],
            ),
            (
                "yarn.lock",
                "__metadata:\n  version: 8\n\n\"a@npm:^1\":\n  resolution: \"a@npm:1.0.0\"\n\n\"@s/w@workspace:w\":\n  resolution: \"@s/w@workspace:w\"\n",
                vec!["@s/w"],
            ),
            (
                "pnpm-lock.yaml",
                "lockfileVersion: '9.0'\npackages:\n  '@s/a@1.0.0':\n    resolution: {integrity: x}\n  x@https://cdn.example/x.tgz:\n    resolution: {tarball: https://cdn.example/x.tgz}\n",
                vec!["x"],
            ),
            (
                "pnpm-lock.yaml",
                "lockfileVersion: 5.4\npackages:\n  /a/1.0.0:\n    resolution: {integrity: x}\n  github.com/u/g/aa:\n    resolution: {tarball: https://codeload.github.com/u/g/tar.gz/aa}\n",
                vec!["github.com/u/g/aa"],
            ),
            (
                "bun.lock",
                "{\n  \"lockfileVersion\": 1,\n  \"packages\": {\n    \"a\": [\"a@1.0.0\", \"\", {}, \"x\"],\n    \"@s/w\": [\"@s/w@workspace:w\"],\n  }\n}",
                vec!["@s/w"],
            ),
            (
                "uv.lock",
                "[[package]]\nname = \"a\"\nsource = { registry = \"https://pypi.org/simple\" }\nwheels = [{ url = \"https://files.pythonhosted.org/a.whl\" }]\n[[package]]\nname = \"own\"\nsource = { editable = \".\" }\n",
                vec!["own"],
            ),
            (
                "poetry.lock",
                "[[package]]\nname = \"a\"\nfiles = [{ file = \"a.whl\" }]\n[[package]]\nname = \"g\"\n[package.source]\ntype = \"git\"\nurl = \"https://h.example/g\"\n",
                vec!["g"],
            ),
            (
                "Pipfile.lock",
                r#"{"_meta": {"sources": [{"url": "https://pypi.org/simple"}]}}"#,
                vec![],
            ),
            (
                "Cargo.lock",
                "[[package]]\nname = \"a\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\n[[package]]\nname = \"own\"\n",
                vec!["own"],
            ),
            (
                "composer.lock",
                r#"{"packages": [{"name": "v/a", "notification-url": "https://packagist.org/downloads/", "homepage": "https://a.example"}, {"name": "v/g", "dist": {"type": "zip", "url": "https://api.github.com/repos/v/g/zipball/a"}}]}"#,
                vec!["v/g"],
            ),
            ("yarn.lock", "\n", vec![]),
        ] {
            let (others, found) = told(file, text);
            assert_eq!(
                (others.len(), found),
                (0, elsewhere.iter().map(|one| one.to_string()).collect()),
                "{file} {text}"
            );
        }
    }

    #[test]
    fn what_is_not_a_lockfile_cannot_be_read() {
        for file in [
            "package-lock.json",
            "yarn.lock",
            "pnpm-lock.yaml",
            "bun.lock",
            "bun.lockb",
            "uv.lock",
            "Pipfile.lock",
            "Cargo.lock",
            "composer.lock",
        ] {
            for text in ["<<<<<<< HEAD\n", "[1, 2]x", "\u{1}x"] {
                assert!(Lock::of(file).unwrap().read(text.as_bytes()).is_none(), "{file} {text}");
            }
            assert!(Lock::of(file).unwrap().read(b"\xff\xfe").is_none(), "{file}");
        }
        let long = format!("lockfileVersion: 9\npackages:\n  {}/x:\n", "a.".repeat(5000));
        let long = long + &"    tarball: https://n.example/x\n".repeat(3);
        let found = Lock::Pnpm.read(long.as_bytes()).unwrap();
        assert_eq!((found.others.len(), found.elsewhere.len()), (1, 1));
        let deep = format!("{{\"dependencies\": {}1{}}}", "[".repeat(1000), "]".repeat(1000));
        assert!(Lock::Npm.read(deep.as_bytes()).is_none());
    }
}
