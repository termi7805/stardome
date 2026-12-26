mod agents;
mod clean;
mod content;
mod findings;
mod git;
mod ignored;
mod module;
mod outcome;
mod sarif;
mod scope;
mod terminal;
pub mod texts;
mod traps;

use std::ffi::OsString;
use std::io::Write;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

pub use content::{Change, File, Hunk, RepoPath, Side, Version};
pub use module::{Finding, Location, Module, Report, Severity, silence_module_panics};
pub use outcome::Verdict;

use scope::Request;
use texts::{Lang, Problem};

pub fn modules(lang: Lang) -> Vec<Arc<dyn Module>> {
    vec![Arc::new(traps::Traps { lang }), Arc::new(agents::Agents { lang })]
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
            let scope = scope::collect(folder, &request, limits)?;
            let progress = console.lang.progress(scope.files(), modules.len());
            let _ = writeln!(console.err, "{progress}");
            let outcome = outcome::review(scope, modules, limits.module);
            let text = if sarif {
                sarif::render(&outcome, console.lang)
            } else {
                terminal::render(&outcome, console.lang, console.color)
            };
            (text, outcome.verdict().exit_code())
        }
    };
    console
        .out
        .write_all(text.as_bytes())
        .and_then(|()| console.out.flush())
        .map_err(|error| Problem::Output(error.to_string()))?;
    Ok(code)
}

fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Order, Problem> {
    use lexopt::Arg::{Long, Short, Value};
    let usage = |error: lexopt::Error| Problem::Usage(error.to_string());
    let mut parser = lexopt::Parser::from_args(args);
    let (mut check, mut changes, mut base, mut sarif) = (false, false, None, false);
    while let Some(arg) = parser.next().map_err(usage)? {
        match arg {
            Short('h') | Long("help") => return Ok(Order::Help),
            Short('V') | Long("version") => return Ok(Order::Version),
            Value(value) if !check && value == "check" => check = true,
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
    match (check, changes, base) {
        (false, ..) => Ok(Order::Help),
        (true, false, Some(_)) => Err(Problem::BaseWithoutChanges),
        (true, false, None) => Ok(Order::Check { request: Request::Everything, sarif }),
        (true, true, base) => Ok(Order::Check { request: Request::Changes { base }, sarif }),
    }
}
