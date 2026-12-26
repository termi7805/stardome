use std::cell::Cell;
use std::io::Write;
use std::ops::Range;
use std::panic::{self, AssertUnwindSafe};
use std::path::Path;
use std::sync::Arc;
use std::sync::mpsc::{self, RecvTimeoutError};
use std::thread;
use std::time::{Duration, Instant};

use crate::content::{Change, RepoPath, Side};

const COURTESY: Duration = Duration::from_millis(500);
const STACK: usize = 8 << 20;

pub trait Module: Send + Sync {
    fn name(&self) -> &str;
    fn rules(&self) -> &'static [&'static str] {
        &[]
    }
    fn reads_ignored(&self) -> bool {
        false
    }
    fn prepare(&self, _folder: &Path, _console: &mut dyn Write) {}
    fn review(&self, change: &Change, deadline: Instant) -> Result<Report, String>;
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub unreviewed: Vec<(RepoPath, String)>,
    pub outside: Vec<RepoPath>,
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub rule: String,
    pub severity: Severity,
    pub location: Location,
    pub explanation: String,
    pub fix: String,
    pub was: Option<usize>,
    pub context: Option<Range<usize>>,
    pub detail: String,
}

#[derive(Clone, Debug)]
pub struct Location {
    pub path: RepoPath,
    pub side: Side,
    pub range: Option<Range<usize>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Severity {
    Low,
    Medium,
    High,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    Reported(String),
    Panicked,
    TooSlow(Duration),
}

thread_local! {
    static IN_MODULE: Cell<bool> = const { Cell::new(false) };
}

pub fn silence_module_panics() {
    let usual = panic::take_hook();
    panic::set_hook(Box::new(move |info| {
        if !IN_MODULE.get() {
            usual(info);
        }
    }));
}

pub fn run_all(
    jobs: &[(Arc<dyn Module>, Arc<Change>)],
    limit: Duration,
) -> Vec<Result<Report, Failure>> {
    let deadline = Instant::now() + limit;
    let (sender, receiver) = mpsc::channel();
    let mut results: Vec<_> = jobs.iter().map(|_| Err(Failure::TooSlow(limit))).collect();
    for (number, (module, change)) in jobs.iter().enumerate() {
        let (module, change, done) = (module.clone(), change.clone(), sender.clone());
        let started = thread::Builder::new().stack_size(STACK).spawn(move || {
            IN_MODULE.set(true);
            let review = AssertUnwindSafe(|| module.review(&change, deadline));
            let result = match panic::catch_unwind(review) {
                Ok(result) => result.map_err(Failure::Reported),
                Err(_) => Err(Failure::Panicked),
            };
            let _ = done.send((number, result));
        });
        if let Err(error) = started {
            results[number] = Err(Failure::Reported(error.to_string()));
        }
    }
    drop(sender);
    loop {
        let left = (deadline + COURTESY).saturating_duration_since(Instant::now());
        match receiver.recv_timeout(left) {
            Ok((number, result)) => results[number] = result,
            Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => return results,
        }
    }
}
