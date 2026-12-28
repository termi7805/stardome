use std::path::Path;
use std::sync::mpsc;
use std::thread;
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};
use toml_edit::{ArrayOfTables, InlineTable, Item, Table};

use super::trial::judged;
use super::{NAME, Rules};
use crate::config::rules::{LONGEST_ID, Rule, When};
use crate::config::{self, FILE, LARGEST, Layer, Mistake, Modules};
use crate::content::{Change, Side};
use crate::edit::{self, Fields, Sheet, fields, text_of};
use crate::git::Repo;
use crate::module::Module;
use crate::scope::{self, Request};
use crate::texts::{Lang, Problem};
use crate::{Limits, clean, dismissals};

const FORMAT: u32 = 1;
const KEYS: [&str; 10] =
    ["id", "text", "pattern", "when", "in", "severity", "message", "fix", "bad", "good"];
const LONGEST_TRIAL: Duration = Duration::from_secs(10);
const MOST_PLACES: usize = 50;
const NAMELESS: &str = "rule";

type Given = Map<String, Value>;

fn told(rule: &Rule) -> Value {
    let kind = if rule.search.is_expression { "pattern" } else { "text" };
    let verdict = judged(rule);
    let mut told = json!({
        "id": rule.id,
        "when": rule.when.word(),
        "in": rule.places.iter().map(|(text, _)| text).collect::<Vec<_>>(),
        "severity": dismissals::level(rule.severity),
        "message": rule.message,
        "fix": rule.fix,
        "bad": rule.bad,
        "good": rule.good,
        "trial": {
            "state": verdict.word(),
            "quiet": verdict.quiet,
            "loud": verdict.loud,
        },
    });
    told[kind] = rule.search.written.clone().into();
    told
}

pub fn list(
    json: bool,
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let repo = Repo::find(folder, limits.git)?;
    let kept = scope::kept(&repo, limits, FILE, LARGEST)?;
    let read = |text: &Result<Option<Vec<u8>>, config::Wrong>| match text {
        Ok(text) => config::parse(text.as_deref().unwrap_or_default(), modules),
        Err(what) => Err(vec![Mistake { line: None, what: what.clone() }]),
    };
    let split = |read: Result<Layer, Vec<Mistake>>| match read {
        Ok(layer) => (layer, Vec::new()),
        Err(mistakes) => (Layer::default(), mistakes),
    };
    let ((now, mistakes), (base, in_base)) =
        (split(read(&kept.folder)), split(read(&kept.accepted)));
    let has_base = kept.tip.is_some();
    let state = |rule: &Rule| match base.rules().iter().find(|one| one.id == rule.id) {
        _ if !has_base => "applied",
        Some(one) if one == rule => "applied",
        Some(_) => "changed",
        None => "pending",
    };
    let is_gone = |rule: &&Rule| !now.rules().iter().any(|one| one.id == rule.id);
    let gone = base.rules().iter().filter(|_| has_base && mistakes.is_empty()).filter(is_gone);
    let all = now.rules().iter().map(|rule| (rule, state(rule)));
    let all: Vec<_> = all.chain(gone.map(|rule| (rule, "removed"))).collect();
    if !json {
        if !mistakes.is_empty() {
            return Err(Problem::Settings(mistakes));
        }
        return Ok(lang.rule_list(&all));
    }
    let one = |(rule, state): &(&Rule, &str)| {
        let mut told = told(rule);
        told["state"] = (*state).into();
        told
    };
    let base = kept.base();
    let told = json!({
        "format": FORMAT,
        "file": FILE,
        "base": base,
        "stamp": edit::stamp(kept.folder.as_ref().ok().and_then(|text| text.as_deref())),
        "mistakes": lang.mistakes(FILE, &mistakes),
        "baseMistakes": lang.mistakes(FILE, &in_base),
        "rules": all.iter().map(one).collect::<Vec<_>>(),
    });
    Ok(format!("{told}\n"))
}

fn alone(fields: &Fields, modules: Modules) -> Result<Rule, Vec<Mistake>> {
    let (mut table, mut rules) = (Table::new(), ArrayOfTables::new());
    edit::fill(&mut table, &KEYS, fields);
    rules.push(table);
    let mut file = toml_edit::DocumentMut::new();
    file.insert(NAME, Item::ArrayOfTables(rules));
    let layer = config::parse(file.to_string().as_bytes(), modules);
    let without_lines = |mistakes: Vec<Mistake>| {
        mistakes.into_iter().map(|one| Mistake { line: None, ..one }).collect::<Vec<_>>()
    };
    Ok(layer.map_err(without_lines)?.rules()[0].clone())
}

fn id_for(message: &str, layer: &Layer) -> String {
    let plain = |letter: char| match letter {
        'á' | 'à' | 'ä' | 'â' | 'ã' => 'a',
        'é' | 'è' | 'ë' | 'ê' => 'e',
        'í' | 'ì' | 'ï' | 'î' => 'i',
        'ó' | 'ò' | 'ö' | 'ô' | 'õ' => 'o',
        'ú' | 'ù' | 'ü' | 'û' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        'a'..='z' | '0'..='9' => letter,
        _ => '-',
    };
    let text: String = message.to_lowercase().chars().map(plain).collect();
    let mut id = String::new();
    for word in text.split('-').filter(|word| !word.is_empty()) {
        if id.len() + word.len() + 4 > LONGEST_ID {
            break;
        }
        id = if id.is_empty() { word.to_string() } else { format!("{id}-{word}") };
    }
    let id = if id.is_empty() { NAMELESS.to_string() } else { id };
    let is_free = |id: &str| !layer.rules().iter().any(|rule| rule.id == id);
    let more = (2..).map(|number| format!("{id}-{number}"));
    std::iter::once(id.clone()).chain(more).find(|id| is_free(id)).unwrap_or(id)
}

pub fn save(
    (asked, expected): (Option<&str>, Option<&str>),
    mut given: Given,
    json: bool,
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let sheet = Sheet::open(folder, expected, modules, limits, lang)?;
    let at = asked.map(|asked| position(&sheet.layer, asked)).transpose()?;
    if text_of(&given, "id").is_none() {
        let id = match at {
            Some(at) => sheet.layer.rules()[at].id.clone(),
            None => id_for(&text_of(&given, "message").unwrap_or_default(), &sheet.layer),
        };
        given.insert("id".to_string(), id.into());
    }
    let fields = fields(&given, &KEYS)?;
    let rule = alone(&fields, modules).map_err(Problem::WrongRule)?;
    let mut file = edit::document(&sheet.text)?;
    let rules = file.entry(NAME).or_insert_with(|| Item::ArrayOfTables(ArrayOfTables::new()));
    let odd = || Problem::NotEditable(NAME.to_string());
    match (rules, at) {
        (Item::ArrayOfTables(rules), Some(at)) => {
            edit::fill(rules.get_mut(at).ok_or_else(odd)?, &KEYS, &fields);
        }
        (Item::ArrayOfTables(rules), None) => {
            let mut table = Table::new();
            edit::fill(&mut table, &KEYS, &fields);
            rules.push(table);
        }
        (rules, at) => {
            let rules = rules.as_array_mut().ok_or_else(odd)?;
            let mut new = InlineTable::new();
            let table = match at {
                None => &mut new,
                Some(at) => {
                    let table = rules.get_mut(at).and_then(toml_edit::Value::as_inline_table_mut);
                    table.ok_or_else(odd)?
                }
            };
            edit::fill(table, &KEYS, &fields);
            if at.is_none() {
                rules.push(new);
            }
        }
    }
    let old = at.map(|at| sheet.layer.rules()[at].id.clone());
    let new = edit::like(&file.to_string(), &sheet.text);
    let ids: Vec<_> = old.into_iter().chain([rule.id.clone()]).collect();
    let same = |layer: &Layer| layer.without_rules(&ids);
    let stamp = sheet.save(&new, same, modules, limits)?;
    Ok(done(json, "saved", &rule, stamp, lang.rule_saved(&rule.name())))
}

fn done(json: bool, state: &str, rule: &Rule, stamp: String, text: String) -> String {
    match json {
        true => {
            let told = json!({
                "format": FORMAT, "state": state, "id": rule.id, "stamp": stamp, "text": text,
            });
            format!("{told}\n")
        }
        false => format!("{text}\n"),
    }
}

fn position(layer: &Layer, asked: &str) -> Result<usize, Problem> {
    let id = asked.strip_prefix(NAME).and_then(|rest| rest.strip_prefix('/')).unwrap_or(asked);
    layer.rules().iter().position(|rule| rule.id == id).ok_or_else(|| Problem::UnknownOwnRule {
        asked: asked.to_string(),
        known: layer.rules().iter().map(|rule| rule.id.clone()).collect(),
    })
}

pub fn remove(
    (asked, expected): (&str, Option<&str>),
    json: bool,
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let sheet = Sheet::open(folder, expected, modules, limits, lang)?;
    let at = position(&sheet.layer, asked)?;
    let rule = sheet.layer.rules()[at].clone();
    let mut file = edit::document(&sheet.text)?;
    let new = match file.get_mut(NAME) {
        Some(Item::ArrayOfTables(_)) => {
            let table = config::table(&sheet.text).map_err(Problem::Settings)?;
            let rules = table.get_ref().get(NAME).and_then(|rules| rules.get_ref().as_array());
            let rule = rules.and_then(|rules| rules.get(at)?.get_ref().as_table());
            let ends = rule.and_then(edit::ends);
            let (first, last) = ends.ok_or_else(|| Problem::NotEditable(NAME.to_string()))?;
            edit::without(&sheet.text, first, last)
        }
        rules => {
            if let Some(rules) = rules.and_then(Item::as_array_mut) {
                rules.remove(at);
            }
            edit::like(&file.to_string(), &sheet.text)
        }
    };
    let ids = [rule.id.clone()];
    let stamp = sheet.save(&new, |layer| layer.without_rules(&ids), modules, limits)?;
    Ok(done(json, "removed", &rule, stamp, lang.rule_removed(&rule.name())))
}

pub fn attempt(
    mut given: Given,
    json: bool,
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    for key in ["id", "message"] {
        if text_of(&given, key).is_none() {
            given.insert(key.to_string(), NAMELESS.into());
        }
    }
    let rule = match alone(&fields(&given, &KEYS)?, modules) {
        Ok(rule) => rule,
        Err(mistakes) if json => {
            let mistakes = lang.bare(&mistakes);
            let told = json!({"format": FORMAT, "mistakes": mistakes});
            return Ok(format!("{told}\n"));
        }
        Err(mistakes) => return Err(Problem::WrongRule(mistakes)),
    };
    let limit = limits.module.min(LONGEST_TRIAL);
    let deadline = Instant::now() + limit;
    let (sender, receiver) = mpsc::channel();
    let (folder, limits) = (folder.to_path_buf(), limits.clone());
    let (modules, asked) = (modules.to_vec(), rule.clone());
    thread::spawn(move || {
        let verdict = judged(&asked);
        let reports = |examples: &[String], odd: &[usize], usual: bool| {
            let one = |at| usual != odd.contains(&(at + 1));
            (0..examples.len()).map(one).collect::<Vec<_>>()
        };
        let bad = reports(&asked.bad, &verdict.quiet, true);
        let good = reports(&asked.good, &verdict.loud, false);
        let _ = sender.send(json!({"state": verdict.word(), "bad": bad, "good": good}));
        let _ = sender.send(places(asked, &folder, &modules, &limits, deadline, lang));
    });
    let next = || {
        let left = deadline.saturating_duration_since(Instant::now());
        receiver.recv_timeout(left).ok()
    };
    let (trial, found) = (next(), next());
    let slow = trial.is_none() || found.is_none();
    let told = json!({
        "format": FORMAT,
        "mistakes": [],
        "trial": trial,
        "project": found,
        "slow": slow,
    });
    Ok(match json {
        true => format!("{told}\n"),
        false => lang.attempted(&told),
    })
}

fn places(
    mut rule: Rule,
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    deadline: Instant,
    lang: Lang,
) -> Value {
    if rule.when == When::Removed {
        rule.when = When::Added;
    }
    let failed = |why: String| json!({"error": why});
    let collected = match scope::collect(folder, &Request::Everything, modules, limits) {
        Ok(collected) => collected.scope,
        Err(problem) => return failed(lang.problem(&problem)),
    };
    let change = &collected.worktree;
    let report = match (Rules { rules: vec![rule], lang }).review(change, deadline) {
        Ok(report) => report,
        Err(why) => return failed(why),
    };
    let one = |finding: &crate::Finding| {
        let line = line_of(change, finding);
        json!({"path": finding.location.path.shown(), "line": line})
    };
    json!({
        "count": report.findings.len(),
        "places": report.findings.iter().take(MOST_PLACES).map(one).collect::<Vec<_>>(),
        "complete": collected.unreviewed.is_empty() && report.unreviewed.is_empty(),
    })
}

fn line_of(change: &Change, finding: &crate::Finding) -> Option<usize> {
    let file = change.file(Side::After, &finding.location.path)?;
    let start = finding.location.range.as_ref()?.start;
    Some(file.after.as_ref()?.line_of(start))
}

impl Lang {
    fn rule_list(self, all: &[(&Rule, &str)]) -> String {
        if all.is_empty() {
            return format!("{}\n", self.no_rules());
        }
        let one = |(rule, state): &(&Rule, &str)| {
            let state = match *state {
                "applied" => self.pick("en uso", "in use"),
                "changed" => self.pick(
                    "cambiada, sin llegar a la rama base",
                    "changed, not in the base branch yet",
                ),
                "removed" => {
                    self.pick("quitada, sigue en la rama base", "removed, still in the base branch")
                }
                _ => self.pick("todavía no en la rama base", "not in the base branch yet"),
            };
            format!("{}: {state}. {}\n", rule.name(), clean::text(&rule.message))
        };
        all.iter().map(one).collect()
    }

    fn rule_saved(self, rule: &str) -> String {
        self.pick(
            format!("{rule} está en {FILE}. Contará cuando llegue a la rama base."),
            format!("{rule} is in {FILE}. It will count once it reaches the base branch."),
        )
    }

    fn rule_removed(self, rule: &str) -> String {
        self.pick(
            format!("{rule} ya no está en {FILE}. Dejará de contar cuando llegue a la rama base."),
            format!("{rule} is no longer in {FILE}. It stops counting once that reaches the base branch."),
        )
    }

    fn attempted(self, told: &Value) -> String {
        let state = match told["trial"]["state"].as_str() {
            Some("right") => self.pick("Los ejemplos salen bien.", "The examples are right."),
            Some("wrong") => self.pick("Algún ejemplo falla.", "Some example fails."),
            Some(_) => self.pick("Sin ejemplos.", "No examples."),
            None => self.pick("Se ha acabado el tiempo.", "Time ran out."),
        };
        let project = &told["project"];
        let count = project["count"].as_u64().unwrap_or(0);
        let mut text = format!("{state}\n");
        text += &match project["error"].as_str() {
            Some(why) => format!("{why}\n"),
            None if project.is_null() => {
                format!(
                    "{}\n",
                    self.pick(
                        "El proyecto no se ha mirado entero.",
                        "The project was not fully looked at."
                    )
                )
            }
            None => self.pick(
                format!("Coincidencias en el proyecto: {count}\n"),
                format!("Matches in the project: {count}\n"),
            ),
        };
        for place in project["places"].as_array().into_iter().flatten() {
            let path = place["path"].as_str().unwrap_or_default();
            text += &match place["line"].as_u64() {
                Some(line) => format!("  {path}:{line}\n"),
                None => format!("  {path}\n"),
            };
        }
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_id_comes_from_the_message() {
        let id = |text| id_for(text, &Layer::default());
        assert_eq!(id("Usa https para conectarte"), "usa-https-para-conectarte");
        assert_eq!(id("¡Añade más señales!"), "anade-mas-senales");
        assert_eq!(id("日本"), "rule");
        assert!(id(&"word ".repeat(40)).len() <= LONGEST_ID);
        let known = config::parse(b"[[rules]]\nid = \"a\"\ntext = \"x\"\nmessage = \"A\"\n", &[]);
        assert_eq!(id_for("A", &known.unwrap()), "a-2");
    }
}
