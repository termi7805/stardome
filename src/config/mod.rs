pub mod own;
pub mod pattern;
pub mod personal;
pub mod renamed;
pub mod rules;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use toml::Spanned;
use toml::de::{DeTable, DeValue};

use crate::content::{Change, File, RepoPath, Side, Version};
use crate::dismissals;
use crate::module::{Finding, Location, Module, Severity};
use crate::packages;
use crate::texts::{Lang, Reason};
use own::Own;
use pattern::Pattern;
use personal::Personal;
use rules::Rule;

pub const FILE: &str = "stardome.toml";
pub const LARGEST: u64 = 64 << 10;
pub const NAME: &str = "configuration";
pub const PREFIX: &str = "stardome:";
pub const PROFILE: &str = "profile";
pub const IGNORED: &str = "ignored_settings";
pub const RULES: [&str; 3] =
    ["configuration/lowered", "configuration/invalid", "configuration/changed"];

const MODULES: [&str; 8] = [
    "stardome:secrets",
    "stardome:traps",
    "stardome:agents",
    "stardome:dependencies",
    "stardome:defenses",
    "stardome:environment",
    "stardome:patterns",
    "stardome:packages",
];

const ONLINE: [&str; 1] = [packages::NAME];

pub type Modules<'a> = &'a [Arc<dyn Module>];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub enum Profile {
    Basic,
    #[default]
    Recommended,
    Strict,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Action {
    Off,
    Warn,
    Block,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Treatment {
    Off,
    Warn,
    BlockFrom(Severity),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Target {
    Everything,
    Module(String),
    Rule(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Exception {
    target: Target,
    inside: Option<(String, Pattern)>,
    pub action: Action,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Layer {
    profile: Option<Profile>,
    ignored: Option<Action>,
    modules: BTreeMap<String, Action>,
    exceptions: Vec<Exception>,
    rules: Vec<Rule>,
    own: Vec<Own>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Settings {
    own: Layer,
    default: Layer,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    Project,
    Default,
    Usual,
}

pub struct Set<'a> {
    pub name: &'a str,
    pub value: &'static str,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mistake {
    pub line: Option<usize>,
    pub what: Wrong,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Wrong {
    Unread(Box<Reason>),
    Link,
    NotText,
    Syntax(String),
    Key(String),
    Kind(String),
    Profile(String),
    Action(String),
    Ignored(String),
    Module(String),
    Rule(String),
    Pattern(String),
    NoTarget,
    NoAction,
    TwoTargets,
    AlwaysOn,
    OnlyInProjects,
    OwnRule(rules::Flaw),
    OwnModule(own::Flaw),
    Official(String),
    Unquoted(String),
    Missing(&'static str),
    Version(String),
    Date(String),
    Severity(String),
    Fingerprint(String),
    Conflict,
    Repeated,
}

pub enum Source {
    Base(String),
    Folder,
    NoCommits,
}

pub struct Written {
    pub source: Source,
    pub text: Result<Option<Vec<u8>>, Wrong>,
    pub other_in_folder: bool,
    pub tip: Option<String>,
}

pub struct Applied {
    pub settings: Settings,
    pub source: Source,
    pub found: bool,
    pub mistakes: Vec<Mistake>,
    pub other_in_folder: bool,
    pub tip: Option<String>,
    pub personal: Personal,
}

#[derive(Clone, PartialEq, Eq)]
pub enum Lowered {
    Threshold,
    Ignored,
    Module(String, Action),
    Added(Exception),
    Removed(Exception),
    Order,
    RuleGone(String),
    RuleWeaker(String),
    OwnGone(String),
    OwnChanged(String),
}

#[derive(Clone, Copy)]
pub enum How {
    Created,
    Changed,
    Removed,
}

pub struct Fact {
    pub how: How,
    pub lowered: Vec<Lowered>,
    pub mistakes: Vec<Mistake>,
    pub missing: BTreeSet<String>,
    pub waiting: Vec<String>,
}

impl Applied {
    pub fn new(written: Written, personal: Personal, modules: Modules) -> Self {
        let Written { source, text, other_in_folder, tip } = written;
        let found = !matches!(text, Ok(None));
        let own = match text {
            Ok(None) => Ok(Layer::default()),
            Ok(Some(text)) => parse(&text, modules),
            Err(what) => Err(vec![Mistake { line: None, what }]),
        };
        let (own, mistakes) = match own {
            Ok(own) => (own, Vec::new()),
            Err(mistakes) => (Layer::default(), mistakes),
        };
        let settings = Settings::new(own, personal.layer.clone());
        Self { settings, source, found, mistakes, other_in_folder, tip, personal }
    }
}

impl Exception {
    fn concerns(&self, module: &str) -> bool {
        match &self.target {
            Target::Everything => true,
            Target::Module(name) => name == module,
            Target::Rule(rule) => owner(rule) == module,
        }
    }

    pub fn shown(&self) -> String {
        let target = match &self.target {
            Target::Everything => None,
            Target::Module(name) | Target::Rule(name) => Some(name),
        };
        let inside = self.inside.as_ref().map(|(text, _)| text);
        target.into_iter().chain(inside).cloned().collect::<Vec<_>>().join(", ")
    }
}

impl Profile {
    pub fn word(self) -> &'static str {
        match self {
            Self::Basic => "basic",
            Self::Recommended => "recommended",
            Self::Strict => "strict",
        }
    }
}

impl Action {
    pub fn word(self) -> &'static str {
        match self {
            Self::Block => "block",
            Self::Warn => "warn",
            Self::Off => "off",
        }
    }
}

impl Layer {
    pub fn rules(&self) -> &[Rule] {
        &self.rules
    }

    pub fn own(&self) -> &[Own] {
        &self.own
    }

    pub fn without_rules(&self, ids: &[String]) -> Self {
        let mut other = self.clone();
        other.rules.retain(|rule| !ids.contains(&rule.id));
        other
    }

    pub fn without_module(&self, name: &str) -> Self {
        let mut other = self.clone();
        other.own.retain(|own| own.name != name);
        other.modules.remove(name);
        other
    }

    fn sets(&self, setting: &str) -> bool {
        match setting {
            PROFILE => self.profile.is_some(),
            IGNORED => self.ignored.is_some(),
            module => self.modules.contains_key(module),
        }
    }
}

impl Lowered {
    fn is_like(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Module(name, _), Self::Module(other, _)) => name == other,
            _ => self == other,
        }
    }
}

impl Settings {
    pub fn new(own: Layer, default: Layer) -> Self {
        Self { own, default }
    }

    pub fn profile(&self) -> Profile {
        self.own.profile.or(self.default.profile).unwrap_or_default()
    }

    pub fn ignored(&self) -> Action {
        self.own.ignored.or(self.default.ignored).unwrap_or(Action::Warn)
    }

    pub fn ignored_block(&self) -> bool {
        self.ignored() == Action::Block
    }

    pub fn origin(&self, setting: &str) -> Origin {
        match [&self.own, &self.default].map(|layer| layer.sets(setting)) {
            [true, _] => Origin::Project,
            [_, true] => Origin::Default,
            _ => Origin::Usual,
        }
    }

    pub fn without_own(&self) -> Self {
        Self::new(Layer::default(), self.default.clone())
    }

    pub fn without_default(&self) -> Self {
        Self::new(self.own.clone(), Layer::default())
    }

    pub fn without(&self, setting: &str) -> Self {
        let mut other = self.clone();
        match setting {
            PROFILE => other.own.profile = None,
            IGNORED => other.own.ignored = None,
            module => _ = other.own.modules.remove(module),
        }
        other
    }

    pub fn set_by(&self, origin: Origin) -> Vec<Set<'_>> {
        let layers = [&self.own, &self.default].into_iter();
        let modules = layers.flat_map(|layer| layer.modules.keys().map(|name| &name[..]));
        let names: BTreeSet<_> = [PROFILE, IGNORED].into_iter().chain(modules).collect();
        let ours = names.into_iter().filter(|name| self.origin(name) == origin);
        ours.map(|name| Set { name, value: self.value(name) }).collect()
    }

    pub fn asks_less(&self, than: &Self, origin: Origin) -> Vec<Set<'_>> {
        let is_less = |one: &Set| match one.name {
            PROFILE => self.profile() < than.profile(),
            IGNORED => self.ignored() < than.ignored(),
            module => self.level(module) < than.level(module),
        };
        self.set_by(origin).into_iter().filter(is_less).collect()
    }

    fn value(&self, setting: &str) -> &'static str {
        match setting {
            PROFILE => self.profile().word(),
            IGNORED => self.ignored().word(),
            module => self.level(module).word(),
        }
    }

    fn threshold(&self) -> Severity {
        match self.profile() {
            Profile::Strict => Severity::Medium,
            _ => Severity::High,
        }
    }

    pub fn level(&self, module: &str) -> Action {
        let usual = match (self.profile(), module) {
            _ if ONLINE.contains(&module) => Action::Off,
            (Profile::Basic, "stardome:secrets" | "stardome:agents") => Action::Block,
            (Profile::Basic, _) => Action::Warn,
            _ => Action::Block,
        };
        let set = self.own.modules.get(module).or(self.default.modules.get(module));
        set.copied().unwrap_or(usual)
    }

    pub fn consents(&self, module: &str) -> bool {
        let is_on = |action: &Action| *action != Action::Off;
        !ONLINE.contains(&module) || self.default.modules.get(module).is_some_and(is_on)
    }

    pub fn asks_for(&self, module: &str) -> bool {
        let names = |one: &Exception| match &one.target {
            Target::Everything => false,
            Target::Module(name) => name == module,
            Target::Rule(rule) => owner(rule) == module,
        };
        let mut exceptions = self.own.exceptions.iter().filter(|one| one.action != Action::Off);
        let asked = self.own.modules.get(module).is_some_and(|action| *action != Action::Off);
        asked || exceptions.any(names)
    }

    pub fn works(&self, module: &dyn Module) -> bool {
        let name = module.name();
        self.runs(name) && (self.asks_for(name) || !module.is_asleep())
    }

    pub fn rules(&self) -> &[Rule] {
        self.own.rules()
    }

    pub fn own(&self) -> &[Own] {
        self.own.own()
    }

    pub fn has_own(&self, name: &str) -> bool {
        self.own().iter().any(|one| one.name == name)
    }

    pub fn exceptions(&self) -> impl Iterator<Item = &Exception> {
        self.own.exceptions.iter()
    }

    pub fn treatment(&self, module: &str, rule: &str, path: &RepoPath) -> Treatment {
        let last = self.own.exceptions.iter().rev().find(|exception| {
            let concerned = match &exception.target {
                Target::Everything => true,
                Target::Module(name) => name == module,
                Target::Rule(name) => name == rule,
            };
            concerned && exception.inside.as_ref().is_none_or(|(_, place)| place.covers(path))
        });
        let action = last.map_or_else(|| self.level(module), |exception| exception.action);
        let exact = last.is_some_and(|last| matches!(last.target, Target::Rule(_)));
        match action {
            Action::Off => Treatment::Off,
            Action::Warn => Treatment::Warn,
            Action::Block if exact => Treatment::BlockFrom(Severity::Low),
            Action::Block => Treatment::BlockFrom(self.threshold()),
        }
    }

    pub fn runs(&self, module: &str) -> bool {
        if !self.consents(module) && !self.asks_for(module) {
            return false;
        }
        let wakes = |one: &Exception| one.action != Action::Off && one.concerns(module);
        self.level(module) != Action::Off || self.own.exceptions.iter().any(wakes)
    }

    pub fn reads(&self, module: &dyn Module, path: &RepoPath) -> bool {
        let is_on = |rule: &str| self.treatment(module.name(), rule, path) != Treatment::Off;
        match module.rules() {
            [] if module.name() == rules::NAME || self.has_own(module.name()) => {
                self.runs(module.name())
            }
            [] => is_on(""),
            rules => rules.iter().any(|rule| is_on(rule)),
        }
    }

    pub fn missing(&self, modules: Modules) -> BTreeSet<String> {
        let named = self.own.modules.keys().chain(self.default.modules.keys());
        let asked = named.map(|name| &name[..]).filter(|name| self.level(name) != Action::Off);
        let exceptions = self.own.exceptions.iter().filter(|one| one.action != Action::Off);
        let excepted = exceptions.filter_map(|one| match &one.target {
            Target::Everything => None,
            Target::Module(name) => Some(&name[..]),
            Target::Rule(rule) => Some(owner(rule)),
        });
        let missing = asked
            .chain(excepted)
            .filter(|name| !is_available(modules, name) && !self.has_own(name));
        missing.map(str::to_string).collect()
    }

    fn lowered_by(&self, new: &Self, modules: Modules) -> Vec<Lowered> {
        let mut lowered = Vec::new();
        if new.threshold() > self.threshold() {
            lowered.push(Lowered::Threshold);
        }
        if self.ignored_block() && !new.ignored_block() {
            lowered.push(Lowered::Ignored);
        }
        let own = (!self.own.rules.is_empty()).then_some(rules::NAME);
        let stays = |one: &&Own| new.has_own(&one.name);
        let theirs = self.own().iter().filter(stays).map(|one| &one.name[..]);
        let known = modules.iter().map(|module| module.name());
        let names: BTreeSet<_> =
            MODULES.into_iter().chain(known).chain(own).chain(theirs).collect();
        for name in names {
            if new.level(name) < self.level(name) {
                lowered.push(Lowered::Module(name.to_string(), new.level(name)));
            }
        }
        let exact =
            |one: &Exception| one.action == Action::Block && matches!(one.target, Target::Rule(_));
        let had_exact = self.own.exceptions.iter().any(exact);
        let is_safe = |one: &Exception| one.action == Action::Block && (exact(one) || !had_exact);
        let (kept, added): (Vec<_>, Vec<_>) =
            new.own.exceptions.iter().partition(|one| self.own.exceptions.contains(one));
        let (stayed, removed): (Vec<_>, Vec<_>) =
            self.own.exceptions.iter().partition(|one| new.own.exceptions.contains(one));
        let added = added.into_iter().filter(|one| !is_safe(one)).cloned();
        let removed = removed.into_iter().filter(|one| one.action != Action::Off).cloned();
        lowered.extend(added.map(Lowered::Added));
        lowered.extend(removed.map(Lowered::Removed));
        if kept != stayed {
            lowered.push(Lowered::Order);
        }
        for old in &self.own.rules {
            match new.own.rules.iter().find(|rule| rule.id == old.id) {
                None => lowered.push(Lowered::RuleGone(old.name())),
                Some(rule) if rule.asks_less(old) => {
                    lowered.push(Lowered::RuleWeaker(old.name()));
                }
                Some(_) => {}
            }
        }
        for old in self.own() {
            match new.own().iter().find(|one| one.name == old.name) {
                None => lowered.push(Lowered::OwnGone(old.name.clone())),
                Some(one) if one.source != old.source || one.is_narrower(old) => {
                    lowered.push(Lowered::OwnChanged(old.name.clone()));
                }
                Some(_) => {}
            }
        }
        lowered
    }
}

pub fn is_impostor(module: &str) -> bool {
    module.to_lowercase().starts_with(PREFIX) && !MODULES.contains(&module)
}

pub fn is_own(name: &str) -> bool {
    [NAME, dismissals::NAME].contains(&owner(renamed::name(name).unwrap_or(name)))
}

pub fn owner(rule: &str) -> &str {
    rule.split_once('/').map_or(rule, |(module, _)| module)
}

fn is_available(modules: Modules, name: &str) -> bool {
    name == rules::NAME || modules.iter().any(|module| module.name() == name)
}

pub fn text(bytes: &[u8], largest: u64) -> Result<&str, Vec<Mistake>> {
    if bytes.len() as u64 > largest {
        let what = Wrong::Unread(Box::new(Reason::TooLarge(largest)));
        return Err(vec![Mistake { line: None, what }]);
    }
    let text = str::from_utf8(bytes).map_err(|error| {
        let line = Some(line_at(bytes, error.valid_up_to()));
        vec![Mistake { line, what: Wrong::NotText }]
    })?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(text))
}

pub fn table(text: &str) -> Result<Spanned<DeTable<'_>>, Vec<Mistake>> {
    DeTable::parse(text).map_err(|error| {
        let line = error.span().map(|span| line_at(text.as_bytes(), span.start));
        let written = line.and_then(|line| text.lines().nth(line - 1)).unwrap_or_default();
        let conflict = ["<<<<<<<", "=======", ">>>>>>>", "|||||||"];
        let what = match conflict.iter().any(|mark| written.starts_with(mark)) {
            true => Wrong::Conflict,
            false => match without_quotes(written) {
                Some(name) => Wrong::Unquoted(name.to_string()),
                None => Wrong::Syntax(error.message().to_string()),
            },
        };
        vec![Mistake { line, what }]
    })
}

fn without_quotes(line: &str) -> Option<&str> {
    let is_outside = |at: usize| {
        ['"', '\'', '#'].iter().all(|mark| match mark {
            '#' => !line[..at].contains('#'),
            quote => line[..at].matches(*quote).count() % 2 == 0,
        })
    };
    let (at, _) = line.match_indices(PREFIX).find(|(at, _)| is_outside(*at))?;
    let is_part = |c: char| c.is_ascii_alphanumeric() || "-_:/".contains(c);
    let name = &line[at..];
    Some(&name[..name.find(|c| !is_part(c)).unwrap_or(name.len())])
}

pub fn line_at(bytes: &[u8], at: usize) -> usize {
    bytes[..at.min(bytes.len())].iter().filter(|byte| **byte == b'\n').count() + 1
}

pub fn parse(bytes: &[u8], modules: Modules) -> Result<Layer, Vec<Mistake>> {
    layer(bytes, modules, false)
}

pub fn parse_default(bytes: &[u8], modules: Modules) -> Result<Layer, Vec<Mistake>> {
    layer(bytes, modules, true)
}

fn layer(bytes: &[u8], modules: Modules, is_default: bool) -> Result<Layer, Vec<Mistake>> {
    let text = text(bytes, LARGEST)?;
    let table = table(text)?;
    let mut reader = Reader {
        text,
        modules,
        is_default,
        ids: BTreeSet::new(),
        own: BTreeSet::new(),
        wrong: Vec::new(),
    };
    let settings = reader.settings(table.get_ref());
    if reader.wrong.is_empty() {
        return Ok(settings);
    }
    reader.wrong.sort_by_key(|(at, _)| *at);
    let mistakes = reader.wrong.into_iter();
    Err(mistakes
        .map(|(at, what)| Mistake { line: Some(line_at(text.as_bytes(), at)), what })
        .collect())
}

struct Reader<'a> {
    text: &'a str,
    modules: Modules<'a>,
    is_default: bool,
    ids: BTreeSet<String>,
    own: BTreeSet<String>,
    wrong: Vec<(usize, Wrong)>,
}

type Value<'a> = Spanned<DeValue<'a>>;

impl Reader<'_> {
    fn settings(&mut self, table: &DeTable) -> Layer {
        let mut settings = Layer::default();
        if let Some((key, value)) = table.get_key_value(rules::NAME) {
            settings.rules = self.rules(value, key.span().start);
        }
        if let Some(DeValue::Table(table)) = table.get("modules").map(Spanned::get_ref) {
            self.levels(table, &mut settings);
        }
        for (key, value) in table {
            let at = key.span().start;
            match (&key.get_ref()[..], value.get_ref()) {
                (PROFILE, _) => settings.profile = self.profile(value),
                (IGNORED, written) => match written.as_str() {
                    Some("block") => settings.ignored = Some(Action::Block),
                    Some("warn") => settings.ignored = Some(Action::Warn),
                    _ => {
                        let shown = self.shown(value);
                        self.wrong.push((value.span().start, Wrong::Ignored(shown)));
                    }
                },
                ("modules", DeValue::Table(_)) => {}
                ("exceptions", _) if self.is_default => {
                    self.wrong.push((at, Wrong::OnlyInProjects));
                }
                ("exceptions", DeValue::Array(items)) => {
                    settings.exceptions =
                        items.iter().filter_map(|item| self.exception(item)).collect();
                }
                (key @ ("modules" | "exceptions"), _) => {
                    self.wrong.push((at, Wrong::Kind(key.to_string())));
                }
                (rules::NAME, _) => {}
                (key, _) => self.wrong.push((at, Wrong::Key(key.to_string()))),
            }
        }
        settings
    }

    fn shown(&self, value: &Value) -> String {
        let source = self.text.get(value.span()).unwrap_or_default();
        value.get_ref().as_str().unwrap_or(source).to_string()
    }

    fn profile(&mut self, value: &Value) -> Option<Profile> {
        let profile = match value.get_ref().as_str() {
            Some("basic") => Some(Profile::Basic),
            Some("recommended") => Some(Profile::Recommended),
            Some("strict") => Some(Profile::Strict),
            _ => None,
        };
        if profile.is_none() {
            self.wrong.push((value.span().start, Wrong::Profile(self.shown(value))));
        }
        profile
    }

    fn action(&mut self, value: &Value) -> Option<Action> {
        let action = match value.get_ref().as_str() {
            Some("block") => Some(Action::Block),
            Some("warn") => Some(Action::Warn),
            Some("off") => Some(Action::Off),
            _ => None,
        };
        if action.is_none() {
            self.wrong.push((value.span().start, Wrong::Action(self.shown(value))));
        }
        action
    }

    fn levels(&mut self, table: &DeTable, settings: &mut Layer) {
        for (key, value) in table {
            let (name, at) = (key.get_ref().to_string(), key.span().start);
            if let DeValue::Table(table) = value.get_ref() {
                let is_official = format!("{name}:").to_lowercase().starts_with(PREFIX);
                match renamed::name(&name) {
                    _ if is_official => self.wrong.push((at, Wrong::Official(name))),
                    Some(_) => self.wrong.push((at, Wrong::Module(name))),
                    None => {
                        self.own.insert(name.clone());
                        let known = settings.own.len();
                        if let Some((own, level)) = self.own_module(&name, table, at, known) {
                            settings.own.push(own);
                            settings.modules.extend(level.map(|level| (name, level)));
                        }
                    }
                }
            } else if self.is_module(&name, at)
                && let Some(action) = self.action(value)
            {
                settings.modules.insert(name, action);
            }
        }
    }

    fn is_module(&mut self, name: &str, at: usize) -> bool {
        let known =
            MODULES.contains(&name) || is_available(self.modules, name) || self.own.contains(name);
        if !known {
            let unknown = || Wrong::Module(name.to_string());
            self.wrong.push((at, if is_own(name) { Wrong::AlwaysOn } else { unknown() }));
        }
        known
    }

    fn is_rule(&mut self, rule: &str, at: usize) -> bool {
        let name = owner(rule);
        if is_own(rule) {
            self.wrong.push((at, Wrong::AlwaysOn));
            return false;
        }
        let module = self.modules.iter().find(|module| module.name() == name);
        let known = match module {
            _ if name == rules::NAME => {
                rule.split_once('/').is_some_and(|(_, id)| self.ids.contains(id))
            }
            _ if self.own.contains(name) => rule.len() > name.len() + 1,
            Some(module) => module.rules().contains(&rule),
            None => MODULES.contains(&name) && rule.len() > name.len() + 1,
        };
        if !known {
            self.wrong.push((at, Wrong::Rule(rule.to_string())));
        }
        known
    }

    fn exception(&mut self, value: &Value) -> Option<Exception> {
        let DeValue::Table(table) = value.get_ref() else {
            self.wrong.push((value.span().start, Wrong::Kind("exceptions".to_string())));
            return None;
        };
        let known = self.wrong.len();
        let start = table.iter().map(|(key, _)| key.span().start).min();
        let start = start.unwrap_or(value.span().start);
        let (mut target, mut inside, mut action) = (None, None, None);
        for (key, value) in table {
            let (key, at) = (&key.get_ref()[..], key.span().start);
            if key == "action" {
                action = self.action(value);
                continue;
            }
            if !matches!(key, "in" | "module" | "rule") {
                self.wrong.push((at, Wrong::Key(key.to_string())));
                continue;
            }
            let Some(text) = value.get_ref().as_str() else {
                self.wrong.push((at, Wrong::Kind(key.to_string())));
                continue;
            };
            if key == "in" {
                match Pattern::new(text) {
                    Some(pattern) => inside = Some((text.to_string(), pattern)),
                    None => self.wrong.push((at, Wrong::Pattern(text.to_string()))),
                }
                continue;
            }
            let new = match key {
                "module" if self.is_module(text, at) => Target::Module(text.to_string()),
                "rule" if self.is_rule(text, at) => Target::Rule(text.to_string()),
                _ => continue,
            };
            if target.replace(new).is_some() {
                self.wrong.push((at, Wrong::TwoTargets));
            }
        }
        if self.wrong.len() > known {
            return None;
        }
        if inside.is_none() && !matches!(target, Some(Target::Rule(_))) {
            self.wrong.push((start, Wrong::NoTarget));
            return None;
        }
        let Some(action) = action else {
            self.wrong.push((start, Wrong::NoAction));
            return None;
        };
        Some(Exception { target: target.unwrap_or(Target::Everything), inside, action })
    }
}

pub struct Edited<'a> {
    pub how: How,
    pub side: Side,
    pub file: Option<&'a File>,
    pub before: Option<&'a Arc<Version>>,
    pub after: Option<&'a Arc<Version>>,
}

pub fn edited<'a>(change: &'a Change, path: &RepoPath) -> Option<Edited<'a>> {
    let before = change.file(Side::Before, path).and_then(|file| file.before.as_ref());
    let file = change.file(Side::After, path);
    let after = file.and_then(|file| file.after.as_ref());
    let (how, side) = match (before, after) {
        (None, None) => return None,
        (None, Some(_)) => (How::Created, Side::After),
        (Some(_), Some(_)) => (How::Changed, Side::After),
        (Some(_), None) => (How::Removed, Side::Before),
    };
    Some(Edited { how, side, file, before, after })
}

pub fn review(change: &Change, default: &Layer, modules: Modules, lang: Lang) -> Option<Finding> {
    let path = RepoPath::new(FILE);
    let Edited { how, side, file, before, after } = edited(change, &path)?;
    let read = |version: Option<&Arc<Version>>| match version {
        None => Ok(Layer::default()),
        Some(version) if version.symlink => Err(vec![Mistake { line: None, what: Wrong::Link }]),
        Some(version) => parse(version.bytes(), modules),
    };
    let old = read(before).unwrap_or_default();
    let mut waiting = Vec::new();
    let (lowered, mistakes, missing) = match read(after) {
        Ok(new) => {
            let under = |default: &Layer| {
                let [old, new] =
                    [&old, &new].map(|own| Settings::new(own.clone(), default.clone()));
                old.lowered_by(&new, modules)
            };
            let mut lowered = under(default);
            for one in under(&Layer::default()) {
                if !lowered.iter().any(|known| known.is_like(&one)) {
                    lowered.push(one);
                }
            }
            let fresh = new.own.iter().filter(|one| !old.own.contains(one));
            waiting.extend(fresh.map(|one| one.name.clone()));
            let missing = Settings::new(new, Layer::default()).missing(modules);
            (lowered, Vec::new(), missing)
        }
        Err(mistakes) => (Vec::new(), mistakes, BTreeSet::new()),
    };
    let (rule, severity) = match (&mistakes[..], &lowered[..]) {
        ([], []) => (RULES[2], Severity::Low),
        ([], _) => (RULES[0], Severity::High),
        _ => (RULES[1], Severity::High),
    };
    let line = |line: usize| after.and_then(|version| version.line_range(line));
    let range: Option<Range<usize>> = match mistakes.first() {
        Some(mistake) => mistake.line.and_then(line),
        None => file.and_then(|file| {
            let added =
                file.hunks.iter().map(|hunk| &hunk.added).find(|added| !added.is_empty())?;
            Some(line(added.start)?.start..line(added.end - 1)?.end)
        }),
    };
    let (explanation, fix) =
        lang.configuration_changed(&Fact { how, lowered, mistakes, missing, waiting });
    let location = Location { path, side, range };
    let (rule, fix) = (rule.to_string(), fix.to_string());
    Some(Finding {
        rule,
        severity,
        location,
        explanation,
        fix,
        shown: None,
        was: None,
        same: None,
        context: None,
        detail: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::own::Flaw;
    use super::*;

    fn read(text: &str) -> Result<Layer, Vec<Mistake>> {
        parse(text.as_bytes(), &crate::modules(Lang::Es))
    }

    fn lowers(old: &str, new: &str) -> bool {
        let modules = crate::modules(Lang::Es);
        let [old, new] =
            [old, new].map(|text| Settings::new(read(text).unwrap(), Layer::default()));
        !old.lowered_by(&new, &modules).is_empty()
    }

    #[test]
    fn every_mistake_has_its_line() {
        let cases = [
            ("profile = \"hard\"", 1, Wrong::Profile("hard".into())),
            ("\nprofile = 3", 2, Wrong::Profile("3".into())),
            ("\n\nmodule = 1", 3, Wrong::Key("module".into())),
            ("\nignored_settings = \"off\"", 2, Wrong::Ignored("off".into())),
            ("ignored_settings = true", 1, Wrong::Ignored("true".into())),
            ("modules = 1", 1, Wrong::Kind("modules".into())),
            ("[modules]\n\"stardome:traps\" = false", 2, Wrong::Action("false".into())),
            ("[modules]\ntrap = \"off\"", 2, Wrong::Module("trap".into())),
            ("[modules]\nconfiguration = \"off\"", 2, Wrong::AlwaysOn),
            (
                "[modules.company]\ncommand = \"x\"",
                1,
                Wrong::OwnModule(Flaw::Name("company".into())),
            ),
            ("[modules.\"a:b\"]\nin = \"x\"", 1, Wrong::OwnModule(Flaw::NoSource)),
            (
                "[modules.\"a:b\"]\ncommand = \"x\"\nfrom = \"a/b\"",
                1,
                Wrong::OwnModule(Flaw::TwoSources),
            ),
            ("[modules.\"a:b\"]\nfrom = \"a/b\"", 1, Wrong::OwnModule(Flaw::NoCommit)),
            (
                "[modules.\"a:b\"]\nfrom = \"https://x/b\"",
                2,
                Wrong::OwnModule(Flaw::From("https://x/b".into())),
            ),
            ("[modules.\"a:b\"]\nfrom = \"-x/b\"", 2, Wrong::OwnModule(Flaw::From("-x/b".into()))),
            (
                "[modules.\"a:b\"]\ncommit = \"main\"",
                2,
                Wrong::OwnModule(Flaw::Commit("main".into())),
            ),
            ("[modules.\"a:b\"]\ncommand = \"x | y\"", 2, Wrong::OwnModule(Flaw::Shell('|'))),
            ("[modules.\"a:b\"]\ncommand = []", 2, Wrong::OwnModule(Flaw::Command)),
            ("[modules.\"a:b\"]\nfiles = [1]", 2, Wrong::OwnModule(Flaw::Files)),
            ("[modules.\"a:b\"]\nfiles = \"../x\"", 2, Wrong::Pattern("../x".into())),
            ("[modules.\"a:b\"]\nnetwork = \"yes\"", 2, Wrong::OwnModule(Flaw::Network)),
            ("[modules.\"a:b\"]\nnetwork = []", 2, Wrong::OwnModule(Flaw::Network)),
            ("[modules.\"a:b\"]\nnetwork = [1]", 2, Wrong::OwnModule(Flaw::Network)),
            (
                "[modules.\"stardome-x:b\"]\ncommand = \"x\"",
                1,
                Wrong::OwnModule(Flaw::Name("stardome-x:b".into())),
            ),
            ("[modules.\"StarDome:x\"]\ncommand = \"x\"", 1, Wrong::Official("StarDome:x".into())),
            ("[modules.\"stardome:x\"]\na = 1", 1, Wrong::Official("stardome:x".into())),
            ("[modules]\nstardome.traps = \"off\"", 2, Wrong::Official("stardome".into())),
            ("[modules]\n\"stardome:x\" = \"off\"", 2, Wrong::Module("stardome:x".into())),
            ("[exceptions]\nin = \"a\"", 1, Wrong::Kind("exceptions".into())),
            ("[[exceptions]]\nin = \"a\"", 2, Wrong::NoAction),
            ("[[exceptions]]\naction = \"off\"", 2, Wrong::NoTarget),
            ("[[exceptions]]\nin = \"../a\"\naction = \"off\"", 2, Wrong::Pattern("../a".into())),
            (
                "[[exceptions]]\nrule = \"stardome:traps/x\"",
                2,
                Wrong::Rule("stardome:traps/x".into()),
            ),
            ("[[exceptions]]\nrule = \"stardome:traps\"", 2, Wrong::Rule("stardome:traps".into())),
            ("[[exceptions]]\nrule = \"configuration/lowered\"", 2, Wrong::AlwaysOn),
            (
                "[[exceptions]]\nmodule = \"stardome:traps\"\nrule = \"stardome:traps/empty-test\"",
                3,
                Wrong::TwoTargets,
            ),
        ];
        for (text, line, what) in cases {
            assert_eq!(read(text), Err(vec![Mistake { line: Some(line), what }]), "{text}");
        }
        let broken = read("profile = \"strict\"\n[modules\n").unwrap_err();
        assert!(matches!(broken[0], Mistake { line: Some(2), what: Wrong::Syntax(_) }));
        let twice = read("[modules]\n\"stardome:traps\" = \"off\"\n\"stardome:traps\" = \"off\"\n")
            .unwrap_err();
        assert_eq!(twice[0].line, Some(3));
        let lines: Vec<_> = read("b = 1\na = 1\n").unwrap_err().iter().map(|m| m.line).collect();
        assert_eq!(lines, [Some(1), Some(2)]);
        let text = parse(b"profile = 1\n# \xff\n", &[]).unwrap_err();
        assert_eq!(text, [Mistake { line: Some(2), what: Wrong::NotText }]);
    }

    #[test]
    fn an_old_name_is_refused_in_its_line_with_the_new_one() {
        let traps = "stardome:traps";
        let cases = [
            ("\nperfil = \"estricto\"", 2, "\"profile\""),
            ("\nprofile = \"estricto\"", 2, "\"strict\""),
            ("profile = \"básico\"", 1, "\"basic\""),
            ("[modulos]\nclaves = \"no\"", 1, "\"modules\""),
            ("[modules]\nclaves = \"off\"", 2, "\"stardome:secrets\""),
            ("[modules]\ntraps = \"off\"", 2, "\"stardome:traps\""),
            ("[modules]\npaquetes = \"off\"", 2, "\"stardome:packages\""),
            ("[modules.trampas]\na = 1", 1, "\"stardome:traps\""),
            ("[modules]\nconfiguracion = \"off\"", 2, "cannot be changed"),
            ("[modules]\n\"stardome:traps\" = \"no\"", 2, "\"off\""),
            ("[modules]\nstardome:traps = \"off\"", 2, "\"stardome:traps\""),
            ("[modules.stardome:traps]\na = 1", 1, "\"stardome:traps\""),
            ("[[excepciones]]\nen = \"a\"", 1, "\"exceptions\""),
            ("[[exceptions]]\nen = \"a\"\naction = \"off\"", 2, "\"in\""),
            ("[[exceptions]]\nin = \"a\"\naccion = \"off\"", 3, "\"action\""),
            ("[[exceptions]]\nregla = \"a\"\naction = \"off\"", 2, "\"rule\""),
            (
                "[[exceptions]]\naction = \"off\"\nrule = \"trampas/prueba-vacia\"",
                3,
                "\"stardome:traps/empty-test\"",
            ),
            (
                "[[exceptions]]\naction = \"off\"\nrule = \"traps/empty-test\"",
                3,
                "\"stardome:traps/empty-test\"",
            ),
            (
                "[[exceptions]]\naction = \"off\"\nrule = stardome:traps/empty-test",
                3,
                "\"stardome:traps/empty-test\"",
            ),
            (
                "[[exceptions]]\naction = \"off\"\nrule = \"configuracion/rebajada\"",
                3,
                "cannot be changed",
            ),
        ];
        for (text, line, expected) in cases {
            let mistakes = read(text).unwrap_err();
            let shown = Lang::En.reason(&Reason::Configuration(mistakes[0].clone()));
            assert!(shown.starts_with(&format!("{FILE}, line {line}: ")), "{text}\n{shown}");
            assert!(shown.contains(expected), "{text}\n{shown}");
        }
        for text in ["a = \"stardome:traps", "a = 'see stardome:traps", "a = # stardome:traps"] {
            assert!(matches!(read(text).unwrap_err()[0].what, Wrong::Syntax(_)), "{text}");
        }
        assert!(is_impostor("stardome:mine") && is_impostor("Stardome:traps"));
        assert!(!is_impostor(traps) && !is_impostor("company:traps"));
    }

    #[test]
    fn every_new_name_exists() {
        let modules = crate::modules(Lang::Es);
        let rules = modules.iter().flat_map(|module| module.rules()).chain(&RULES);
        for (old, new) in renamed::NAMES {
            let is_rule = rules.clone().any(|rule| *rule == new);
            assert!(is_rule || new == NAME || MODULES.contains(&new), "{old} -> {new}");
        }
        assert!(MODULES.iter().all(|name| renamed::name(name).is_none()));
        assert!(rules.clone().all(|rule| renamed::name(rule).is_none()));
        let new =
            ["stardome:dependencies", "stardome:defenses", "stardome:environment", packages::NAME];
        let later = "stardome:traps/weaker-check";
        let mut old = rules.filter(|rule| !new.contains(&owner(rule)) && **rule != later);
        assert!(old.all(|rule| renamed::NAMES.iter().any(|(_, new)| new == rule)));
    }

    #[test]
    fn every_rule_has_a_short_name() {
        let modules = crate::modules(Lang::Es);
        let rules = modules.iter().flat_map(|module| module.rules()).chain(&RULES);
        for rule in rules.chain(&crate::dismissals::RULES) {
            for lang in [Lang::Es, Lang::En] {
                let name = lang.rule_name(rule).unwrap_or_else(|| panic!("{rule}"));
                assert!(name.chars().count() <= 26, "{name}");
            }
        }
    }

    #[test]
    fn only_a_change_that_asks_for_less_lowers_the_review() {
        let block = "[[exceptions]]\nin = \"src\"\naction = \"block\"\n";
        let off = "[[exceptions]]\nin = \"a\"\naction = \"off\"\n";
        let exact =
            "[[exceptions]]\nrule = \"stardome:traps/swallowed-error\"\naction = \"block\"\n";
        let cases = [
            ("", "profile = \"strict\"", false),
            ("profile = \"strict\"", "", true),
            ("", "profile = \"basic\"", true),
            ("", "ignored_settings = \"block\"", false),
            ("ignored_settings = \"block\"", "ignored_settings = \"warn\"", true),
            ("ignored_settings = \"block\"", "", true),
            ("ignored_settings = \"warn\"", "", false),
            ("", "[modules]\n\"stardome:traps\" = \"block\"", false),
            ("", "[modules]\n\"stardome:traps\" = \"warn\"", true),
            (
                "[modules]\n\"stardome:traps\" = \"off\"",
                "[modules]\n\"stardome:traps\" = \"warn\"",
                false,
            ),
            ("", "[modules]\n\"stardome:secrets\" = \"off\"", true),
            ("", block, false),
            (block, "", true),
            ("", off, true),
            (off, "", false),
            (&format!("{off}{block}"), &format!("{block}{off}"), true),
            (&format!("{off}{block}"), &format!("{off}{block}{off}"), true),
            (exact, &format!("{exact}{block}"), true),
            ("", exact, false),
        ];
        for (old, new, expected) in cases {
            assert_eq!(lowers(old, new), expected, "{old}\n->\n{new}");
        }
    }

    #[test]
    fn the_file_that_init_writes_changes_nothing_until_it_is_edited() {
        let modules = crate::modules(Lang::Es);
        for lang in [Lang::Es, Lang::En] {
            let text = lang.starting_file(modules.iter().map(|module| module.name()), false);
            assert_eq!(read(&text), Ok(Layer::default()), "{text}");
            let is_code = |line: &str| line.contains(" = ") || line.starts_with('[');
            let lines = text.lines().map(|line| line.strip_prefix("# ").unwrap_or(line));
            let code: Vec<_> = lines.filter(|line| is_code(line)).collect();
            let settings = read(&code.join("\n")).unwrap();
            let written = (settings.modules.len(), settings.exceptions.len());
            assert_eq!(written, (modules.len(), 1));
        }
    }
}
