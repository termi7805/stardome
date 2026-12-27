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
const SPECIAL: &str = "'\"\\$`|&;<>()*?[]{}~#!";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Own {
    pub name: String,
    pub source: Source,
    pub places: Vec<(String, Pattern)>,
    pub network: bool,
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
    Switch(String),
    Files,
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

pub fn manifest(bytes: &[u8]) -> Option<(Vec<String>, bool)> {
    let text = super::text(bytes, super::LARGEST).ok()?;
    let table = super::table(text).ok()?;
    let table = table.get_ref();
    let is_known = |key: &str| matches!(key, "command" | "network");
    if !table.keys().all(|key| is_known(key.get_ref())) {
        return None;
    }
    let network = table.get("network").map_or(Some(false), |asked| asked.get_ref().as_bool())?;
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
        let (mut from, mut commit, mut level, mut network) = (None, None, None, false);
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
                "network" => match value.get_ref().as_bool() {
                    Some(asked) => network = asked,
                    None => self.odd(at, Flaw::Switch(key.to_string())),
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
