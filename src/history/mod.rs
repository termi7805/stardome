mod counted;
mod guidelines;
mod instructions;
mod store;
mod texts;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use crate::config;
use crate::findings::Notice;
use crate::git::Repo;
use crate::outcome::Outcome;
use crate::texts::{Lang, Problem};
use crate::{Limits, clean, dismissals, scope};
pub use guidelines::{Step, guidelines};
pub use instructions::Obstacle;
pub use store::{Author, Trouble, id, place};
use store::{Found, Project, Reviewed, Store};

pub const FORMAT: u32 = 1;
const STALE: u64 = 30;
const LONGEST_NAME: usize = 60;
const LONGEST_RULE: usize = 120;
const MOST_RULES: usize = 100;
const MOST_FOUND: usize = 200;
const MOST_AUTHORS: usize = 20;

pub enum Order {
    Show { json: bool, which: Which },
    Turn(bool),
    Delete(Which),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Which {
    Here,
    All,
    One(String),
}

impl Author {
    pub fn new(agent: Option<&str>, model: Option<&str>) -> Self {
        let name = |name: Option<&str>| {
            let name = clean::text(name?.trim());
            let name: String = name.chars().take(LONGEST_NAME).collect();
            (!name.is_empty()).then_some(name)
        };
        Self { agent: name(agent), model: name(model) }
    }
}

pub fn today() -> u64 {
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH);
    elapsed.map_or(0, |elapsed| elapsed.as_secs() / 86400)
}

pub fn date(day: u64) -> String {
    dismissals::day(day).to_string()
}

pub fn home(repo: &Repo) -> Result<PathBuf, Problem> {
    let shared = repo.shared()?;
    let is_inside = shared.file_name().is_some_and(|name| name == ".git");
    Ok(shared.parent().filter(|_| is_inside).map_or(shared.clone(), Path::to_path_buf))
}

pub fn record(
    folder: &Path,
    outcome: &Outcome,
    author: &Author,
    limits: &Limits,
) -> Result<Option<Project>, Problem> {
    let Some(store) = limits.history.as_deref().and_then(|place| Store::new(Some(place)).ok())
    else {
        return Ok(None);
    };
    let Some(base) = outcome.base.as_ref().filter(|_| outcome.only_changes && store.is_on()) else {
        return Ok(None);
    };
    let repo = Repo::find(folder, limits.git)?;
    let head = repo.target("HEAD")?;
    let short = head.as_deref().and_then(|head| head.strip_prefix("refs/heads/"));
    let usual = scope::guess_base(&repo).ok().map(|(name, _)| name);
    let is_main = short.is_some_and(|name| {
        let is_it = |base: &str| base.strip_prefix("origin/").unwrap_or(base) == name;
        is_it(&base.name) || usual.as_deref().is_some_and(is_it)
    });
    let branch = head.clone().unwrap_or_else(|| repo.root.display().to_string());
    let kind = if head.is_some() { "branch" } else { "folder" };
    let seen = Seen {
        branch: &[kind.as_bytes(), branch.as_bytes()],
        base: base.commit.as_bytes(),
        is_main,
        is_complete: outcome.is_complete(),
        modules: working(outcome),
        found: counts(outcome),
        author,
        day: today(),
    };
    let add = |project: &mut Project| {
        seen.add(project);
        project.clone()
    };
    store.change(&home(&repo)?, add).map(Some).map_err(Problem::History)
}

fn working(outcome: &Outcome) -> Vec<String> {
    let modules = outcome.modules.iter();
    let ran = modules.filter(|one| one.runs && !one.asleep && one.failures.is_empty());
    let own = [config::NAME, dismissals::NAME].map(str::to_string);
    ran.map(|one| clean::text(&one.name)).chain(own).collect()
}

fn counts(outcome: &Outcome) -> BTreeMap<String, (usize, crate::Severity)> {
    let mut counts: BTreeMap<String, (usize, crate::Severity)> = BTreeMap::new();
    for Notice { finding, .. } in outcome.relevant().filter(|notice| notice.new == Some(true)) {
        let rule: String = clean::text(&finding.rule).chars().take(LONGEST_RULE).collect();
        if counts.len() == MOST_RULES && !counts.contains_key(&rule) {
            continue;
        }
        let known = counts.entry(rule).or_insert((0, finding.severity));
        *known = (known.0 + 1, known.1.max(finding.severity));
    }
    counts
}

struct Seen<'a> {
    branch: &'a [&'a [u8]],
    base: &'a [u8],
    is_main: bool,
    is_complete: bool,
    modules: Vec<String>,
    found: BTreeMap<String, (usize, crate::Severity)>,
    author: &'a Author,
    day: u64,
}

impl Seen<'_> {
    fn add(&self, project: &mut Project) {
        let salted = |parts: &[&[u8]]| store::digest(&[&[project.salt.as_bytes()], parts].concat());
        let (branch, base) = (salted(self.branch), salted(&[self.base]));
        let known = project.changes.iter().rposition(|one| {
            let is_same_base = one.base == base;
            one.branch == branch
                && (is_same_base || !self.is_main)
                && self.day.saturating_sub(one.last) <= STALE
        });
        let mut change = match known {
            Some(at) => project.changes.remove(at),
            None => {
                let number = project.next;
                project.next += 1;
                let (first, base) = (self.day, base.clone());
                Reviewed { number, branch, base, first, ..Reviewed::default() }
            }
        };
        let settles = change.base == base && self.is_complete;
        let mut open = BTreeMap::new();
        for (rule, (count, severity)) in &self.found {
            let before = change.open.get(rule).copied().unwrap_or(0);
            if *count > before && change.found.len() < MOST_FOUND {
                change.found.push(Found {
                    rule: rule.clone(),
                    severity: *severity,
                    count: count - before,
                    day: self.day,
                    author: self.author.clone(),
                });
            }
            open.insert(rule.clone(), if settles { *count } else { before.max(*count) });
        }
        if !settles {
            for (rule, count) in &change.open {
                open.entry(rule.clone()).or_insert(*count);
            }
        }
        change.open = open;
        change.base = base;
        change.last = self.day;
        change.modules.extend(self.modules.iter().cloned());
        if change.authors.len() < MOST_AUTHORS {
            change.authors.insert(self.author.clone());
        }
        let at = project.changes.partition_point(|one| one.number < change.number);
        project.changes.insert(at, change);
    }
}

fn chosen(
    which: &Which,
    store: &Store,
    folder: &Path,
    limits: &Limits,
) -> Result<Vec<String>, Problem> {
    match which {
        Which::All => store.ids().map_err(Problem::History),
        Which::One(id) if store.ids().map_err(Problem::History)?.contains(id) => {
            Ok(vec![id.clone()])
        }
        Which::One(id) => Err(Problem::NoProject(id.clone())),
        Which::Here => Ok(vec![store::id(&home(&Repo::find(folder, limits.git)?)?)]),
    }
}

pub fn run(order: &Order, folder: &Path, limits: &Limits, lang: Lang) -> Result<String, Problem> {
    let store = Store::new(limits.history.as_deref()).map_err(Problem::History)?;
    let place = clean::text(&store.folder.display().to_string());
    match order {
        Order::Turn(on) => {
            store.turn(*on).map_err(Problem::History)?;
            Ok(lang.history_turned(*on, &place))
        }
        Order::Delete(which) => {
            let count = match which {
                Which::All => store.delete(None),
                _ => {
                    let ids = chosen(which, &store, folder, limits)?;
                    store.delete(ids.first().map(String::as_str))
                }
            };
            Ok(lang.history_deleted(count.map_err(Problem::History)?))
        }
        Order::Show { json, which } => {
            let ids = chosen(which, &store, folder, limits)?;
            let mut projects = Vec::new();
            let mut mistakes = Vec::new();
            for id in ids {
                match store.read(&id) {
                    Ok(Some(project)) => projects.push((id, project)),
                    Ok(None) => {}
                    Err(trouble) => mistakes.push((id, lang.history_trouble(&trouble))),
                }
            }
            if !json {
                return Ok(lang.history_shown(store.is_on(), &place, &projects, &mistakes));
            }
            let told = json!({
                "format": FORMAT,
                "on": store.is_on(),
                "folder": place,
                "projects": projects.iter().map(|(id, one)| told(id, one, lang)).collect::<Vec<_>>(),
                "mistakes": mistakes.iter().map(|(id, text)| json!({"id": id, "text": text})).collect::<Vec<_>>(),
            });
            Ok(format!("{told}\n"))
        }
    }
}

fn told(id: &str, project: &Project, lang: Lang) -> Value {
    let found = |one: &Found| {
        json!({
            "rule": one.rule,
            "severity": store::severity(one.severity),
            "count": one.count,
            "date": date(one.day),
            "agent": one.author.agent,
            "model": one.author.model,
        })
    };
    let change = |one: &Reviewed| {
        json!({
            "number": one.number,
            "first": date(one.first),
            "last": date(one.last),
            "authors": one.authors.iter().map(store::author).collect::<Vec<_>>(),
            "modules": one.modules,
            "findings": one.found.iter().map(found).collect::<Vec<_>>(),
        })
    };
    let rule = |one: &counted::Rule| {
        let author = |(author, tally): &(Author, counted::Tally)| {
            json!({
                "agent": author.agent,
                "model": author.model,
                "changes": tally.changes,
                "of": tally.of,
                "findings": tally.findings,
                "few": tally.is_few(),
            })
        };
        json!({
            "rule": one.rule,
            "name": lang.short_name(&one.rule),
            "module": config::owner(&one.rule),
            "severity": store::severity(one.severity),
            "changes": one.total.changes,
            "of": one.total.of,
            "findings": one.total.findings,
            "repeats": one.total.changes >= counted::REPEATS,
            "authors": one.authors.iter().map(author).collect::<Vec<_>>(),
        })
    };
    json!({
        "id": id,
        "path": clean::text(&project.path),
        "reviewed": project.changes.len(),
        "few": project.changes.len() < counted::ENOUGH,
        "rules": counted::rules(project).iter().map(rule).collect::<Vec<_>>(),
        "changes": project.changes.iter().map(change).collect::<Vec<_>>(),
    })
}

pub fn suggested(project: &Project) -> usize {
    guidelines::suggested(project).count()
}
