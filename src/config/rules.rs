use std::collections::BTreeSet;

use regex::bytes::{Regex, RegexBuilder};
use toml::de::{DeTable, DeValue};

use super::pattern::Pattern;
use super::{Reader, Value, Wrong};
use crate::content::RepoPath;
use crate::dismissals;
use crate::module::Severity;

pub const NAME: &str = "rules";
pub const LONGEST_ID: usize = 40;
const MOST: usize = 100;
const LONGEST_TEXT: usize = 300;
const LONGEST_SEARCH: usize = 1000;
const LARGEST_PROGRAM: usize = 2 << 20;
const DEEPEST: u32 = 50;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rule {
    pub id: String,
    pub search: Search,
    pub when: When,
    pub places: Vec<(String, Pattern)>,
    pub severity: Severity,
    pub message: String,
    pub fix: Option<String>,
    pub good: Vec<String>,
    pub bad: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum When {
    Added,
    Removed,
    Missing,
}

#[derive(Clone, Debug)]
pub struct Search {
    pub written: String,
    pub is_expression: bool,
    pub regex: Regex,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Flaw {
    Kind,
    TooMany(usize),
    Id(String),
    Repeated(String),
    NoSearch,
    TwoSearches,
    Expression(String),
    TooComplex,
    MatchesNothing,
    When(String),
    Texts(String),
    Long(String, usize),
    OnlyInProjects,
}

impl PartialEq for Search {
    fn eq(&self, other: &Self) -> bool {
        (&self.written, self.is_expression) == (&other.written, other.is_expression)
    }
}

impl Eq for Search {}

impl Search {
    fn new(written: &str, is_expression: bool) -> Result<Self, Flaw> {
        let pattern = if is_expression { written.to_string() } else { regex::escape(written) };
        let mut builder = RegexBuilder::new(&pattern);
        builder.multi_line(true).crlf(true).nest_limit(DEEPEST).size_limit(LARGEST_PROGRAM);
        let regex = builder.build().map_err(|error| match error {
            regex::Error::CompiledTooBig(_) => Flaw::TooComplex,
            error => {
                let detail = error.to_string();
                let last = detail.lines().last().unwrap_or_default().trim();
                Flaw::Expression(last.strip_prefix("error: ").unwrap_or(last).to_string())
            }
        })?;
        if regex.is_match(b"") {
            return Err(Flaw::MatchesNothing);
        }
        Ok(Self { written: written.to_string(), is_expression, regex })
    }
}

impl When {
    pub fn word(self) -> &'static str {
        match self {
            Self::Added => "added",
            Self::Removed => "removed",
            Self::Missing => "missing",
        }
    }
}

impl Rule {
    pub fn name(&self) -> String {
        format!("{NAME}/{}", self.id)
    }

    pub fn covers(&self, path: &RepoPath) -> bool {
        path.as_bytes() != super::FILE.as_bytes()
            && (self.places.is_empty() || self.places.iter().any(|(_, place)| place.covers(path)))
    }

    pub fn asks_less(&self, than: &Self) -> bool {
        let kept = |place| self.places.contains(place);
        let narrower =
            !self.places.is_empty() && (than.places.is_empty() || !than.places.iter().all(kept));
        self.search != than.search
            || self.when != than.when
            || self.severity < than.severity
            || narrower
    }
}

pub fn is_id(text: &str) -> bool {
    let is_part = |part: &str| {
        let plain = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        !part.is_empty() && part.bytes().all(plain)
    };
    text.len() <= LONGEST_ID && text.split('-').all(is_part)
}

impl Reader<'_> {
    pub(super) fn rules(&mut self, value: &Value, at: usize) -> Vec<Rule> {
        if self.is_default {
            self.flaw(at, Flaw::OnlyInProjects);
            return Vec::new();
        }
        let DeValue::Array(items) = value.get_ref() else {
            self.flaw(at, Flaw::Kind);
            return Vec::new();
        };
        if items.len() > MOST {
            self.flaw(at, Flaw::TooMany(MOST));
            return Vec::new();
        }
        let mut ids = BTreeSet::new();
        let rules = items.iter().filter_map(|item| match item.get_ref() {
            DeValue::Table(table) => {
                let start = table.keys().map(|key| key.span().start).min();
                self.rule(table, start.unwrap_or(item.span().start), &mut ids)
            }
            _ => {
                self.flaw(item.span().start, Flaw::Kind);
                None
            }
        });
        let rules = rules.collect();
        self.ids = ids;
        rules
    }

    fn flaw(&mut self, at: usize, flaw: Flaw) {
        self.wrong.push((at, Wrong::OwnRule(flaw)));
    }

    fn rule(&mut self, table: &DeTable, start: usize, ids: &mut BTreeSet<String>) -> Option<Rule> {
        let known = self.wrong.len();
        let (mut id, mut search, mut message, mut fix) = (None, None, None, None);
        let (mut when, mut severity) = (When::Added, Severity::Medium);
        let (mut places, mut good, mut bad) = (Vec::new(), Vec::new(), Vec::new());
        let mut searches = 0;
        for (key, value) in table {
            let (key, at) = (&key.get_ref()[..], key.span().start);
            match key {
                "in" => {
                    for (text, at) in self.texts(key, value, at) {
                        match Pattern::new(&text) {
                            Some(pattern) => places.push((text, pattern)),
                            None => self.wrong.push((at, Wrong::Pattern(text))),
                        }
                    }
                }
                "good" | "bad" => {
                    let texts = self.texts(key, value, at).into_iter().map(|(text, _)| text);
                    if key == "good" { good.extend(texts) } else { bad.extend(texts) }
                }
                "id" | "text" | "pattern" | "when" | "severity" | "message" | "fix" => {
                    let Some(text) = value.get_ref().as_str() else {
                        searches += usize::from(matches!(key, "text" | "pattern"));
                        self.wrong.push((at, Wrong::Kind(key.to_string())));
                        continue;
                    };
                    match key {
                        "id" if !is_id(text) => self.flaw(at, Flaw::Id(text.to_string())),
                        "id" => {
                            if !ids.insert(text.to_string()) {
                                self.flaw(at, Flaw::Repeated(text.to_string()));
                            }
                            id = Some(text.to_string());
                        }
                        "when" => match text {
                            "added" => when = When::Added,
                            "removed" => when = When::Removed,
                            "missing" => when = When::Missing,
                            _ => self.flaw(at, Flaw::When(text.to_string())),
                        },
                        "severity" => match dismissals::severity(text) {
                            Some(asked) => severity = asked,
                            None => self.wrong.push((at, Wrong::Severity(text.to_string()))),
                        },
                        "message" => message = self.sentence("message", text, at),
                        "fix" => fix = self.sentence("fix", text, at),
                        _ => {
                            searches += 1;
                            search = self.search(key, text, at);
                        }
                    }
                }
                _ => self.wrong.push((at, Wrong::Key(key.to_string()))),
            }
        }
        if searches > 1 {
            self.flaw(start, Flaw::TwoSearches);
        }
        if searches == 0 {
            self.flaw(start, Flaw::NoSearch);
        }
        for missing in ["id", "message"].into_iter().filter(|key| !table.contains_key(*key)) {
            self.wrong.push((start, Wrong::Missing(missing)));
        }
        if self.wrong.len() > known {
            return None;
        }
        let (id, search, message) = (id?, search?, message?);
        Some(Rule { id, search, when, places, severity, message, fix, good, bad })
    }

    fn search(&mut self, key: &str, text: &str, at: usize) -> Option<Search> {
        let flaw = match text {
            "" => Flaw::MatchesNothing,
            _ if text.chars().count() > LONGEST_SEARCH => {
                Flaw::Long(key.to_string(), LONGEST_SEARCH)
            }
            _ => match Search::new(text, key == "pattern") {
                Ok(search) => return Some(search),
                Err(flaw) => flaw,
            },
        };
        self.flaw(at, flaw);
        None
    }

    fn sentence(&mut self, key: &'static str, text: &str, at: usize) -> Option<String> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        match text.chars().count() {
            0 => self.wrong.push((at, Wrong::Missing(key))),
            1..=LONGEST_TEXT => return Some(text),
            _ => self.flaw(at, Flaw::Long(key.to_string(), LONGEST_TEXT)),
        }
        None
    }

    fn texts(&mut self, key: &str, value: &Value, at: usize) -> Vec<(String, usize)> {
        let items = match value.get_ref() {
            DeValue::String(text) => return vec![(text.to_string(), at)],
            DeValue::Array(items) if !items.is_empty() => items,
            _ => {
                self.flaw(at, Flaw::Texts(key.to_string()));
                return Vec::new();
            }
        };
        let read = items.iter().map(|item| {
            let text = item.get_ref().as_str()?;
            Some((text.to_string(), item.span().start))
        });
        read.collect::<Option<Vec<_>>>().unwrap_or_else(|| {
            self.flaw(at, Flaw::Texts(key.to_string()));
            Vec::new()
        })
    }
}
