mod pattern;

use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::sync::Arc;

use toml::Spanned;
use toml::de::{DeTable, DeValue};

use crate::content::{Change, File, RepoPath, Side, Version};
use crate::dismissals;
use crate::module::{Finding, Location, Module, Severity};
use crate::texts::{Lang, Reason};
use pattern::Pattern;

pub const FILE: &str = "stardome.toml";
pub const LARGEST: u64 = 64 << 10;
pub const NAME: &str = "configuracion";
pub const RULES: [&str; 3] =
    ["configuracion/rebajada", "configuracion/no-valida", "configuracion/cambiada"];

const MODULES: [&str; 8] =
    ["claves", "trampas", "agentes", "dependencias", "defensas", "entorno", "patrones", "paquetes"];

type Modules<'a> = &'a [Arc<dyn Module>];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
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
pub struct Settings {
    pub profile: Profile,
    modules: BTreeMap<String, Action>,
    exceptions: Vec<Exception>,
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
    Module(String),
    Rule(String),
    Pattern(String),
    NoTarget,
    NoAction,
    TwoTargets,
    AlwaysOn,
    OwnRules,
    OwnModule(String),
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
}

pub struct Applied {
    pub settings: Settings,
    pub source: Source,
    pub found: bool,
    pub mistakes: Vec<Mistake>,
    pub other_in_folder: bool,
}

pub enum Lowered {
    Threshold,
    Module(String, Action),
    Added(Exception),
    Removed(Exception),
    Order,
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
}

impl Applied {
    pub fn new(written: Written, modules: Modules) -> Self {
        let Written { source, text, other_in_folder } = written;
        let found = !matches!(text, Ok(None));
        let settings = match text {
            Ok(None) => Ok(Settings::default()),
            Ok(Some(text)) => parse(&text, modules),
            Err(what) => Err(vec![Mistake { line: None, what }]),
        };
        let (settings, mistakes) = match settings {
            Ok(settings) => (settings, Vec::new()),
            Err(mistakes) => (Settings::default(), mistakes),
        };
        Self { settings, source, found, mistakes, other_in_folder }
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

impl Settings {
    fn threshold(&self) -> Severity {
        match self.profile {
            Profile::Strict => Severity::Medium,
            _ => Severity::High,
        }
    }

    pub fn level(&self, module: &str) -> Action {
        let usual = match (self.profile, module) {
            (Profile::Basic, "claves" | "agentes") => Action::Block,
            (Profile::Basic, _) => Action::Warn,
            _ => Action::Block,
        };
        self.modules.get(module).copied().unwrap_or(usual)
    }

    pub fn treatment(&self, module: &str, rule: &str, path: &RepoPath) -> Treatment {
        let last = self.exceptions.iter().rev().find(|exception| {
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
        let wakes = |one: &Exception| one.action != Action::Off && one.concerns(module);
        self.level(module) != Action::Off || self.exceptions.iter().any(wakes)
    }

    pub fn reads(&self, module: &dyn Module, path: &RepoPath) -> bool {
        let is_on = |rule: &str| self.treatment(module.name(), rule, path) != Treatment::Off;
        match module.rules() {
            [] => is_on(""),
            rules => rules.iter().any(|rule| is_on(rule)),
        }
    }

    pub fn missing(&self, modules: Modules) -> BTreeSet<String> {
        let asked = self.modules.iter().filter(|(_, action)| **action != Action::Off);
        let asked = asked.map(|(name, _)| &name[..]);
        let exceptions = self.exceptions.iter().filter(|one| one.action != Action::Off);
        let excepted = exceptions.filter_map(|one| match &one.target {
            Target::Everything => None,
            Target::Module(name) => Some(&name[..]),
            Target::Rule(rule) => Some(owner(rule)),
        });
        let missing = asked.chain(excepted).filter(|name| !is_available(modules, name));
        missing.map(str::to_string).collect()
    }

    fn lowered_by(&self, new: &Self, modules: Modules) -> Vec<Lowered> {
        let mut lowered = Vec::new();
        if new.threshold() > self.threshold() {
            lowered.push(Lowered::Threshold);
        }
        let names: BTreeSet<_> =
            MODULES.into_iter().chain(modules.iter().map(|module| module.name())).collect();
        for name in names {
            if new.level(name) < self.level(name) {
                lowered.push(Lowered::Module(name.to_string(), new.level(name)));
            }
        }
        let exact =
            |one: &Exception| one.action == Action::Block && matches!(one.target, Target::Rule(_));
        let had_exact = self.exceptions.iter().any(exact);
        let is_safe = |one: &Exception| one.action == Action::Block && (exact(one) || !had_exact);
        let (kept, added): (Vec<_>, Vec<_>) =
            new.exceptions.iter().partition(|one| self.exceptions.contains(one));
        let (stayed, removed): (Vec<_>, Vec<_>) =
            self.exceptions.iter().partition(|one| new.exceptions.contains(one));
        let added = added.into_iter().filter(|one| !is_safe(one)).cloned();
        let removed = removed.into_iter().filter(|one| one.action != Action::Off).cloned();
        lowered.extend(added.map(Lowered::Added));
        lowered.extend(removed.map(Lowered::Removed));
        if kept != stayed {
            lowered.push(Lowered::Order);
        }
        lowered
    }
}

pub fn owner(rule: &str) -> &str {
    rule.split_once('/').map_or(rule, |(module, _)| module)
}

fn is_available(modules: Modules, name: &str) -> bool {
    modules.iter().any(|module| module.name() == name)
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
            false => Wrong::Syntax(error.message().to_string()),
        };
        vec![Mistake { line, what }]
    })
}

pub fn line_at(bytes: &[u8], at: usize) -> usize {
    bytes[..at.min(bytes.len())].iter().filter(|byte| **byte == b'\n').count() + 1
}

pub fn parse(bytes: &[u8], modules: Modules) -> Result<Settings, Vec<Mistake>> {
    let text = text(bytes, LARGEST)?;
    let table = table(text)?;
    let mut reader = Reader { text, modules, wrong: Vec::new() };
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
    wrong: Vec<(usize, Wrong)>,
}

type Value<'a> = Spanned<DeValue<'a>>;

impl Reader<'_> {
    fn settings(&mut self, table: &DeTable) -> Settings {
        let mut settings = Settings::default();
        for (key, value) in table {
            let at = key.span().start;
            match (&key.get_ref()[..], value.get_ref()) {
                ("perfil", _) => {
                    settings.profile = self.profile(value).unwrap_or_default();
                }
                ("modulos", DeValue::Table(table)) => settings.modules = self.levels(table),
                ("excepciones", DeValue::Array(items)) => {
                    settings.exceptions =
                        items.iter().filter_map(|item| self.exception(item)).collect();
                }
                (key @ ("modulos" | "excepciones"), _) => {
                    self.wrong.push((at, Wrong::Kind(key.to_string())));
                }
                ("reglas", _) => self.wrong.push((at, Wrong::OwnRules)),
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
            Some("basico" | "básico") => Some(Profile::Basic),
            Some("recomendado") => Some(Profile::Recommended),
            Some("estricto") => Some(Profile::Strict),
            _ => None,
        };
        if profile.is_none() {
            self.wrong.push((value.span().start, Wrong::Profile(self.shown(value))));
        }
        profile
    }

    fn action(&mut self, value: &Value) -> Option<Action> {
        let action = match value.get_ref().as_str() {
            Some("bloquea") => Some(Action::Block),
            Some("avisa") => Some(Action::Warn),
            Some("no") => Some(Action::Off),
            _ => None,
        };
        if action.is_none() {
            self.wrong.push((value.span().start, Wrong::Action(self.shown(value))));
        }
        action
    }

    fn levels(&mut self, table: &DeTable) -> BTreeMap<String, Action> {
        let mut levels = BTreeMap::new();
        for (key, value) in table {
            let (name, at) = (key.get_ref().to_string(), key.span().start);
            if value.get_ref().is_table() {
                self.wrong.push((at, Wrong::OwnModule(name)));
            } else if self.is_module(&name, at)
                && let Some(action) = self.action(value)
            {
                levels.insert(name, action);
            }
        }
        levels
    }

    fn is_module(&mut self, name: &str, at: usize) -> bool {
        let known = MODULES.contains(&name) || is_available(self.modules, name);
        match (known, name) {
            (true, _) => {}
            (false, NAME | dismissals::NAME) => self.wrong.push((at, Wrong::AlwaysOn)),
            (false, _) => self.wrong.push((at, Wrong::Module(name.to_string()))),
        }
        known
    }

    fn is_rule(&mut self, rule: &str, at: usize) -> bool {
        let name = owner(rule);
        if [NAME, dismissals::NAME].contains(&name) {
            self.wrong.push((at, Wrong::AlwaysOn));
            return false;
        }
        let module = self.modules.iter().find(|module| module.name() == name);
        let known = match module {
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
            self.wrong.push((value.span().start, Wrong::Kind("excepciones".to_string())));
            return None;
        };
        let known = self.wrong.len();
        let start = table.iter().map(|(key, _)| key.span().start).min();
        let start = start.unwrap_or(value.span().start);
        let (mut target, mut inside, mut action) = (None, None, None);
        for (key, value) in table {
            let (key, at) = (&key.get_ref()[..], key.span().start);
            if key == "accion" {
                action = self.action(value);
                continue;
            }
            if !matches!(key, "en" | "modulo" | "regla") {
                self.wrong.push((at, Wrong::Key(key.to_string())));
                continue;
            }
            let Some(text) = value.get_ref().as_str() else {
                self.wrong.push((at, Wrong::Kind(key.to_string())));
                continue;
            };
            if key == "en" {
                match Pattern::new(text) {
                    Some(pattern) => inside = Some((text.to_string(), pattern)),
                    None => self.wrong.push((at, Wrong::Pattern(text.to_string()))),
                }
                continue;
            }
            let new = match key {
                "modulo" if self.is_module(text, at) => Target::Module(text.to_string()),
                "regla" if self.is_rule(text, at) => Target::Rule(text.to_string()),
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

pub fn review(change: &Change, modules: Modules, lang: Lang) -> Option<Finding> {
    let path = RepoPath::new(FILE);
    let Edited { how, side, file, before, after } = edited(change, &path)?;
    let read = |version: Option<&Arc<Version>>| match version {
        None => Ok(Settings::default()),
        Some(version) if version.symlink => Err(vec![Mistake { line: None, what: Wrong::Link }]),
        Some(version) => parse(version.bytes(), modules),
    };
    let old = read(before).unwrap_or_default();
    let (lowered, mistakes, missing) = match read(after) {
        Ok(new) => (old.lowered_by(&new, modules), Vec::new(), new.missing(modules)),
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
    let (explanation, fix) = lang.configuration_changed(&Fact { how, lowered, mistakes, missing });
    let location = Location { path, side, range };
    let (rule, fix) = (rule.to_string(), fix.to_string());
    Some(Finding {
        rule,
        severity,
        location,
        explanation,
        fix,
        was: None,
        context: None,
        detail: String::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(text: &str) -> Result<Settings, Vec<Mistake>> {
        parse(text.as_bytes(), &crate::modules(Lang::Es))
    }

    fn lowers(old: &str, new: &str) -> bool {
        let modules = crate::modules(Lang::Es);
        !read(old).unwrap().lowered_by(&read(new).unwrap(), &modules).is_empty()
    }

    #[test]
    fn every_mistake_has_its_line() {
        let cases = [
            ("perfil = \"duro\"", 1, Wrong::Profile("duro".into())),
            ("\nperfil = 3", 2, Wrong::Profile("3".into())),
            ("\n\nmodulo = 1", 3, Wrong::Key("modulo".into())),
            ("modulos = 1", 1, Wrong::Kind("modulos".into())),
            ("[modulos]\ntrampas = false", 2, Wrong::Action("false".into())),
            ("[modulos]\ntrampa = \"no\"", 2, Wrong::Module("trampa".into())),
            ("[modulos]\nconfiguracion = \"no\"", 2, Wrong::AlwaysOn),
            ("[modulos.empresa]\norden = \"x\"", 1, Wrong::OwnModule("empresa".into())),
            ("\n[[reglas]]\nid = \"a\"", 2, Wrong::OwnRules),
            ("[excepciones]\nen = \"a\"", 1, Wrong::Kind("excepciones".into())),
            ("[[excepciones]]\nen = \"a\"", 2, Wrong::NoAction),
            ("[[excepciones]]\naccion = \"no\"", 2, Wrong::NoTarget),
            ("[[excepciones]]\nen = \"../a\"\naccion = \"no\"", 2, Wrong::Pattern("../a".into())),
            ("[[excepciones]]\nregla = \"trampas/x\"", 2, Wrong::Rule("trampas/x".into())),
            ("[[excepciones]]\nregla = \"trampas\"", 2, Wrong::Rule("trampas".into())),
            ("[[excepciones]]\nregla = \"configuracion/rebajada\"", 2, Wrong::AlwaysOn),
            (
                "[[excepciones]]\nmodulo = \"trampas\"\nregla = \"trampas/prueba-vacia\"",
                3,
                Wrong::TwoTargets,
            ),
        ];
        for (text, line, what) in cases {
            assert_eq!(read(text), Err(vec![Mistake { line: Some(line), what }]), "{text}");
        }
        let broken = read("perfil = \"estricto\"\n[modulos\n").unwrap_err();
        assert!(matches!(broken[0], Mistake { line: Some(2), what: Wrong::Syntax(_) }));
        let twice = read("[modulos]\ntrampas = \"no\"\ntrampas = \"no\"\n").unwrap_err();
        assert_eq!(twice[0].line, Some(3));
        let lines: Vec<_> = read("b = 1\na = 1\n").unwrap_err().iter().map(|m| m.line).collect();
        assert_eq!(lines, [Some(1), Some(2)]);
        let text = parse(b"perfil = 1\n# \xff\n", &[]).unwrap_err();
        assert_eq!(text, [Mistake { line: Some(2), what: Wrong::NotText }]);
    }

    #[test]
    fn only_a_change_that_asks_for_less_lowers_the_review() {
        let block = "[[excepciones]]\nen = \"src\"\naccion = \"bloquea\"\n";
        let off = "[[excepciones]]\nen = \"a\"\naccion = \"no\"\n";
        let exact = "[[excepciones]]\nregla = \"trampas/error-ignorado\"\naccion = \"bloquea\"\n";
        let cases = [
            ("", "perfil = \"estricto\"", false),
            ("perfil = \"estricto\"", "", true),
            ("", "perfil = \"basico\"", true),
            ("", "[modulos]\ntrampas = \"bloquea\"", false),
            ("", "[modulos]\ntrampas = \"avisa\"", true),
            ("[modulos]\ntrampas = \"no\"", "[modulos]\ntrampas = \"avisa\"", false),
            ("", "[modulos]\nclaves = \"no\"", true),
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
            let text = lang.starting_file(modules.iter().map(|module| module.name()));
            assert_eq!(read(&text), Ok(Settings::default()), "{text}");
            let is_code = |line: &str| line.contains(" = ") || line.starts_with('[');
            let lines = text.lines().map(|line| line.strip_prefix("# ").unwrap_or(line));
            let code: Vec<_> = lines.filter(|line| is_code(line)).collect();
            let settings = read(&code.join("\n")).unwrap();
            let written = (settings.modules.len(), settings.exceptions.len());
            assert_eq!(written, (modules.len(), 1));
        }
    }
}
