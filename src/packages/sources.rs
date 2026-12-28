use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;
use toml::de::{DeTable, DeValue};

use super::{CRATES, NPM, PACKAGIST, PYPI};
use crate::dependencies::declared::replaced_name;

const LARGEST: u64 = 4 << 20;
const LARGEST_LOCK: u64 = 32 << 20;
const OFFICIAL: [&str; 7] = [
    "registry.npmjs.org",
    "registry.npmjs.com",
    "registry.yarnpkg.com",
    "pypi.org",
    "pypi.python.org",
    "files.pythonhosted.org",
    "index.crates.io",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    pub closed: BTreeSet<&'static str>,
    pub scopes: BTreeSet<String>,
    pub elsewhere: BTreeMap<&'static str, BTreeSet<String>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Rc,
    Yarn,
    Bun,
    Pnpm,
    Package,
    NpmLock,
    Pip,
    Uv,
    Project,
    Pipfile,
    Cargo,
    Composer,
}

impl Form {
    fn of(path: &Path) -> Option<Self> {
        let name = path.file_name()?.to_str()?;
        let folder = path.parent().and_then(Path::file_name).unwrap_or_default();
        Some(match name {
            ".npmrc" | "npmrc" | ".yarnrc" => Self::Rc,
            "rc" if folder == "pnpm" || folder == "config" => Self::Rc,
            ".yarnrc.yml" => Self::Yarn,
            "bunfig.toml" | ".bunfig.toml" => Self::Bun,
            "pnpm-workspace.yaml" => Self::Pnpm,
            "package.json" => Self::Package,
            "package-lock.json" | "npm-shrinkwrap.json" => Self::NpmLock,
            "pip.conf" | "pip.ini" | "setup.cfg" => Self::Pip,
            "uv.toml" => Self::Uv,
            "pyproject.toml" => Self::Project,
            "Pipfile" => Self::Pipfile,
            "config" | "config.toml" if folder == ".cargo" => Self::Cargo,
            "composer.json" => Self::Composer,
            "config.json" if folder.to_string_lossy().to_lowercase().contains("composer") => {
                Self::Composer
            }
            _ if name.contains("requirements") || folder == "requirements" => {
                [".txt", ".in"].iter().any(|end| name.ends_with(end)).then_some(Self::Pip)?
            }
            _ => return None,
        })
    }

    fn ecosystem(self) -> &'static str {
        match self {
            Self::Rc | Self::Yarn | Self::Bun | Self::Pnpm | Self::Package | Self::NpmLock => NPM,
            Self::Pip | Self::Uv | Self::Project | Self::Pipfile => PYPI,
            Self::Cargo => CRATES,
            Self::Composer => PACKAGIST,
        }
    }

    fn largest(self) -> u64 {
        if self == Self::NpmLock { LARGEST_LOCK } else { LARGEST }
    }
}

pub fn matters(path: &Path) -> bool {
    Form::of(path).is_some()
}

impl Sources {
    pub fn look_at(&mut self, path: &Path) {
        let Some(form) = Form::of(path) else { return };
        self.look_as(path, form);
    }

    pub fn look_around(&mut self, folder: &Path) {
        let names = [
            ".npmrc",
            ".yarnrc",
            ".yarnrc.yml",
            "bunfig.toml",
            "pnpm-workspace.yaml",
            "uv.toml",
            "pyproject.toml",
            ".cargo/config.toml",
            ".cargo/config",
        ];
        for folder in folder.ancestors() {
            names.iter().for_each(|name| self.look_at(&folder.join(name)));
        }
    }

    fn look_as(&mut self, path: &Path, form: Form) {
        match read(path, form.largest()) {
            Ok(None) => {}
            Ok(Some(bytes)) => self.read(&String::from_utf8_lossy(&bytes), form),
            Err(()) => self.close(form.ecosystem()),
        }
    }

    pub fn look_at_text(&mut self, path: &Path, bytes: &[u8]) {
        if let Some(form) = Form::of(path) {
            self.read(&String::from_utf8_lossy(bytes), form);
        }
    }

    pub fn look_at_home(&mut self, home: &Path) {
        for place in [
            ".npmrc",
            ".yarnrc",
            ".yarnrc.yml",
            ".bunfig.toml",
            ".config/pnpm/rc",
            "Library/Preferences/pnpm/rc",
            "AppData/Local/pnpm/config/rc",
            ".pip/pip.conf",
            "pip/pip.ini",
            ".config/pip/pip.conf",
            "Library/Application Support/pip/pip.conf",
            "AppData/Roaming/pip/pip.ini",
            ".config/uv/uv.toml",
            "AppData/Roaming/uv/uv.toml",
            ".cargo/config.toml",
            ".cargo/config",
            ".composer/config.json",
            ".config/composer/config.json",
            "AppData/Roaming/Composer/config.json",
        ] {
            self.look_at(&home.join(place));
        }
    }

    pub fn look_at_system(&mut self) {
        for place in ["/etc/npmrc", "/usr/etc/npmrc", "/usr/local/etc/npmrc"] {
            self.look_as(Path::new(place), Form::Rc);
        }
        for place in ["/etc/pip.conf", "/etc/xdg/pip/pip.conf"] {
            self.look_as(Path::new(place), Form::Pip);
        }
        self.look_as(Path::new("/etc/uv/uv.toml"), Form::Uv);
        self.look_at_variables(env::vars_os().filter_map(|(name, value)| {
            Some((name.into_string().ok()?, value.to_string_lossy().into_owned()))
        }));
    }

    pub fn look_at_variables(&mut self, all: impl IntoIterator<Item = (String, String)>) {
        for (name, value) in all.into_iter().filter(|(_, value)| !value.trim().is_empty()) {
            let name = name.to_uppercase();
            let place = |rest: &str| PathBuf::from(&value).join(rest);
            match &name[..] {
                "NPM_CONFIG_USERCONFIG" | "NPM_CONFIG_GLOBALCONFIG" => {
                    self.look_as(Path::new(&value), Form::Rc);
                }
                "NPM_CONFIG_REGISTRY"
                | "YARN_REGISTRY"
                | "YARN_NPM_REGISTRY_SERVER"
                | "BUN_CONFIG_REGISTRY" => self.check(NPM, &value),
                "PIP_CONFIG_FILE" => self.look_as(Path::new(&value), Form::Pip),
                "UV_CONFIG_FILE" => self.look_as(Path::new(&value), Form::Uv),
                "PIP_INDEX_URL"
                | "PIP_EXTRA_INDEX_URL"
                | "UV_INDEX"
                | "UV_DEFAULT_INDEX"
                | "UV_INDEX_URL"
                | "UV_EXTRA_INDEX_URL" => {
                    for one in value.split_whitespace() {
                        let named = one.split_once('=').filter(|(name, _)| !name.contains(':'));
                        self.check(PYPI, named.map_or(one, |(_, address)| address));
                    }
                }
                "PIP_FIND_LINKS" | "UV_FIND_LINKS" | "PIP_NO_INDEX" | "UV_NO_INDEX" => {
                    self.close(PYPI);
                }
                "XDG_CONFIG_HOME" => {
                    self.look_as(&place("pip/pip.conf"), Form::Pip);
                    self.look_as(&place("uv/uv.toml"), Form::Uv);
                    self.look_as(&place("pnpm/rc"), Form::Rc);
                    self.look_as(&place("composer/config.json"), Form::Composer);
                }
                "CARGO_HOME" => {
                    self.look_as(&place("config.toml"), Form::Cargo);
                    self.look_as(&place("config"), Form::Cargo);
                }
                "COMPOSER_HOME" => self.look_as(&place("config.json"), Form::Composer),
                "COMPOSER" => self.look_as(Path::new(&value), Form::Composer),
                _ if name.starts_with("CARGO_SOURCE_") => self.close(CRATES),
                _ if name.starts_with("NPM_CONFIG_@") && name.ends_with(":REGISTRY") => {
                    self.close(NPM);
                }
                _ => {}
            }
        }
    }

    fn close(&mut self, ecosystem: &'static str) {
        self.closed.insert(ecosystem);
    }

    fn check(&mut self, ecosystem: &'static str, address: &str) {
        if !is_official(address) {
            self.close(ecosystem);
        }
    }

    fn add(&mut self, ecosystem: &'static str, name: &str) {
        self.elsewhere.entry(ecosystem).or_default().insert(name.to_string());
    }

    fn read(&mut self, text: &str, form: Form) {
        let text = text.trim_start_matches('\u{feff}');
        let lines = || text.lines().map(str::trim).filter(|line| !line.starts_with(['#', ';']));
        match form {
            Form::Rc => {
                for line in lines() {
                    let end = line.find(|c: char| c == '=' || c.is_whitespace());
                    let (key, value) = line.split_at(end.unwrap_or(line.len()));
                    let key = key.trim_matches('"').to_lowercase();
                    let value = value.trim_start_matches(|c: char| c == '=' || c.is_whitespace());
                    match key.strip_suffix(":registry") {
                        Some(scope) if !is_official(value) => {
                            self.scopes.insert(scope.to_string());
                        }
                        None if key == "registry" => self.check(NPM, value),
                        _ => {}
                    }
                }
            }
            Form::Yarn => {
                for line in lines().filter(|line| line.contains("npmRegistryServer")) {
                    let value = line.split_once(':').map_or("", |(_, value)| value);
                    self.check(NPM, value);
                }
            }
            Form::Pnpm => self.pnpm(text),
            Form::Pip => {
                if lines().any(is_closed_by_pip) {
                    self.close(PYPI);
                }
            }
            Form::Package | Form::NpmLock | Form::Composer => match serde_json::from_str(text) {
                Ok(value) => self.json(&value, form),
                Err(_) if form == Form::Composer => self.close(PACKAGIST),
                Err(_) => {}
            },
            Form::Bun | Form::Uv | Form::Project | Form::Pipfile | Form::Cargo => {
                match DeTable::parse(text) {
                    Ok(table) => self.toml(table.get_ref(), form),
                    Err(_) => self.close(form.ecosystem()),
                }
            }
        }
    }

    fn pnpm(&mut self, text: &str) {
        let mut registries = false;
        for line in text.lines().filter(|line| !line.trim_start().starts_with('#')) {
            let Some((key, value)) = line.split_once(": ").or(line.trim_end().split_once(':'))
            else {
                continue;
            };
            let is_inside = key.starts_with([' ', '\t']);
            let key = key.trim().trim_matches(['"', '\'']);
            let value = value.trim().trim_matches(['"', '\'']);
            if !is_inside {
                registries = key.starts_with("registr");
            }
            if registries && (is_inside || !value.is_empty()) {
                self.check(NPM, value);
            } else if value.contains([':', '/']) {
                self.add(NPM, replaced_name(key));
            }
        }
    }

    fn json(&mut self, value: &Value, form: Form) {
        match form {
            Form::Package => {
                if let Some(address) = value["publishConfig"]["registry"].as_str() {
                    self.check(NPM, address);
                }
            }
            Form::NpmLock => {
                for (place, entry) in value["packages"].as_object().into_iter().flatten() {
                    let Some((_, name)) = place.rsplit_once("node_modules/") else { continue };
                    let from = entry["resolved"].as_str();
                    let is_other = from.is_some_and(|from| !is_official(from));
                    if is_other || entry["link"] == true {
                        self.add(NPM, entry["name"].as_str().unwrap_or(name));
                    }
                }
            }
            _ => {
                let lists = [&value["repositories"], &value["config"]["repositories"]];
                let is_empty = |list: &Value| match list {
                    Value::Null => true,
                    Value::Array(list) => list.is_empty(),
                    Value::Object(list) => list.is_empty(),
                    _ => false,
                };
                if !lists.into_iter().all(is_empty) {
                    self.close(PACKAGIST);
                }
            }
        }
    }

    fn toml(&mut self, table: &DeTable, form: Form) {
        let inside = |path: &[&str]| {
            let start = table.get(path[0]).map(|one| one.get_ref());
            path[1..].iter().try_fold(start?, |value, key| Some(value.get(*key)?.get_ref()))
        };
        match form {
            Form::Bun => {
                let address = |value: &DeValue| {
                    let url = value.get("url").and_then(|url| url.get_ref().as_str());
                    value.as_str().or(url).unwrap_or_default().to_string()
                };
                if let Some(registry) = inside(&["install", "registry"]) {
                    self.check(NPM, &address(registry));
                }
                let scopes = inside(&["install", "scopes"]).and_then(DeValue::as_table);
                for (scope, value) in scopes.into_iter().flatten() {
                    if !is_official(&address(value.get_ref())) {
                        let scope = scope.get_ref().trim_start_matches('@').to_lowercase();
                        self.scopes.insert(format!("@{scope}"));
                    }
                }
            }
            Form::Uv => self.uv(table),
            Form::Project => {
                if let Some(uv) = inside(&["tool", "uv"]).and_then(DeValue::as_table) {
                    self.uv(uv);
                }
                for path in [["tool", "poetry", "source"], ["tool", "pdm", "source"]] {
                    inside(&path).into_iter().for_each(|list| self.listed(list));
                }
            }
            Form::Pipfile => inside(&["source"]).into_iter().for_each(|list| self.listed(list)),
            _ => {
                if table.contains_key("source") || table.contains_key("paths") {
                    self.close(CRATES);
                }
                let sources = inside(&["patch"]).and_then(DeValue::as_table);
                for (_, source) in sources.into_iter().flatten() {
                    let names = source.get_ref().as_table().into_iter().flatten();
                    for (name, value) in names {
                        let real = value.get_ref().get("package");
                        let real = real.and_then(|real| real.get_ref().as_str());
                        self.add(CRATES, real.unwrap_or(name.get_ref()));
                    }
                }
            }
        }
    }

    fn uv(&mut self, table: &DeTable) {
        let pip = table.get("pip").and_then(|pip| pip.get_ref().as_table());
        for table in [Some(table), pip].into_iter().flatten() {
            for key in ["index", "index-url", "extra-index-url"] {
                table.get(key).into_iter().for_each(|one| self.listed(one.get_ref()));
            }
            if table.contains_key("find-links") || table.contains_key("no-index") {
                self.close(PYPI);
            }
        }
    }

    fn listed(&mut self, value: &DeValue) {
        match value {
            DeValue::Array(list) => list.iter().for_each(|one| self.listed(one.get_ref())),
            DeValue::Table(one) => {
                let name = one.get("name").and_then(|name| name.get_ref().as_str());
                let is_usual = name.is_some_and(|name| name.eq_ignore_ascii_case("pypi"));
                match one.get("url").and_then(|url| url.get_ref().as_str()) {
                    Some(address) => self.check(PYPI, address),
                    None if is_usual => {}
                    None => self.close(PYPI),
                }
            }
            other => self.check(PYPI, other.as_str().unwrap_or_default()),
        }
    }
}

pub fn bytes(path: &Path) -> Option<Vec<u8>> {
    read(path, LARGEST).ok()?
}

fn read(path: &Path, largest: u64) -> Result<Option<Vec<u8>>, ()> {
    let found = match fs::metadata(path) {
        Ok(found) => found,
        Err(_) if path.symlink_metadata().is_err() => return Ok(None),
        Err(_) => return Err(()),
    };
    if found.is_dir() {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    let file = found.is_file().then_some(path).and_then(|path| File::open(path).ok());
    file.ok_or(())?.take(largest + 1).read_to_end(&mut bytes).map_err(drop)?;
    if bytes.len() as u64 > largest { Err(()) } else { Ok(Some(bytes)) }
}

pub fn is_official(address: &str) -> bool {
    let address = address.trim().trim_matches(['"', '\'']);
    let Some((scheme, rest)) = address.split_once("://") else { return false };
    let host = rest.split(['/', '?', '#', '\\']).next().unwrap_or_default();
    let host = host.rsplit('@').next().unwrap_or_default().to_lowercase();
    let host = host.strip_suffix(":443").unwrap_or(&host);
    ["https", "http"].contains(&scheme) && OFFICIAL.contains(&host)
}

fn is_closed_by_pip(line: &str) -> bool {
    let end = line.find(|c: char| c == '=' || c.is_whitespace()).unwrap_or(line.len());
    let (key, rest) = line.split_at(end);
    if rest.trim_start().starts_with("==") {
        return false;
    }
    let is_option = key.starts_with('-');
    let key = key.trim_start_matches('-').to_lowercase().replace('_', "-");
    match &key[..] {
        "find-links" | "no-index" => true,
        "f" if is_option => true,
        "index-url" | "extra-index-url" | "index" => has_another(rest),
        "i" if is_option => has_another(rest),
        _ => line.starts_with("http") && has_another(line),
    }
}

fn has_another(addresses: &str) -> bool {
    let addresses = addresses.trim_start_matches(|c: char| c == '=' || c.is_whitespace());
    !addresses.split_whitespace().all(is_official)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seen(path: &str, text: &str) -> Sources {
        let mut sources = Sources::default();
        assert!(matters(Path::new(path)), "{path}");
        sources.look_at_text(Path::new(path), text.as_bytes());
        sources
    }

    #[test]
    fn only_the_official_addresses_are_official() {
        for address in [
            "https://registry.npmjs.org/",
            "\"https://registry.yarnpkg.com\"",
            "https://pypi.org/simple",
            "https://me:secret@pypi.org:443/simple",
        ] {
            assert!(is_official(address), "{address}");
        }
        for address in [
            "",
            "registry.npmjs.org",
            "https://registry.npmjs.org.evil.example/",
            "https://registry.npmjs.org@evil.example/",
            "https://evil.example/registry.npmjs.org",
            "https://evil.example\\@registry.npmjs.org",
            "${REGISTRY}",
            "file:///srv/npm",
            "https://pypi.org:8443/simple",
        ] {
            assert!(!is_official(address), "{address}");
        }
    }

    #[test]
    fn another_registry_closes_its_ecosystem() {
        for (path, text, ecosystem) in [
            (".npmrc", "registry=https://npm.example/", NPM),
            (".npmrc", "registry = ${REGISTRY}", NPM),
            (".yarnrc", "registry \"https://npm.example\"", NPM),
            (".yarnrc.yml", "npmScopes:\n  a:\n    npmRegistryServer: \"https://n.example\"", NPM),
            ("bunfig.toml", "[install]\nregistry = { url = \"https://n.example\" }", NPM),
            ("bunfig.toml", "[broken", NPM),
            ("pnpm-workspace.yaml", "registries:\n  default: https://n.example/", NPM),
            ("package.json", r#"{"publishConfig": {"registry": "https://n.example"}}"#, NPM),
            ("pip.conf", "[global]\nindex-url = https://p.example/simple", PYPI),
            ("pip.conf", "[global]\nextra-index-url =\n  https://p.example/simple", PYPI),
            ("requirements.txt", "--extra-index-url https://p.example/simple\na==1", PYPI),
            ("requirements.txt", "-i https://p.example/simple", PYPI),
            ("requirements/dev.txt", "--find-links ./wheels", PYPI),
            ("uv.toml", "[[index]]\nname = \"x\"\nurl = \"https://p.example\"", PYPI),
            ("pyproject.toml", "[tool.uv]\nindex-url = \"https://p.example\"", PYPI),
            ("pyproject.toml", "[[tool.uv.index]]\nurl = \"https://p.example\"", PYPI),
            ("pyproject.toml", "[[tool.poetry.source]]\nname = \"company\"", PYPI),
            ("Pipfile", "[[source]]\nurl = \"https://p.example\"", PYPI),
            (".cargo/config.toml", "[source.crates-io]\nreplace-with = \"x\"", CRATES),
            ("composer.json", r#"{"repositories": [{"type": "vcs", "url": "x"}]}"#, PACKAGIST),
            ("composer.json", r#"{"repositories": {"packagist.org": false}}"#, PACKAGIST),
        ] {
            assert_eq!(seen(path, text).closed, BTreeSet::from([ecosystem]), "{path} {text}");
        }
    }

    #[test]
    fn the_usual_registry_closes_nothing() {
        for (path, text) in [
            (".npmrc", "; registry=https://npm.example\nregistry=https://registry.npmjs.org/\na=b"),
            (".yarnrc.yml", "nodeLinker: node-modules"),
            ("pnpm-workspace.yaml", "packages:\n  - \"a/*\"\ncatalog:\n  react: ^19.0.0"),
            ("package.json", "{ broken"),
            ("pip.conf", "[global]\ntimeout = 60\nindex-url = https://pypi.org/simple"),
            ("requirements.txt", "index==1\nf==2\nno-index-thing==1"),
            ("Pipfile", "[[source]]\nurl = \"https://pypi.org/simple\"\nname = \"pypi\""),
            ("pyproject.toml", "[[tool.poetry.source]]\nname = \"PyPI\""),
            (".cargo/config.toml", "[registries.company]\nindex = \"x\""),
            ("composer.json", r#"{"repositories": []}"#),
        ] {
            assert_eq!(seen(path, text), Sources::default(), "{path} {text}");
        }
    }

    #[test]
    fn scopes_and_packages_with_their_own_place_are_known() {
        let rc = seen(
            ".npmrc",
            "@Types:registry=https://n.example\n@a:registry=https://registry.npmjs.org",
        );
        assert_eq!((rc.closed.len(), rc.scopes), (0, BTreeSet::from(["@types".to_string()])));
        let bun = seen("bunfig.toml", "[install.scopes]\ntypes = \"https://n.example\"");
        assert_eq!(bun.scopes, BTreeSet::from(["@types".to_string()]));
        let names =
            |sources: Sources| sources.elsewhere.into_values().flatten().collect::<Vec<_>>();
        let lock = r#"{"packages": {"node_modules/a": {"resolved": "https://n.example/a.tgz"},
            "node_modules/b": {"resolved": "https://registry.npmjs.org/b.tgz"},
            "node_modules/@s/c": {"resolved": "packages/c", "link": true}}}"#;
        assert_eq!(names(seen("package-lock.json", lock)), ["@s/c", "a"]);
        let pnpm = "overrides:\n  \"a>b\": \"file:../b\"\n  c: ^1\n";
        assert_eq!(names(seen("pnpm-workspace.yaml", pnpm)), ["b"]);
        let cargo = "[patch.crates-io]\nx = { package = \"y\", path = \"y\" }";
        assert_eq!(names(seen(".cargo/config.toml", cargo)), ["y"]);
    }

    #[test]
    fn the_variables_of_the_person_count() {
        let of = |name: &str, value: &str| {
            let mut sources = Sources::default();
            sources.look_at_variables([(name.to_string(), value.to_string())]);
            sources.closed.into_iter().collect::<Vec<_>>()
        };
        for (name, value, ecosystem) in [
            ("npm_config_registry", "https://n.example", NPM),
            ("PIP_INDEX_URL", "https://p.example", PYPI),
            ("UV_INDEX", "https://pypi.org/simple x=https://p.example", PYPI),
            ("PIP_NO_INDEX", "1", PYPI),
            ("CARGO_SOURCE_CRATES_IO_REPLACE_WITH", "x", CRATES),
        ] {
            assert_eq!(of(name, value), [ecosystem], "{name}");
        }
        assert!(of("PIP_INDEX_URL", "https://pypi.org/simple").is_empty());
        assert!(of("UV_INDEX", "x=https://pypi.org/simple").is_empty());
        assert!(of("PATH", "https://n.example").is_empty() && of("PIP_NO_INDEX", " ").is_empty());
    }

    #[test]
    fn settings_that_cannot_be_read_close_their_ecosystem() {
        let folder = tempfile::TempDir::new().unwrap();
        fs::write(folder.path().join(".npmrc"), "x".repeat(LARGEST as usize + 1)).unwrap();
        let mut sources = Sources::default();
        sources.look_at_home(folder.path());
        assert_eq!(sources.closed, BTreeSet::from([NPM]));
    }
}
