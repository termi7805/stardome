use std::collections::BTreeSet;
use std::path::Path;
use std::sync::LazyLock;

use serde_json::{Value, json};
use toml::Spanned;
use toml::de::DeValue;

use super::counted::{self, RECENT, REPEATS, Tally, Trend};
use super::instructions::{self, Addition, NAMES};
use super::store::{Author, Decision, Project, Store};
use super::{FORMAT, date, home, store, today};
use crate::git::Repo;
use crate::texts::{Lang, Problem};
use crate::{Limits, clean, config};

const CATALOG: &str = include_str!("../../data/guidelines.toml");

pub struct Guideline {
    pub id: String,
    pub rules: Vec<String>,
    pub text: String,
}

pub enum Step {
    List,
    Accept { id: String, files: Vec<String>, code: Option<String> },
    Reject(String),
    Remove(String),
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum State {
    Suggested,
    Accepted,
    Rejected,
}

pub struct Shown<'a> {
    pub guideline: &'a Guideline,
    pub state: State,
    pub text: &'a str,
    pub seen: Tally,
    pub decided: Option<u64>,
    pub files: Vec<&'static str>,
    pub effect: Option<Effect>,
}

pub struct Effect {
    pub before: Tally,
    pub after: Tally,
    pub trend: Trend,
    pub same_authors: bool,
}

static ALL: LazyLock<Vec<Guideline>> = LazyLock::new(|| {
    let Ok(table) = config::table(CATALOG) else { return Vec::new() };
    let list = table.get_ref().get("guidelines").and_then(|list| list.get_ref().as_array());
    let text = |value: &Spanned<DeValue>| value.get_ref().as_str().map(str::to_string);
    let read = |one: &Spanned<DeValue>| {
        let one = one.get_ref().as_table()?;
        let rules = one.get("rules")?.get_ref().as_array()?;
        Some(Guideline {
            id: text(one.get("id")?)?,
            rules: rules.iter().map(text).collect::<Option<_>>()?,
            text: text(one.get("text")?)?,
        })
    };
    list.into_iter().flatten().filter_map(read).collect()
});

impl Guideline {
    fn rules(&self) -> Vec<&str> {
        self.rules.iter().map(String::as_str).collect()
    }

    fn seen(&self, project: &Project) -> Tally {
        let extra = project.changes.len().saturating_sub(RECENT);
        counted::tally(project.changes[extra..].iter(), &self.rules(), None)
    }
}

fn decision<'a>(project: &'a Project, id: &str) -> Option<&'a Decision> {
    project.decisions.iter().find(|one| one.id == id)
}

fn state(project: &Project, guideline: &Guideline) -> Option<State> {
    match decision(project, &guideline.id) {
        Some(one) if one.accepted => Some(State::Accepted),
        Some(_) => Some(State::Rejected),
        None if guideline.seen(project).changes >= REPEATS => Some(State::Suggested),
        None => None,
    }
}

pub fn suggested(project: &Project) -> impl Iterator<Item = &'static Guideline> {
    ALL.iter().filter(|one| state(project, one) == Some(State::Suggested))
}

fn effect(project: &Project, guideline: &Guideline, since: u64) -> Effect {
    let at = project.changes.partition_point(|one| one.number < since);
    let (before, after) = project.changes.split_at(at);
    let authors = |changes: &[store::Reviewed]| {
        changes.iter().flat_map(|one| one.authors.clone()).collect::<BTreeSet<Author>>()
    };
    let same_authors = authors(before) == authors(after);
    let count =
        |changes: &[store::Reviewed]| counted::tally(changes.iter(), &guideline.rules(), None);
    let (before, after) = (count(before), count(after));
    Effect { trend: counted::trend(before, after), before, after, same_authors }
}

fn shown<'a>(project: &'a Project, root: &Path) -> Vec<Shown<'a>> {
    let mut list: Vec<_> = ALL
        .iter()
        .filter_map(|guideline| {
            let state = state(project, guideline)?;
            let decided = decision(project, &guideline.id);
            let text = decided.map_or(&guideline.text[..], |one| &one.text);
            let accepted = decided.filter(|one| one.accepted);
            Some(Shown {
                guideline,
                state,
                text,
                seen: guideline.seen(project),
                decided: decided.map(|one| one.day),
                files: instructions::holders(root, text),
                effect: accepted.map(|one| effect(project, guideline, one.since)),
            })
        })
        .collect();
    list.sort_by_key(|one| (one.state as u8, std::cmp::Reverse(one.seen.changes)));
    list
}

fn tally(Tally { changes, of, .. }: Tally) -> Value {
    json!({"changes": changes, "of": of})
}

fn told(one: &Shown, lang: Lang) -> Value {
    let effect = |effect: &Effect| {
        json!({
            "trend": match effect.trend {
                Trend::Few => "few",
                Trend::Unclear => "unclear",
                Trend::Lower => "lower",
                Trend::Higher => "higher",
            },
            "before": tally(effect.before),
            "after": tally(effect.after),
            "sameAuthors": effect.same_authors,
            "text": lang.effect(effect),
        })
    };
    json!({
        "id": one.guideline.id,
        "state": match one.state {
            State::Suggested => "suggested",
            State::Accepted => "accepted",
            State::Rejected => "rejected",
        },
        "text": clean::text(one.text),
        "reason": lang.guideline_reason(one),
        "rules": one.guideline.rules,
        "changes": one.seen.changes,
        "of": one.seen.of,
        "decided": one.decided.map(date),
        "files": one.files,
        "effect": one.effect.as_ref().map(effect),
    })
}

fn code(id: &str, additions: &[Addition]) -> String {
    let mut parts = vec![id.as_bytes()];
    for one in additions {
        let creates: &[u8] = if one.creates { b"new" } else { b"old" };
        parts.extend([one.file.as_bytes(), creates, one.result.as_bytes()]);
    }
    store::digest(&parts)[..8].to_string()
}

fn known(asked: &str) -> Result<&'static Guideline, Problem> {
    ALL.iter().find(|one| one.id == asked).ok_or_else(|| Problem::UnknownGuideline {
        asked: asked.to_string(),
        known: ALL.iter().map(|one| one.id.clone()).collect(),
    })
}

fn files(asked: &[String]) -> Result<Vec<&'static str>, Problem> {
    let known = |asked: &String| {
        let found = NAMES.into_iter().find(|name| name == asked);
        found.ok_or_else(|| Problem::UnknownInstructions { asked: asked.clone(), known: &NAMES })
    };
    let mut files = asked.iter().map(known).collect::<Result<Vec<_>, _>>()?;
    files.sort_unstable();
    files.dedup();
    Ok(files)
}

pub fn guidelines(
    step: &Step,
    json: bool,
    folder: &Path,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let store = Store::new(limits.history.as_deref()).map_err(Problem::History)?;
    let repo = Repo::find(folder, limits.git)?;
    let (home, root) = (home(&repo)?, &repo.root);
    let id = store::id(&home);
    let project = store.read(&id).map_err(Problem::History)?.unwrap_or_default();
    let decide = |id: &str, text: &str, accepted: bool| {
        let change = |project: &mut Project| {
            let old = decision(project, id).filter(|one| one.accepted && accepted);
            let since = old.map_or(project.next, |one| one.since);
            let day = old.map_or(today(), |one| one.day);
            project.decisions.retain(|one| one.id != id);
            let (id, text) = (id.to_string(), text.to_string());
            project.decisions.push(Decision { id, accepted, day, since, text });
        };
        store.change(&home, change).map_err(Problem::History)
    };
    let done = |state: &str, files: &[&str], text: String| match json {
        true => format!(
            "{}\n",
            json!({"format": FORMAT, "state": state, "files": files, "text": text.trim_end()})
        ),
        false => text,
    };
    match step {
        Step::List => {
            let list = shown(&project, root);
            if !json {
                return Ok(lang.guidelines_shown(store.is_on(), &list));
            }
            let told = json!({
                "format": FORMAT,
                "on": store.is_on(),
                "project": id,
                "reviewed": project.changes.len(),
                "guidelines": list.iter().map(|one| told(one, lang)).collect::<Vec<_>>(),
            });
            Ok(format!("{told}\n"))
        }
        Step::Accept { id, files: asked, code: given } => {
            let guideline = known(id)?;
            if state(&project, guideline).is_none() {
                return Err(Problem::NotSuggested(id.clone()));
            }
            let text = &guideline.text;
            let additions = instructions::additions(root, &files(asked)?, text)
                .map_err(Problem::Instructions)?;
            let code = code(id, &additions);
            let Some(given) = given else {
                let change = |one: &Addition| {
                    json!({
                        "file": one.file,
                        "creates": one.creates,
                        "line": one.line,
                        "adds": one.adds,
                    })
                };
                return Ok(match json {
                    false => lang.guideline_offered(id, asked, &additions, &code),
                    true => {
                        let told = json!({
                            "format": FORMAT,
                            "state": "offered",
                            "id": id,
                            "text": text,
                            "changes": additions.iter().map(change).collect::<Vec<_>>(),
                            "code": code,
                        });
                        format!("{told}\n")
                    }
                });
            };
            if *given != code {
                return Err(Problem::OldCode);
            }
            decide(id, text, true)?;
            for one in &additions {
                instructions::save(root, one.file, &one.result).map_err(Problem::Instructions)?;
            }
            let files: Vec<_> = additions.iter().map(|one| one.file).collect();
            Ok(done("accepted", &files, lang.guideline_accepted(id, &files)))
        }
        Step::Reject(id) => {
            let guideline = known(id)?;
            match state(&project, guideline) {
                None => return Err(Problem::NotSuggested(id.clone())),
                Some(State::Accepted) => return Err(Problem::AlreadyAccepted(id.clone())),
                Some(_) => decide(id, &guideline.text, false)?,
            }
            Ok(done("rejected", &[], lang.guideline_rejected(id)))
        }
        Step::Remove(id) => {
            let guideline = known(id)?;
            let text = decision(&project, id).map_or(&guideline.text, |one| &one.text);
            let files = instructions::remove(root, text).map_err(Problem::Instructions)?;
            if files.is_empty() && state(&project, guideline) != Some(State::Accepted) {
                return Err(Problem::NotAccepted(id.clone()));
            }
            decide(id, text, false)?;
            Ok(done("rejected", &files, lang.guideline_removed(id, &files)))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_catalog_is_short_clear_and_about_rules_that_exist() {
        assert_eq!(ALL.len(), CATALOG.matches("[[guidelines]]").count());
        let modules = crate::modules(Lang::En);
        let mut rules: BTreeSet<&str> =
            modules.iter().flat_map(|one| one.rules()).copied().collect();
        rules.extend(crate::config::RULES);
        rules.extend(crate::dismissals::RULES);
        let mut seen = BTreeSet::new();
        for one in ALL.iter() {
            assert!(seen.insert(&one.id[..]), "{}", one.id);
            assert!(one.text.len() <= 220 && one.text.is_ascii(), "{}", one.id);
            assert!(!one.text.contains('\n') && one.text.ends_with('.'), "{}", one.id);
            assert!(!one.rules.is_empty(), "{}", one.id);
            for rule in &one.rules {
                assert!(rules.contains(&rule[..]), "{rule}");
                assert!(seen.insert(rule), "{rule} is in two guidelines");
            }
        }
    }
}
