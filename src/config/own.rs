use toml::de::{DeTable, DeValue};

use super::pattern::Pattern;
use super::{Action, Reader, Value, Wrong, rules};
use crate::content::RepoPath;

pub const MANIFEST: &str = "stardome-module.toml";
const OFFICIAL: &str = "stardome";
const MOST: usize = 20;
const MOST_WORDS: usize = 50;
const MOST_PLACES: usize = 100;
const LONGEST_WORD: usize = 500;
const MOST_SITES: usize = 20;
const LONGEST_SITE: usize = 253;
const LONGEST_LABEL: usize = 63;
const SPECIAL: &str = "'\"\\$`|&;<>()*?[]{}~#!";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    pub name: String,
    pub source: Source,
    pub places: Vec<(String, Pattern)>,
    pub network: Network,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Network {
    #[default]
    None,
    Sites(Vec<String>),
    Open,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    Project { command: Vec<String>, files: Vec<(String, Pattern)> },
    Git { from: String, commit: String },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Flaw {
    TooMany(usize),
    Name(String),
    OnlyInProjects,
    NoSource,
    TwoSources,
    NoCommit,
    From(String),
    Commit(String),
    Command,
    Shell(char),
    Network,
    Site(String),
    TooManySites(usize),
    Files,
}

impl Network {
    pub fn read(value: &DeValue) -> Result<Self, Flaw> {
        let items = match value {
            DeValue::Boolean(true) => return Ok(Self::Open),
            DeValue::Boolean(false) => return Ok(Self::None),
            DeValue::Array(items) if items.is_empty() => return Err(Flaw::Network),
            DeValue::Array(items) if items.len() > MOST_SITES => {
                return Err(Flaw::TooManySites(MOST_SITES));
            }
            DeValue::Array(items) => items,
            _ => return Err(Flaw::Network),
        };
        let mut sites = Vec::new();
        for item in items.iter() {
            let text = item.get_ref().as_str().ok_or(Flaw::Network)?;
            sites.push(site(text).ok_or_else(|| Flaw::Site(text.to_string()))?);
        }
        sites.sort();
        sites.dedup();
        Ok(Self::Sites(sites))
    }

    pub fn sites(&self) -> Option<&[String]> {
        match self {
            Self::Sites(sites) => Some(sites),
            Self::None | Self::Open => None,
        }
    }
}

impl Own {
    pub fn covers(&self, path: &RepoPath) -> bool {
        self.places.is_empty() || self.places.iter().any(|(_, place)| place.covers(path))
    }

    pub fn is_narrower(&self, than: &Self) -> bool {
        let kept = |place| self.places.contains(place);
        !self.places.is_empty() && (than.places.is_empty() || !than.places.iter().all(kept))
    }
}

pub fn is_name(text: &str) -> bool {
    text.split_once(':').is_some_and(|(owner, name)| {
        rules::is_id(owner) && rules::is_id(name) && !owner.starts_with(OFFICIAL)
    })
}

fn site(text: &str) -> Option<String> {
    let is_label = |label: &str| {
        let fits = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'-';
        (1..=LONGEST_LABEL).contains(&label.len())
            && label.bytes().all(fits)
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    let (_, last) = text.rsplit_once('.')?;
    let is_name = text.len() <= LONGEST_SITE
        && text.split('.').all(is_label)
        && last.starts_with(|first: char| first.is_ascii_alphabetic());
    is_name.then(|| text.to_ascii_lowercase())
}

pub fn is_commit(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

pub fn is_origin(text: &str) -> bool {
    let plain = |part: &str, more: &str| {
        let fits = |c: char| c.is_ascii_alphanumeric() || more.contains(c);
        (1..=100).contains(&part.len()) && part.chars().all(fits) && !part.starts_with(['-', '.'])
    };
    text.split_once('/').is_some_and(|(owner, name)| plain(owner, "-") && plain(name, "-_."))
}

pub fn name_of(origin: &str) -> Option<String> {
    let plain = |part: &str| {
        let part = part.to_ascii_lowercase().replace(['_', '.'], "-");
        part.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-")
    };
    let (owner, name) = origin.split_once('/')?;
    let name = format!("{}:{}", plain(owner), plain(name));
    is_name(&name).then_some(name)
}

pub fn words(value: &DeValue) -> Result<Vec<String>, Flaw> {
    let words: Vec<String> = match value {
        DeValue::String(text) => match text.chars().find(|c| SPECIAL.contains(*c)) {
            Some(special) => return Err(Flaw::Shell(special)),
            None => text.split_whitespace().map(str::to_string).collect(),
        },
        DeValue::Array(items) => {
            let texts = items.iter().map(|item| item.get_ref().as_str().map(str::to_string));
            texts.collect::<Option<_>>().ok_or(Flaw::Command)?
        }
        _ => return Err(Flaw::Command),
    };
    let fits = |word: &String| word.len() <= LONGEST_WORD && !word.contains(char::is_control);
    let starts = words.first().is_some_and(|first| !first.is_empty() && !first.starts_with('-'));
    let is_right = starts && words.len() <= MOST_WORDS && words.iter().all(fits);
    is_right.then_some(words).ok_or(Flaw::Command)
}

pub fn manifest(bytes: &[u8]) -> Option<(Vec<String>, Network)> {
    let text = super::text(bytes, super::LARGEST).ok()?;
    let table = super::table(text).ok()?;
    let table = table.get_ref();
    let is_known = |key: &str| matches!(key, "command" | "network");
    if !table.keys().all(|key| is_known(key.get_ref())) {
        return None;
    }
    let network = table.get("network").map(|asked| Network::read(asked.get_ref()));
    let network = network.unwrap_or(Ok(Network::None)).ok()?;
    Some((words(table.get("command")?.get_ref()).ok()?, network))
}

impl Reader<'_> {
    fn odd(&mut self, at: usize, flaw: Flaw) {
        self.wrong.push((at, Wrong::OwnModule(flaw)));
    }

    pub(super) fn own_module(
        &mut self,
        name: &str,
        table: &DeTable,
        start: usize,
        known: usize,
    ) -> Option<(Own, Option<Action>)> {
        let mistakes = self.wrong.len();
        if self.is_default {
            self.odd(start, Flaw::OnlyInProjects);
            return None;
        }
        if !is_name(name) {
            self.odd(start, Flaw::Name(name.to_string()));
            return None;
        }
        if known == MOST {
            self.odd(start, Flaw::TooMany(MOST));
            return None;
        }
        let (mut command, mut files, mut places) = (None, Vec::new(), Vec::new());
        let (mut from, mut commit, mut level, mut network) = (None, None, None, Network::None);
        for (key, value) in table {
            let (key, at) = (&key.get_ref()[..], key.span().start);
            match key {
                "command" => match words(value.get_ref()) {
                    Ok(words) => command = Some(words),
                    Err(flaw) => self.odd(at, flaw),
                },
                "files" => files = self.places(value, at),
                "in" => places = self.places(value, at),
                "level" => level = self.action(value),
                "network" => match Network::read(value.get_ref()) {
                    Ok(asked) => network = asked,
                    Err(flaw) => self.odd(at, flaw),
                },
                "from" => match value.get_ref().as_str().filter(|text| is_origin(text)) {
                    Some(text) => from = Some(text.to_string()),
                    None => {
                        let shown = self.shown(value);
                        self.odd(at, Flaw::From(shown));
                    }
                },
                "commit" => match value.get_ref().as_str().filter(|text| is_commit(text)) {
                    Some(text) => commit = Some(text.to_string()),
                    None => {
                        let shown = self.shown(value);
                        self.odd(at, Flaw::Commit(shown));
                    }
                },
                _ => self.wrong.push((at, Wrong::Key(key.to_string()))),
            }
        }
        if self.wrong.len() > mistakes {
            return None;
        }
        let source = match (command, from, commit) {
            (Some(command), None, None) => Ok(Source::Project { command, files }),
            (None, Some(from), Some(commit)) if files.is_empty() => {
                Ok(Source::Git { from, commit })
            }
            (None, Some(_), None) => Err(Flaw::NoCommit),
            (None, None, _) => Err(Flaw::NoSource),
            _ => Err(Flaw::TwoSources),
        };
        match source {
            Ok(source) => Some((Own { name: name.to_string(), source, places, network }, level)),
            Err(flaw) => {
                self.odd(start, flaw);
                None
            }
        }
    }

    fn places(&mut self, value: &Value, at: usize) -> Vec<(String, Pattern)> {
        let texts: Option<Vec<_>> = match value.get_ref() {
            DeValue::String(text) => Some(vec![text.to_string()]),
            DeValue::Array(items) if (1..=MOST_PLACES).contains(&items.len()) => {
                items.iter().map(|item| item.get_ref().as_str().map(str::to_string)).collect()
            }
            _ => None,
        };
        let Some(texts) = texts else {
            self.odd(at, Flaw::Files);
            return Vec::new();
        };
        let mut places = Vec::new();
        for text in texts {
            match Pattern::new(&text) {
                Some(pattern) => places.push((text, pattern)),
                None => self.wrong.push((at, Wrong::Pattern(text))),
            }
        }
        places
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(written: &str) -> Result<Network, Flaw> {
        let text = format!("command = \"x\"\nnetwork = {written}");
        let table = super::super::table(&text).unwrap();
        let read = Network::read(table.get_ref().get("network").unwrap().get_ref());
        let kept = manifest(text.as_bytes()).map(|(_, network)| network);
        assert_eq!(kept, read.clone().ok());
        read
    }

    #[test]
    fn only_whole_names_are_sites() {
        let sites = |names: &[&str]| {
            Ok(Network::Sites(names.iter().map(|name| name.to_string()).collect()))
        };
        assert_eq!(read("true"), Ok(Network::Open));
        assert_eq!(read("false"), Ok(Network::None));
        assert_eq!(
            read("[\"B.Example.com\", \"a.io\", \"b.example.com\"]"),
            sites(&["a.io", "b.example.com"])
        );
        assert_eq!(read("[\"xn--maana-pta.example\"]"), sites(&["xn--maana-pta.example"]));
        for odd in ["\"a.com\"", "[]", "[1]", "[true]", "1", "{}"] {
            assert_eq!(read(odd), Err(Flaw::Network), "{odd}");
        }
        let long = format!("{}.com", "a".repeat(64));
        let longer = format!("{}com", "a.".repeat(130));
        for odd in [
            "",
            "*",
            "*.example.com",
            "a*.com",
            "localhost",
            "a.com.",
            ".a.com",
            "a..com",
            "a.com:443",
            "https://a.com",
            "a.com/x",
            "me@a.com",
            " a.com",
            "a.com ",
            "a com.net",
            "a_b.com",
            "-a.com",
            "a-.com",
            "mañana.example",
            "а.com",
            "1.1.1.1",
            "127.1",
            "0x7f.0x1",
            "a.0x7f000001",
            "[::1]",
            "::1",
            "2130706433",
            "a,b.com",
            "%61.com",
            &long,
            &longer,
        ] {
            assert_eq!(read(&format!("['{odd}']")), Err(Flaw::Site(odd.to_string())), "{odd}");
        }
        let many: Vec<_> = (0..=MOST_SITES).map(|one| format!("'a{one}.com'")).collect();
        assert_eq!(read(&format!("[{}]", many.join(","))), Err(Flaw::TooManySites(MOST_SITES)));
    }
}
