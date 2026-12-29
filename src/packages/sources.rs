use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::fs::{self, File};
use std::io::Read;
use std::path::{Path, PathBuf};

use serde_json::Value;
use toml::de::{DeTable, DeValue};

use super::locks::Lock;
use super::{CRATES, NPM, PACKAGIST, PYPI, setup};
use crate::dependencies::declared::replaced_name;

const LARGEST: u64 = 4 << 20;
const LARGEST_LOCK: u64 = 32 << 20;
const LARGEST_SEEN: u64 = 10 << 20;
const MOST_READ: u64 = 512 << 20;
const MOST_REPOSITORIES: usize = 200;
const MOST_FOLDERS: usize = 2000;
const LOCKS: [&str; 13] = [
    "package-lock.json",
    "npm-shrinkwrap.json",
    "yarn.lock",
    "pnpm-lock.yaml",
    "bun.lock",
    "bun.lockb",
    "uv.lock",
    "poetry.lock",
    "pdm.lock",
    "pylock.toml",
    "Pipfile.lock",
    "Cargo.lock",
    "composer.lock",
];
const OFFICIAL: [&str; 10] = [
    "registry.npmjs.org",
    "registry.npmjs.com",
    "registry.yarnpkg.com",
    "pypi.org",
    "pypi.python.org",
    "files.pythonhosted.org",
    "index.crates.io",
    "static.crates.io",
    "packagist.org",
    "repo.packagist.org",
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Sources {
    pub closed: BTreeSet<&'static str>,
    pub unread: BTreeSet<&'static str>,
    pub scopes: BTreeSet<String>,
    pub elsewhere: BTreeMap<&'static str, BTreeSet<String>>,
    pub catalogs: BTreeMap<String, Vec<String>>,
    vendors: Vec<String>,
    others: BTreeMap<&'static str, BTreeSet<String>>,
    repositories: BTreeSet<String>,
    provided: BTreeMap<String, BTreeSet<String>>,
    read: u64,
    listed: usize,
    seen: BTreeSet<PathBuf>,
    accepted: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Form {
    Rc,
    Yarn,
    Bun,
    Pnpm,
    Package,
    Lock(Lock),
    Setup,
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
            "setup.py" => Self::Setup,
            "pip.conf" | "pip.ini" | "setup.cfg" => Self::Pip,
            "uv.toml" => Self::Uv,
            "pyproject.toml" => Self::Project,
            "Pipfile" => Self::Pipfile,
            "config" | "config.toml" if folder == ".cargo" => Self::Cargo,
            "composer.json" => Self::Composer,
            "config.json" if folder.to_string_lossy().to_lowercase().contains("composer") => {
                Self::Composer
            }
            _ if (name.contains("requirements") || folder == "requirements")
                && [".txt", ".in"].iter().any(|end| name.ends_with(end)) =>
            {
                Self::Pip
            }
            _ => Self::Lock(Lock::of(name)?),
        })
    }

    fn ecosystem(self) -> &'static str {
        match self {
            Self::Rc | Self::Yarn | Self::Bun | Self::Pnpm | Self::Package => NPM,
            Self::Lock(lock) => lock.ecosystem(),
            Self::Setup | Self::Pip | Self::Uv | Self::Project | Self::Pipfile => PYPI,
            Self::Cargo => CRATES,
            Self::Composer => PACKAGIST,
        }
    }

    fn largest(self) -> u64 {
        if matches!(self, Self::Lock(_)) { LARGEST_LOCK } else { LARGEST }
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

    pub fn look_at_locks(&mut self, folder: &Path) {
        LOCKS.iter().for_each(|name| self.look_at(&folder.join(name)));
    }

    fn look_as(&mut self, path: &Path, form: Form) {
        if matches!(form, Form::Lock(_)) && !self.seen.insert(path.to_path_buf()) {
            return;
        }
        let largest = form.largest().min(MOST_READ.saturating_sub(self.read));
        match read(path, largest) {
            Ok(None) => {}
            Ok(Some(bytes)) => {
                self.read += bytes.len() as u64;
                self.read(&bytes, form, path);
            }
            Err(()) => _ = self.unread.insert(form.ecosystem()),
        }
    }

    pub fn look_at_text(&mut self, path: &Path, bytes: &[u8], is_accepted: bool) {
        if let Some(form) = Form::of(path) {
            self.accepted = is_accepted;
            self.read(bytes, form, path);
            self.accepted = false;
        }
    }

    pub fn look_at_known(&mut self, path: &Path, is_accepted: bool) {
        let is_visible = || path.metadata().is_ok_and(|one| one.len() <= LARGEST_SEEN);
        self.accepted = is_accepted && is_visible();
        self.look_at(path);
        self.accepted = false;
    }

    pub fn is_missing(&mut self, path: &Path) {
        if let Some(form) = Form::of(path) {
            self.unread.insert(form.ecosystem());
        }
    }

    pub fn settle(&mut self) {
        for (ecosystem, names) in std::mem::take(&mut self.others) {
            let is_told = |name: &String| {
                let scope = name.split_once('/').map(|(scope, _)| scope.to_lowercase());
                ecosystem == NPM && scope.is_some_and(|scope| self.scopes.contains(&scope))
            };
            if !names.iter().all(is_told) {
                self.closed.insert(ecosystem);
            }
        }
        for address in std::mem::take(&mut self.repositories) {
            match self.provided.get(&address).cloned() {
                Some(names) => names.iter().for_each(|name| self.add(PACKAGIST, name)),
                None => self.close(PACKAGIST),
            }
        }
    }

    pub fn has_elsewhere(&self, ecosystem: &str, name: &str) -> bool {
        self.elsewhere.get(ecosystem).is_some_and(|names| names.contains(&key(ecosystem, name)))
    }

    pub fn may_provide(&self, name: &str) -> bool {
        let name = name.to_lowercase();
        self.vendors.iter().any(|pattern| fits(pattern, &name))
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

    pub fn add(&mut self, ecosystem: &'static str, name: &str) {
        let name = key(ecosystem, name);
        self.elsewhere.entry(ecosystem).or_default().insert(name);
    }

    fn read(&mut self, bytes: &[u8], form: Form, path: &Path) {
        if let Form::Lock(lock) = form {
            return self.lock(lock, bytes);
        }
        let text = String::from_utf8_lossy(bytes);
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
                self.pnpm(text, false);
            }
            Form::Pnpm => self.pnpm(text, true),
            Form::Lock(_) => {}
            Form::Setup => {
                let named = setup::script(text);
                named.names.iter().for_each(|name| self.add(PYPI, name));
                if named.is_unclear {
                    self.unread.insert(PYPI);
                }
            }
            Form::Pip => {
                if path.ends_with("setup.cfg")
                    && let Some(name) = setup::settings(text)
                {
                    self.add(PYPI, &name);
                }
                if lines().any(is_closed_by_pip) {
                    self.close(PYPI);
                }
            }
            Form::Package | Form::Composer => match serde_json::from_str(text) {
                Ok(value) if form == Form::Composer => self.composer(&value, path),
                Ok(value) => self.package(&value),
                Err(_) if form == Form::Composer => _ = self.unread.insert(PACKAGIST),
                Err(_) => {}
            },
            Form::Bun | Form::Uv | Form::Project | Form::Pipfile | Form::Cargo => {
                match DeTable::parse(text) {
                    Ok(table) => self.toml(table.get_ref(), form),
                    Err(_) => _ = self.unread.insert(form.ecosystem()),
                }
            }
        }
    }

    fn lock(&mut self, lock: Lock, bytes: &[u8]) {
        let ecosystem = lock.ecosystem();
        let Some(told) = lock.read(bytes) else {
            self.unread.insert(ecosystem);
            return;
        };
        told.elsewhere.iter().for_each(|name| self.add(ecosystem, name));
        self.others.entry(ecosystem).or_default().extend(told.others);
        for (address, name) in told.repositories.into_iter().filter(|_| self.accepted) {
            self.provided.entry(repository(&address)).or_default().insert(name);
        }
    }

    fn pnpm(&mut self, text: &str, is_whole: bool) {
        let (mut registries, mut catalogs) = (false, false);
        for line in text.lines().filter(|line| !line.trim_start().starts_with('#')) {
            let line = line.split(" #").next().unwrap_or_default();
            let Some((key, value)) = line.split_once(": ").or(line.trim_end().split_once(':'))
            else {
                continue;
            };
            let is_inside = key.starts_with([' ', '\t']);
            let key = key.trim().trim_matches(['"', '\'']);
            let value = value.trim().trim_matches(['"', '\'']);
            if !is_inside {
                registries = key.starts_with("registr");
                catalogs = ["catalog", "catalogs"].contains(&key);
            }
            if catalogs && is_inside {
                if !value.is_empty() {
                    self.catalogs.entry(key.to_string()).or_default().push(value.to_string());
                }
            } else if registries && is_whole && (is_inside || !value.is_empty()) {
                self.check(NPM, value);
            } else if is_whole && value.contains([':', '/']) {
                self.add(NPM, replaced_name(key));
            }
        }
    }

    fn package(&mut self, value: &Value) {
        if let Some(address) = value["publishConfig"]["registry"].as_str() {
            self.check(NPM, address);
        }
        for place in [value, &value["workspaces"]] {
            let several = place["catalogs"].as_object().into_iter().flat_map(|all| all.values());
            for catalog in several.chain([&place["catalog"]]) {
                for (name, wanted) in catalog.as_object().into_iter().flatten() {
                    let wanted = wanted.as_str().unwrap_or_default().to_string();
                    self.catalogs.entry(name.clone()).or_default().push(wanted);
                }
            }
        }
    }

    fn composer(&mut self, value: &Value, path: &Path) {
        for (name, _) in value["replace"].as_object().into_iter().flatten() {
            self.add(PACKAGIST, name);
        }
        for list in [&value["repositories"], &value["config"]["repositories"]] {
            match list {
                Value::Null => {}
                Value::Array(list) => list.iter().for_each(|one| match one.as_object() {
                    Some(only) if only.len() == 1 && only.values().all(Value::is_boolean) => {
                        self.close(PACKAGIST);
                    }
                    _ => self.repository(one, path),
                }),
                Value::Object(list) => list.values().for_each(|one| self.repository(one, path)),
                _ => self.close(PACKAGIST),
            }
        }
    }

    fn repository(&mut self, one: &Value, path: &Path) {
        self.listed += 1;
        if self.listed > MOST_REPOSITORIES {
            self.unread.insert(PACKAGIST);
            return;
        }
        if let Some(only) = one["only"].as_array().filter(|only| !only.is_empty()) {
            let names = only.iter().map(|name| name.as_str().unwrap_or("*").to_lowercase());
            self.vendors.extend(names);
            return;
        }
        let address = one["url"].as_str().unwrap_or_default();
        match one["type"].as_str().unwrap_or_default() {
            "composer" => self.check(PACKAGIST, address),
            "path" => match folders(path.parent().unwrap_or(path), address) {
                Some(folders) => {
                    for folder in folders {
                        let bytes = bytes(&folder.join("composer.json")).unwrap_or_default();
                        let own: Value = serde_json::from_slice(&bytes).unwrap_or_default();
                        match own["name"].as_str() {
                            Some(name) => self.add(PACKAGIST, name),
                            None => _ = self.unread.insert(PACKAGIST),
                        }
                    }
                }
                None => _ = self.unread.insert(PACKAGIST),
            },
            "package" => {
                let packages = &one["package"];
                let several = packages.as_array().map_or(std::slice::from_ref(packages), |all| all);
                for package in several {
                    match package["name"].as_str() {
                        Some(name) => self.add(PACKAGIST, name),
                        None => self.close(PACKAGIST),
                    }
                }
            }
            "vcs" | "git" | "github" | "gitlab" | "bitbucket" | "git-bitbucket" | "svn" | "hg" => {
                self.repositories.insert(repository(address));
            }
            _ => self.close(PACKAGIST),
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

fn key(ecosystem: &str, name: &str) -> String {
    let name = name.to_lowercase();
    match ecosystem {
        PYPI => name
            .split(['-', '_', '.'])
            .filter(|part| !part.is_empty())
            .collect::<Vec<_>>()
            .join("-"),
        CRATES => name.replace('_', "-"),
        _ => name,
    }
}

fn fits(pattern: &str, name: &str) -> bool {
    let mut parts = pattern.split('*');
    let first = parts.next().unwrap_or_default();
    let Some(mut rest) = name.strip_prefix(first) else { return false };
    let mut parts = parts.peekable();
    if parts.peek().is_none() {
        return rest.is_empty();
    }
    while let Some(part) = parts.next() {
        if parts.peek().is_none() {
            return rest.ends_with(part);
        }
        match rest.find(part) {
            Some(at) => rest = &rest[at + part.len()..],
            None => return false,
        }
    }
    true
}

fn repository(address: &str) -> String {
    let address = address.trim().to_lowercase();
    let address = address.split_once("://").map_or(&address[..], |(_, rest)| rest);
    let (host, path) = address.split_once(['/', ':']).unwrap_or((address, ""));
    let host = host.rsplit('@').next().unwrap_or(host);
    let path = path.trim_matches('/');
    format!("{host}/{}", path.strip_suffix(".git").unwrap_or(path))
}

fn folders(from: &Path, pattern: &str) -> Option<Vec<PathBuf>> {
    let is_plain = |part: &str| part == "*" || !part.contains(['*', '?', '[', '{', '\\', '$', '~']);
    let is_inside = !pattern.starts_with('/') && !pattern.contains(':');
    if pattern.is_empty() || !is_inside || !pattern.split('/').all(is_plain) {
        return None;
    }
    let mut found = vec![from.to_path_buf()];
    for part in pattern.split('/').filter(|part| !["", "."].contains(part)) {
        if part != "*" {
            found = found
                .into_iter()
                .map(|folder| match part {
                    ".." => folder.parent().map(Path::to_path_buf),
                    _ => Some(folder.join(part)),
                })
                .collect::<Option<_>>()?;
            continue;
        }
        let mut inner = Vec::new();
        for folder in found {
            for entry in fs::read_dir(folder).ok()?.flatten() {
                inner.push(entry.path());
                if inner.len() > MOST_FOLDERS {
                    return None;
                }
            }
        }
        found = inner;
    }
    found.retain(|folder| folder.join("composer.json").is_file());
    (!found.is_empty()).then_some(found)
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
        sources.look_at_text(Path::new(path), text.as_bytes(), false);
        sources.settle();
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
            ("composer.json", r#"{"repositories": [{"packagist.org": false}]}"#, PACKAGIST),
            ("composer.json", r#"{"repositories": [{"type": "artifact", "url": "x"}]}"#, PACKAGIST),
            (
                "composer.json",
                r#"{"repositories": {"a": {"type": "composer", "url": "https://c.example"}}}"#,
                PACKAGIST,
            ),
            (
                "yarn.lock",
                "# yarn lockfile v1\na@1:\n  resolved \"https://n.example/a.tgz\"\n",
                NPM,
            ),
            (
                "Cargo.lock",
                "[[package]]\nname = \"a\"\nsource = \"registry+https://c.example\"",
                CRATES,
            ),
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
            (
                "composer.json",
                r#"{"repositories": [{"type": "composer", "url": "https://repo.packagist.org"}]}"#,
            ),
        ] {
            assert_eq!(
                Sources { listed: 0, catalogs: BTreeMap::new(), ..seen(path, text) },
                Sources::default(),
                "{path} {text}"
            );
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
        let found = seen("package-lock.json", lock);
        assert_eq!(found.closed, BTreeSet::from([NPM]));
        assert_eq!(names(found), ["@s/c", "a"]);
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
        assert_eq!(sources.unread, BTreeSet::from([NPM]));
        for (path, text) in [("bunfig.toml", "[broken"), ("yarn.lock", "<<<<<<< a")] {
            assert_eq!(seen(path, text).unread, BTreeSet::from([NPM]), "{path}");
        }
        sources.read = MOST_READ;
        fs::write(folder.path().join("Cargo.lock"), "\n").unwrap();
        sources.look_at_locks(folder.path());
        assert!(sources.unread.contains(CRATES));
    }

    #[test]
    fn a_repository_of_composer_closes_only_what_it_can_provide() {
        let folder = tempfile::TempDir::new().unwrap();
        let place = folder.path().join("composer.json");
        for name in ["a", "b"] {
            let inner = folder.path().join("libs").join(name);
            fs::create_dir_all(&inner).unwrap();
            fs::write(inner.join("composer.json"), format!(r#"{{"name": "own/{name}"}}"#)).unwrap();
        }
        let lock = r#"{"packages": [{"name": "real/name", "source": {"type": "git",
            "url": "https://github.com/Fork/Thing.git"}, "dist": {"type": "zip",
            "url": "https://api.github.com/repos/Fork/Thing/zipball/a"}}]}"#;
        let given = |repository: &str, lock: &str, is_accepted: bool| {
            let mut sources = Sources::default();
            let text = format!(r#"{{"repositories": [{repository}]}}"#);
            sources.look_at_text(&place, text.as_bytes(), false);
            sources.look_at_text(Path::new("composer.lock"), lock.as_bytes(), is_accepted);
            sources.settle();
            sources
        };
        let of = |repository: &str, lock: &str| given(repository, lock, true);
        for address in ["git@github.com:fork/thing", "https://github.com/fork/thing.git/"] {
            let found = of(&format!(r#"{{"type": "vcs", "url": "{address}"}}"#), lock);
            assert!(found.closed.is_empty() && found.has_elsewhere(PACKAGIST, "Real/Name"));
            let found = given(&format!(r#"{{"type": "vcs", "url": "{address}"}}"#), lock, false);
            assert!(found.closed.contains(PACKAGIST));
        }
        assert!(
            of(r#"{"type": "vcs", "url": "https://github.com/fork/other"}"#, lock)
                .closed
                .contains(PACKAGIST)
        );
        let found = of(r#"{"type": "path", "url": "./libs/*"}"#, "");
        assert!(found.closed.is_empty() && found.unread.is_empty());
        assert!(found.has_elsewhere(PACKAGIST, "own/a") && found.has_elsewhere(PACKAGIST, "own/b"));
        for address in ["other/*", "/srv/x", "libs/{a,b}", "~/x", ""] {
            let found = of(&format!(r#"{{"type": "path", "url": "{address}"}}"#), "");
            assert!(found.unread.contains(PACKAGIST), "{address}");
        }
        let found = of(r#"{"type": "package", "package": {"name": "x/y"}}"#, "");
        assert!(found.closed.is_empty() && found.has_elsewhere(PACKAGIST, "x/y"));
        let found = of(
            r#"{"type": "composer", "url": "https://c.example", "only": ["mine/*", "one/two"]}"#,
            "",
        );
        assert!(found.closed.is_empty() && !found.may_provide("other/x"));
        assert!(found.may_provide("Mine/x") && found.may_provide("one/two"));
        assert!(!found.may_provide("one/two-more"));
    }

    #[test]
    fn a_scope_with_its_own_registry_closes_only_the_scope() {
        let mut sources = Sources::default();
        let lock =
            r#"{"packages": {"node_modules/@s/a": {"resolved": "https://n.example/a.tgz"}}}"#;
        sources.look_at_text(Path::new("package-lock.json"), lock.as_bytes(), false);
        sources.look_at_text(Path::new(".npmrc"), b"@s:registry=https://n.example\n", false);
        sources.settle();
        assert!(sources.closed.is_empty() && sources.scopes.contains("@s"));
    }
}
