mod agents;
mod clean;
mod config;
mod content;
mod defenses;
mod dependencies;
mod dismissals;
mod earlier;
mod edit;
mod environment;
mod findings;
mod git;
mod history;
mod ignored;
mod manage;
mod module;
mod network;
mod outcome;
mod own;
mod packages;
mod programs;
mod rules;
mod sarif;
mod scope;
mod secrets;
mod summary;
mod temporary;
mod terminal;
pub mod texts;
mod traps;
mod weakened;

use std::collections::HashSet;
use std::ffi::OsString;
use std::fs::File as DiskFile;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub use config::personal::place as defaults_place;
pub use content::{Change, File, Hunk, RepoPath, Side, Version};
pub use history::place as history_place;
pub use module::{Finding, Location, Module, Report, Severity, silence_module_panics};
pub use outcome::Verdict;
pub use own::{Internet, Outside, Way, place as own_place, relay};
pub use packages::Registries;

use config::Mistake;
use config::rules::Rule;
use dismissals::Entry;
use earlier::Earlier;
use findings::Notice;
use git::Repo;
use history::{Author, Step, Which};
use outcome::Outcome;
use scope::Request;
use texts::{Lang, Problem};
use toml_datetime::Date;

pub fn modules(lang: Lang) -> Vec<Arc<dyn Module>> {
    vec![
        Arc::new(secrets::Secrets::new(lang)),
        Arc::new(traps::Traps { lang }),
        Arc::new(agents::Agents { lang }),
        Arc::new(dependencies::Dependencies::new(lang)),
        Arc::new(defenses::Defenses { lang }),
        Arc::new(environment::Environment { lang }),
        Arc::new(packages::Packages::new(lang)),
    ]
}

pub const AGENT: &str = "STARDOME_AGENT";
pub const COULD_NOT_START: u8 = 2;

#[derive(Clone)]
pub struct Limits {
    pub file: u64,
    pub total: u64,
    pub ignored: usize,
    pub module: Duration,
    pub git: Duration,
    pub defaults: Option<PathBuf>,
    pub history: Option<PathBuf>,
    pub own: Option<PathBuf>,
    pub way: Way,
    pub origin: String,
    pub registries: Option<Registries>,
    pub is_agent: bool,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            file: 10 << 20,
            total: 256 << 20,
            ignored: 100_000,
            module: Duration::from_secs(120),
            git: Duration::from_secs(120),
            defaults: None,
            history: None,
            own: None,
            way: Way { program: None, outside: Arc::new(Internet) },
            origin: "https://github.com".to_string(),
            registries: None,
            is_agent: false,
        }
    }
}

pub struct Console<'a> {
    pub out: &'a mut dyn Write,
    pub err: &'a mut dyn Write,
    pub color: bool,
    pub lang: Lang,
}

enum Order {
    Help,
    Version,
    Check { request: Request, format: Format, author: Author, earlier: Option<PathBuf> },
    Info,
    Licenses,
    Init,
    Explain(String),
    Test,
    Dismiss(Asked),
    Tools,
    Download { asked: Vec<String>, json: bool },
    RemoveDownloads,
    Settings { of_default: bool },
    Set { key: String, value: String, in_default: bool },
    Restore { finding: String, file: Option<String> },
    History(history::Order),
    Guidelines { step: Step, json: bool },
    Rules { step: Edit, expected: Option<String>, json: bool },
    Modules { step: Edit, expected: Option<String>, json: bool },
    Add { from: Option<String>, commit: Option<String>, json: bool },
    Approve { name: Option<String>, step: own::Step, json: bool },
    Revoke { name: String, json: bool },
    Serve(String),
}

enum Edit {
    List,
    Put(Option<String>),
    Remove(String),
    Try,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Format {
    Text,
    Sarif,
    Summary,
}

struct Asked {
    id: String,
    reason: String,
    until: Option<Date>,
    file: Option<String>,
    base: Option<OsString>,
}

pub fn run(
    args: impl IntoIterator<Item = OsString>,
    folder: &Path,
    modules: &[Arc<dyn Module>],
    limits: &Limits,
    console: &mut Console,
) -> u8 {
    let impostor = modules.iter().find(|module| config::is_impostor(module.name()));
    let done = match impostor {
        Some(module) => Err(Problem::ReservedName(module.name().to_string())),
        None => execute(args, folder, modules, limits, console),
    };
    match done {
        Ok(code) => code,
        Err(problem) => {
            let _ = writeln!(console.err, "stardome: {}", console.lang.problem(&problem));
            COULD_NOT_START
        }
    }
}

fn execute(
    args: impl IntoIterator<Item = OsString>,
    folder: &Path,
    modules: &[Arc<dyn Module>],
    limits: &Limits,
    console: &mut Console,
) -> Result<u8, Problem> {
    let (text, code) = match parse(args)? {
        Order::Help => (console.lang.help().to_string(), 0),
        Order::Version => (format!("stardome {}\n", env!("CARGO_PKG_VERSION")), 0),
        Order::Info => (info(modules), 0),
        Order::Licenses => (licenses(), 0),
        Order::Check { request, format, author, earlier } => {
            let earlier = earlier.map(|path| Earlier::read(&folder.join(path))).transpose()?;
            let mut outcome = examine(folder, &request, modules, limits, console)?;
            match history::record(folder, &outcome, &author, limits) {
                Ok(Some(project)) if format == Format::Text => {
                    let count = history::suggested(&project);
                    if count > 0 {
                        let _ = writeln!(console.err, "{}", console.lang.suggestions(count));
                    }
                }
                Ok(_) => {}
                Err(problem) => {
                    let why = console.lang.not_recorded(&console.lang.problem(&problem));
                    let _ = writeln!(console.err, "{why}");
                    outcome.remarks.push(why);
                }
            }
            let compared = earlier.as_ref();
            let compared = compared.map(|one| one.compare(&outcome, folder, limits.git));
            let compared = compared.transpose()?;
            let text = match format {
                Format::Text => terminal::render(&outcome, console.lang, console.color),
                Format::Sarif => sarif::render(&outcome, console.lang),
                Format::Summary => summary::render(&outcome, compared.as_ref(), console.lang),
            };
            (text, outcome.verdict().exit_code())
        }
        Order::Dismiss(asked) => (dismiss(&asked, folder, modules, limits, console)?, 0),
        Order::Init => (create(folder, modules, limits, console.lang)?, 0),
        Order::Tools => (manage::tools(folder, limits, console.lang), 0),
        Order::Download { asked, json } => {
            (manage::download(&asked, json, folder, limits, console)?, 0)
        }
        Order::RemoveDownloads => (manage::remove_downloads(console.lang)?, 0),
        Order::Settings { of_default: true } => {
            (manage::default_settings(modules, limits, console.lang), 0)
        }
        Order::Settings { .. } => (manage::settings(folder, modules, limits, console.lang)?, 0),
        Order::Set { key, value, in_default } => {
            let folder = (!in_default).then_some(folder);
            (manage::set((&key, &value), folder, modules, limits, console.lang)?, 0)
        }
        Order::Restore { finding, file } => {
            (manage::restore((&finding, file.as_deref()), folder, limits, console.lang)?, 0)
        }
        Order::History(order) => (history::run(&order, folder, limits, console.lang)?, 0),
        Order::Guidelines { step, json } => {
            (history::guidelines(&step, json, folder, limits, console.lang)?, 0)
        }
        Order::Rules { step, expected, json } => {
            let (expected, lang) = (expected.as_deref(), console.lang);
            let text = match &step {
                Edit::List => rules::manage::list(json, folder, modules, limits, lang)?,
                Edit::Put(id) => {
                    let (asked, given) = ((id.as_deref(), expected), edit::input()?);
                    rules::manage::save(asked, given, json, folder, modules, limits, lang)?
                }
                Edit::Remove(id) => {
                    rules::manage::remove((id, expected), json, folder, modules, limits, lang)?
                }
                Edit::Try => {
                    rules::manage::attempt(edit::input()?, json, folder, modules, limits, lang)?
                }
            };
            (text, 0)
        }
        Order::Modules { step, expected, json } => {
            let (expected, lang) = (expected.as_deref(), console.lang);
            let text = match &step {
                Edit::List | Edit::Try => own::list(json, folder, modules, limits, lang)?,
                Edit::Put(name) => {
                    let (asked, given) = ((name.as_deref(), expected), edit::input()?);
                    own::edit::save(asked, given, json, folder, modules, limits, lang)?
                }
                Edit::Remove(name) => {
                    own::edit::remove((name, expected), json, folder, modules, limits, lang)?
                }
            };
            (text, 0)
        }
        Order::Add { from, commit, json } => {
            let asked = (from.as_deref(), commit.as_deref());
            (own::add(asked, json, folder, modules, limits, console.lang)?, 0)
        }
        Order::Approve { name: Some(name), step, json } => {
            let asked = (&name[..], &step);
            (own::approve(asked, json, folder, modules, limits, console.lang)?, 0)
        }
        Order::Approve { json, .. } => (own::list(json, folder, modules, limits, console.lang)?, 0),
        Order::Revoke { name, json } => {
            (own::revoke(&name, json, folder, limits, console.lang)?, 0)
        }
        Order::Serve(name) => (own::serve(&name, modules, limits, io::stdin().lock())?, 0),
        Order::Explain(rule) => (explain(&rule, folder, modules, limits, console.lang)?, 0),
        Order::Test => try_rules(folder, modules, limits, console.lang)?,
    };
    console
        .out
        .write_all(text.as_bytes())
        .and_then(|()| console.out.flush())
        .map_err(|error| Problem::Output(error.to_string()))?;
    Ok(code)
}

fn examine(
    folder: &Path,
    request: &Request,
    modules: &[Arc<dyn Module>],
    limits: &Limits,
    console: &mut Console,
) -> Result<Outcome, Problem> {
    let collected = scope::collect(folder, request, modules, limits)?;
    let settings = &collected.config.settings;
    let modules = packages::placed(modules, folder, limits, console.lang);
    let modules = rules::with_own(&modules, settings, console.lang);
    let (config, only_changes) = (&collected.config, collected.scope.only_changes);
    let modules = &own::with_own(&modules, folder, config, only_changes, limits, console.lang)?[..];
    let running: Vec<_> = modules.iter().filter(|one| settings.works(&***one)).collect();
    let files = collected.scope.files();
    let _ = writeln!(console.err, "{}", console.lang.progress(files, running.len()));
    Ok(outcome::review(collected, modules, limits.module, console.lang))
}

fn dismiss(
    asked: &Asked,
    folder: &Path,
    modules: &[Arc<dyn Module>],
    limits: &Limits,
    console: &mut Console,
) -> Result<String, Problem> {
    let repo = Repo::find(folder, limits.git)?;
    let mut complete = true;
    let mut find = |request| -> Result<Vec<Notice>, Problem> {
        let outcome = examine(folder, &request, modules, limits, console)?;
        complete &= outcome.is_complete();
        let named = |notice: &Notice| {
            let path = &notice.finding.location.path;
            let there = |file: &String| path.as_bytes() == file.as_bytes();
            notice.fingerprint.starts_with(&asked.id) && asked.file.as_ref().is_none_or(there)
        };
        let mut found: Vec<_> = outcome.notices.into_iter().filter(named).collect();
        let mut seen = HashSet::new();
        found.retain(|notice| {
            seen.insert((notice.finding.location.path.clone(), notice.seal.clone()))
        });
        Ok(found)
    };
    let mut found = match find(Request::Changes { base: asked.base.clone() }) {
        Err(Problem::NoBase | Problem::SeveralBases(_)) => Vec::new(),
        found => found?,
    };
    if found.is_empty() && asked.base.is_none() {
        found = find(Request::Everything)?;
    }
    if found.len() > 1 {
        let shown = |notice: &Notice| {
            let Finding { rule, location, .. } = &notice.finding;
            format!("{}  {}  {rule}", notice.fingerprint, location.path.shown())
        };
        return Err(Problem::SeveralFindings(found.iter().map(shown).collect()));
    }
    let Some(notice) = found.pop() else {
        return Err(Problem::NoFinding { id: asked.id.clone(), complete });
    };
    let entry = Entry::new(&notice, &asked.reason, asked.until)?;
    dismissals::check_secrecy(&repo, &notice, &entry.reason, limits.file)?;
    dismissals::add(
        &repo.root,
        scope::in_folder(&repo, limits, dismissals::FILE, dismissals::LARGEST),
        entry,
    )?;
    Ok(console.lang.dismissed(&notice, &asked.reason, asked.until))
}

fn create(
    folder: &Path,
    modules: &[Arc<dyn Module>],
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let place = Repo::find(folder, limits.git)?.root.join(config::FILE);
    let text = lang.starting_file(modules.iter().map(|module| module.name()), false);
    let created = DiskFile::options().write(true).create_new(true).open(&place);
    let written = created.and_then(|mut file| file.write_all(text.as_bytes()));
    written.map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => Problem::AlreadyThere(place.display().to_string()),
        _ => Problem::NotCreated(error.to_string()),
    })?;
    Ok(lang.created(&place.display().to_string()))
}

fn info(modules: &[Arc<dyn Module>]) -> String {
    let info = serde_json::json!({
        "version": env!("CARGO_PKG_VERSION"),
        "summaryFormat": summary::FORMAT,
        "defaultSettings": true,
        "ownRules": true,
        "ownModules": true,
        "ownEditing": 1,
        "moduleFormat": own::FORMAT,
        "earlierResult": true,
        "historyFormat": history::FORMAT,
        "modules": modules.iter().map(|module| module.name()).collect::<Vec<_>>(),
    });
    format!("{info}\n")
}

fn licenses() -> String {
    let notices = [
        ("Stardome", "termi7805/stardome", include_str!("../LICENSE")),
        ("Betterleaks", "betterleaks/betterleaks", include_str!("../data/LICENSE-betterleaks")),
        ("tiktoken", "openai/tiktoken", include_str!("../data/LICENSE-tiktoken")),
    ];
    let notices = notices.map(|(name, place, text)| {
        format!("{name}, https://github.com/{place}\n\n{}\n", text.trim_end())
    });
    let packages = include_str!("../data/licenses.txt");
    format!("{}\n\n{packages}", notices.join("\n\n"))
}

fn try_rules(
    folder: &Path,
    modules: &[Arc<dyn Module>],
    limits: &Limits,
    lang: Lang,
) -> Result<(String, u8), Problem> {
    let repo = Repo::find(folder, limits.git)?;
    let wrong = |what| Problem::Rules(vec![Mistake { line: None, what }]);
    let text = scope::in_folder(&repo, limits, config::FILE, config::LARGEST).map_err(wrong)?;
    let own = config::parse(&text.unwrap_or_default(), modules).map_err(Problem::Rules)?;
    let (text, is_right) = rules::trial(own.rules(), lang);
    Ok((text, u8::from(!is_right)))
}

fn own_rules(
    folder: &Path,
    modules: &[Arc<dyn Module>],
    limits: &Limits,
) -> (Vec<Rule>, Vec<String>) {
    let kept = Repo::find(folder, limits.git)
        .and_then(|repo| scope::kept(&repo, limits, config::FILE, config::LARGEST));
    let Ok(kept) = kept else { return Default::default() };
    let (mut rules, mut names) = (Vec::<Rule>::new(), Vec::new());
    for text in [kept.accepted, kept.folder].into_iter().filter_map(|text| text.ok().flatten()) {
        let read = config::parse(&text, modules).unwrap_or_default();
        let known = |rule: &&Rule| !rules.iter().any(|known| known.id == rule.id);
        let more: Vec<_> = read.rules().iter().filter(known).cloned().collect();
        rules.extend(more);
        names.extend(read.own().iter().map(|own| own.name.clone()));
    }
    (rules, names)
}

fn explain(
    rule: &str,
    folder: &Path,
    modules: &[Arc<dyn Module>],
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    if let Some(text) = lang.explain(rule) {
        return Ok(text);
    }
    let (own, names) = own_rules(folder, modules, limits);
    if names.iter().any(|name| name == config::owner(rule) && rule != name) {
        return Ok(lang.foreign_rule(rule, config::owner(rule)));
    }
    let asked = own.iter().find(|one| one.name() == rule);
    asked.map(|one| lang.own_rule_explained(one)).ok_or_else(|| {
        let rules = modules.iter().flat_map(|module| module.rules()).chain(&config::RULES);
        let rules = rules.chain(&dismissals::RULES);
        Problem::UnknownRule {
            asked: rule.to_string(),
            rules: rules.map(|rule| rule.to_string()).chain(own.iter().map(Rule::name)).collect(),
        }
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Word {
    Check,
    Init,
    Info,
    Licenses,
    Explain,
    Test,
    Ignore,
    Settings,
    Set,
    Restore,
    Tools,
    Download,
    History,
    Guidelines,
    Rules,
    Modules,
    Add,
    Approve,
    Revoke,
    Module,
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Order, Problem> {
    use lexopt::Arg::{Long, Short, Value};
    let usage = |error: lexopt::Error| Problem::Usage(error.to_string());
    let mut parser = lexopt::Parser::from_args(args);
    let (mut word, mut rule, mut value) = (None, None, None);
    let (mut reason, mut until, mut file) = (None, None, None);
    let (mut changes, mut base) = (false, None);
    let mut format = Format::Text;
    let (mut ecosystems, mut json, mut remove) = (Vec::new(), false, false);
    let mut default = false;
    let (mut agent, mut model) = (None, None);
    let (mut rest, mut files, mut all) = (Vec::new(), Vec::new(), false);
    let (mut project, mut code) = (None, None);
    let (mut earlier, mut commit) = (None, None);
    let (mut shown, mut seen, mut expected) = (None, None, None);
    let text = |parser: &mut lexopt::Parser| {
        let value = parser.value().map_err(usage)?;
        Ok::<_, Problem>(value.to_string_lossy().into_owned())
    };
    while let Some(arg) = parser.next().map_err(usage)? {
        let check = word == Some(Word::Check);
        let ignore = word == Some(Word::Ignore);
        let restore = word == Some(Word::Restore);
        let download = word == Some(Word::Download);
        let history = word == Some(Word::History);
        let guidelines = word == Some(Word::Guidelines);
        let approve = word == Some(Word::Approve);
        let edits = matches!(word, Some(Word::Rules | Word::Modules));
        let answers = matches!(word, Some(Word::Add | Word::Revoke));
        let named = matches!(word, Some(Word::Add | Word::Approve | Word::Revoke | Word::Module));
        let takes_one =
            ignore || restore || named || matches!(word, Some(Word::Explain | Word::Set));
        match arg {
            Short('h') | Long("help") => return Ok(Order::Help),
            Short('V') | Long("version") => return Ok(Order::Version),
            Value(value) if word.is_none() => {
                word = Some(match value.to_str() {
                    Some("check") => Word::Check,
                    Some("init") => Word::Init,
                    Some("info") => Word::Info,
                    Some("licenses") => Word::Licenses,
                    Some("explain") => Word::Explain,
                    Some("test") => Word::Test,
                    Some("ignore") => Word::Ignore,
                    Some("settings") => Word::Settings,
                    Some("set") => Word::Set,
                    Some("restore") => Word::Restore,
                    Some("tools") => Word::Tools,
                    Some("download") => Word::Download,
                    Some("history") => Word::History,
                    Some("guidelines") => Word::Guidelines,
                    Some("rules") => Word::Rules,
                    Some("modules") => Word::Modules,
                    Some("add") => Word::Add,
                    Some("approve") => Word::Approve,
                    Some("revoke") => Word::Revoke,
                    Some("module") => Word::Module,
                    _ => return Err(usage(Value(value).unexpected())),
                });
            }
            Value(value) if download => {
                ecosystems.push(value.to_string_lossy().into_owned());
            }
            Value(value)
                if history && rest.is_empty() || (guidelines || edits) && rest.len() < 2 =>
            {
                rest.push(value.to_string_lossy().into_owned());
            }
            Value(value) if takes_one && rule.is_none() => {
                rule = Some(value.to_string_lossy().into_owned());
            }
            Value(new) if word == Some(Word::Set) && value.is_none() => {
                value = Some(new.to_string_lossy().into_owned());
            }
            Long("agent") if check => agent = Some(text(&mut parser)?),
            Long("model") if check => model = Some(text(&mut parser)?),
            Long("all") if history => all = true,
            Long("project") if history => project = Some(text(&mut parser)?),
            Long("file") if guidelines => files.push(text(&mut parser)?),
            Long("commit") if word == Some(Word::Add) => commit = Some(text(&mut parser)?),
            Long("confirm") if guidelines || approve => code = Some(text(&mut parser)?),
            Long("show") if approve => shown = Some(text(&mut parser)?),
            Long("code") if approve => seen = Some(text(&mut parser)?),
            Long("expect") if edits => expected = Some(text(&mut parser)?),
            Long("changes") if check => changes = true,
            Long("earlier") if check => {
                earlier = Some(PathBuf::from(parser.value().map_err(usage)?));
            }
            Long("reason") if ignore => reason = Some(text(&mut parser)?),
            Long("until") if ignore => until = Some(dismissals::date(&text(&mut parser)?)?),
            Long("file") if ignore || restore => file = Some(text(&mut parser)?),
            Long("base") if check || ignore => base = Some(parser.value().map_err(usage)?),
            Long("format") if check => {
                let value = parser.value().map_err(usage)?;
                format = match value.to_str() {
                    Some("sarif") => Format::Sarif,
                    Some("text") => Format::Text,
                    Some("summary") => Format::Summary,
                    _ => return Err(Problem::UnknownFormat(value.to_string_lossy().into_owned())),
                };
            }
            Long("default") if matches!(word, Some(Word::Settings | Word::Set)) => default = true,
            Long("remove") if download => remove = true,
            Long("format") if download || history || guidelines || approve || edits || answers => {
                let value = text(&mut parser)?;
                json = match &value[..] {
                    "json" => true,
                    "text" => false,
                    _ => return Err(Problem::UnknownFormat(value)),
                };
            }
            other => return Err(usage(other.unexpected())),
        }
    }
    let author = Author::new(agent.as_deref(), model.as_deref());
    let which = match project {
        _ if all => Which::All,
        Some(id) => Which::One(id),
        None => Which::Here,
    };
    let unexpected = |word: &str| Err(usage(Value(word.into()).unexpected()));
    if earlier.is_some() && !(changes && format == Format::Summary) {
        return Err(Problem::EarlierAlone);
    }
    match (word, changes, base) {
        (Some(Word::History), ..) => Ok(Order::History(match rest.first().map(String::as_str) {
            None => history::Order::Show { json, which },
            Some("on") => history::Order::Turn(true),
            Some("off") => history::Order::Turn(false),
            Some("delete") => history::Order::Delete(which),
            Some(other) => return unexpected(other),
        })),
        (Some(Word::Guidelines), ..) => {
            let mut rest = rest.into_iter();
            let (asked, id) = (rest.next(), rest.next().unwrap_or_default());
            let step = match asked.as_deref() {
                None => Step::List,
                Some("accept") => Step::Accept { id, files, code },
                Some("reject") => Step::Reject(id),
                Some("remove") => Step::Remove(id),
                Some(other) => return unexpected(other),
            };
            Ok(Order::Guidelines { step, json })
        }
        (None, ..) => Ok(Order::Help),
        (Some(Word::Add), ..) if rule.is_none() && commit.is_some() => {
            Err(Problem::WrongOrigin(String::new()))
        }
        (Some(word @ (Word::Rules | Word::Modules)), ..) => {
            let mut rest = rest.into_iter();
            let (asked, name) = (rest.next(), rest.next());
            let step = match (asked.as_deref(), name) {
                (None, _) => Edit::List,
                (Some("put"), name) => Edit::Put(name),
                (Some("remove"), name) => Edit::Remove(name.unwrap_or_default()),
                (Some("try"), None) if word == Word::Rules => Edit::Try,
                (Some("try"), Some(other)) if word == Word::Rules => return unexpected(&other),
                (Some(other), _) => return unexpected(other),
            };
            Ok(match word {
                Word::Rules => Order::Rules { step, expected, json },
                _ => Order::Modules { step, expected, json },
            })
        }
        (Some(Word::Add), ..) => Ok(Order::Add { from: rule, commit, json }),
        (Some(Word::Approve), ..) => {
            let step = match (shown, seen, code) {
                (None, None, None) => own::Step::Show,
                (None, None, Some(code)) => own::Step::Confirm(code),
                (Some(file), Some(code), None) => own::Step::Read { file, code },
                _ => return Err(usage(Long("show").unexpected())),
            };
            Ok(Order::Approve { name: rule, step, json })
        }
        (Some(Word::Revoke), ..) => Ok(Order::Revoke { name: rule.unwrap_or_default(), json }),
        (Some(Word::Module), ..) => Ok(Order::Serve(rule.unwrap_or_default())),
        (Some(Word::Init), ..) => Ok(Order::Init),
        (Some(Word::Info), ..) => Ok(Order::Info),
        (Some(Word::Licenses), ..) => Ok(Order::Licenses),
        (Some(Word::Test), ..) => Ok(Order::Test),
        (Some(Word::Tools), ..) => Ok(Order::Tools),
        (Some(Word::Download), ..) if remove => match ecosystems.pop() {
            Some(extra) => Err(usage(Value(extra.into()).unexpected())),
            None => Ok(Order::RemoveDownloads),
        },
        (Some(Word::Download), ..) => Ok(Order::Download { asked: ecosystems, json }),
        (Some(Word::Settings), ..) => Ok(Order::Settings { of_default: default }),
        (Some(Word::Set), ..) => {
            let (key, value) = (rule.unwrap_or_default(), value.unwrap_or_default());
            Ok(Order::Set { key, value, in_default: default })
        }
        (Some(Word::Restore), ..) => {
            Ok(Order::Restore { finding: dismissals::id(&rule.unwrap_or_default())?, file })
        }
        (Some(Word::Explain), ..) => Ok(Order::Explain(rule.unwrap_or_default())),
        (Some(Word::Ignore), _, base) => {
            let id = dismissals::id(&rule.unwrap_or_default())?;
            let reason = dismissals::reason(&reason.unwrap_or_default())?;
            Ok(Order::Dismiss(Asked { id, reason, until, file, base }))
        }
        (Some(Word::Check), false, Some(_)) => Err(Problem::BaseWithoutChanges),
        (Some(Word::Check), false, None) => {
            Ok(Order::Check { request: Request::Everything, format, author, earlier })
        }
        (Some(Word::Check), true, base) => {
            Ok(Order::Check { request: Request::Changes { base }, format, author, earlier })
        }
    }
}
