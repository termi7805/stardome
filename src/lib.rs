mod agents;
mod clean;
mod config;
mod content;
mod findings;
mod git;
mod ignored;
mod module;
mod outcome;
mod programs;
mod sarif;
mod scope;
mod secrets;
mod terminal;
pub mod texts;
mod traps;

use std::ffi::OsString;
use std::fs::File as DiskFile;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub use content::{Change, File, Hunk, RepoPath, Side, Version};
pub use module::{Finding, Location, Module, Report, Severity, silence_module_panics};
pub use outcome::Verdict;

use config::Applied;
use git::Repo;
use scope::Request;
use texts::{Lang, Problem};

pub fn modules(lang: Lang) -> Vec<Arc<dyn Module>> {
    vec![
        Arc::new(secrets::Secrets::new(lang)),
        Arc::new(traps::Traps { lang }),
        Arc::new(agents::Agents { lang }),
    ]
}

pub const COULD_NOT_START: u8 = 2;

pub struct Limits {
    pub file: u64,
    pub total: u64,
    pub ignored: usize,
    pub module: Duration,
    pub git: Duration,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            file: 10 << 20,
            total: 256 << 20,
            ignored: 100_000,
            module: Duration::from_secs(120),
            git: Duration::from_secs(120),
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
    Check { request: Request, sarif: bool },
    Init,
    Explain(String),
}

pub fn run(
    args: impl IntoIterator<Item = OsString>,
    folder: &Path,
    modules: &[Arc<dyn Module>],
    limits: &Limits,
    console: &mut Console,
) -> u8 {
    match execute(args, folder, modules, limits, console) {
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
        Order::Check { request, sarif } => {
            let (scope, written) = scope::collect(folder, &request, limits)?;
            let config = Applied::new(written, modules);
            let running: Vec<_> =
                modules.iter().filter(|one| config.settings.runs(one.name())).collect();
            if scope.files() > 0 {
                running.iter().for_each(|module| module.prepare(folder, console.err));
            }
            let progress = console.lang.progress(scope.files(), running.len());
            let _ = writeln!(console.err, "{progress}");
            let outcome = outcome::review(scope, config, modules, limits.module, console.lang);
            let text = if sarif {
                sarif::render(&outcome, console.lang)
            } else {
                terminal::render(&outcome, console.lang, console.color)
            };
            (text, outcome.verdict().exit_code())
        }
        Order::Init => (create(folder, modules, limits, console.lang)?, 0),
        Order::Explain(rule) => (explain(&rule, modules, console.lang)?, 0),
    };
    console
        .out
        .write_all(text.as_bytes())
        .and_then(|()| console.out.flush())
        .map_err(|error| Problem::Output(error.to_string()))?;
    Ok(code)
}

fn create(
    folder: &Path,
    modules: &[Arc<dyn Module>],
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let place = Repo::find(folder, limits.git)?.root.join(config::FILE);
    let text = lang.starting_file(modules.iter().map(|module| module.name()));
    let created = DiskFile::options().write(true).create_new(true).open(&place);
    let written = created.and_then(|mut file| file.write_all(text.as_bytes()));
    written.map_err(|error| match error.kind() {
        io::ErrorKind::AlreadyExists => Problem::AlreadyThere(place.display().to_string()),
        _ => Problem::NotCreated(error.to_string()),
    })?;
    Ok(lang.created(&place.display().to_string()))
}

fn explain(rule: &str, modules: &[Arc<dyn Module>], lang: Lang) -> Result<String, Problem> {
    lang.explain(rule).ok_or_else(|| {
        let rules = modules.iter().flat_map(|module| module.rules()).chain(&config::RULES);
        Problem::UnknownRule {
            asked: rule.to_string(),
            rules: rules.map(|rule| rule.to_string()).collect(),
        }
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Word {
    Check,
    Init,
    Explain,
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Order, Problem> {
    use lexopt::Arg::{Long, Short, Value};
    let usage = |error: lexopt::Error| Problem::Usage(error.to_string());
    let mut parser = lexopt::Parser::from_args(args);
    let (mut word, mut rule) = (None, None);
    let (mut changes, mut base, mut sarif) = (false, None, false);
    while let Some(arg) = parser.next().map_err(usage)? {
        let check = word == Some(Word::Check);
        match arg {
            Short('h') | Long("help") => return Ok(Order::Help),
            Short('V') | Long("version") => return Ok(Order::Version),
            Value(value) if word.is_none() => {
                word = Some(match value.to_str() {
                    Some("check") => Word::Check,
                    Some("init") => Word::Init,
                    Some("explain") => Word::Explain,
                    _ => return Err(usage(Value(value).unexpected())),
                });
            }
            Value(value) if word == Some(Word::Explain) && rule.is_none() => {
                rule = Some(value.to_string_lossy().into_owned());
            }
            Long("changes") if check => changes = true,
            Long("base") if check => base = Some(parser.value().map_err(usage)?),
            Long("format") if check => {
                let value = parser.value().map_err(usage)?;
                sarif = match value.to_str() {
                    Some("sarif") => true,
                    Some("text") => false,
                    _ => return Err(Problem::UnknownFormat(value.to_string_lossy().into_owned())),
                };
            }
            other => return Err(usage(other.unexpected())),
        }
    }
    match (word, changes, base) {
        (None, ..) => Ok(Order::Help),
        (Some(Word::Init), ..) => Ok(Order::Init),
        (Some(Word::Explain), ..) => Ok(Order::Explain(rule.unwrap_or_default())),
        (Some(Word::Check), false, Some(_)) => Err(Problem::BaseWithoutChanges),
        (Some(Word::Check), false, None) => {
            Ok(Order::Check { request: Request::Everything, sarif })
        }
        (Some(Word::Check), true, base) => {
            Ok(Order::Check { request: Request::Changes { base }, sarif })
        }
    }
}
