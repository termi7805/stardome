use std::cell::Cell;
use std::collections::BTreeSet;
use std::ops::Range;
use std::panic::{self, AssertUnwindSafe};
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
    fn is_asleep(&self) -> bool {
        false
    }
    fn refusal(&self) -> Option<Refusal> {
        None
    }
    fn waits_for(&self, _: &Change) -> Vec<(RepoPath, &'static str)> {
        Vec::new()
    }
    fn needs(&self, _: &BTreeSet<&'static str>) -> Need {
        Need::default()
    }
    fn review(&self, change: &Change, deadline: Instant) -> Result<Report, String>;
    fn prefers_together(&self) -> bool {
        false
    }
    fn review_together(
        &self,
        changes: &[&Change],
        deadline: Instant,
    ) -> Result<Vec<Report>, String> {
        changes.iter().map(|change| self.review(change, deadline)).collect()
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub text: String,
    pub waits: bool,
}

#[derive(Clone, Debug, Default)]
pub struct Need {
    pub text: String,
    pub size: Option<u64>,
    pub from: &'static [&'static str],
}

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub findings: Vec<Finding>,
    pub unreviewed: Vec<(RepoPath, String)>,
    pub outside: Vec<RepoPath>,
    pub remarks: Vec<String>,
    pub doubts: Vec<String>,
    pub refused: Option<String>,
}

#[derive(Clone, Debug)]
pub struct Finding {
    pub rule: String,
    pub severity: Severity,
    pub location: Location,
    pub explanation: String,
    pub fix: String,
    pub shown: Option<usize>,
    pub was: Option<usize>,
    pub same: Option<String>,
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
    Held(Refusal),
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
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for (number, (module, _)) in jobs.iter().enumerate() {
        let same = |group: &&mut Vec<usize>| Arc::ptr_eq(&jobs[group[0]].0, module);
        match groups.iter_mut().find(same).filter(|_| module.prefers_together()) {
            Some(group) => group.push(number),
            None => groups.push(vec![number]),
        }
    }
    for numbers in groups {
        let (module, done, own) = (jobs[numbers[0]].0.clone(), sender.clone(), numbers.clone());
        let changes: Vec<_> = numbers.iter().map(|number| jobs[*number].1.clone()).collect();
        let started = thread::Builder::new().stack_size(STACK).spawn(move || {
            IN_MODULE.set(true);
            let views: Vec<_> = changes.iter().map(|change| &**change).collect();
            let review = AssertUnwindSafe(|| module.review_together(&views, deadline));
            let result = match panic::catch_unwind(review) {
                Ok(result) => result.map_err(Failure::Reported),
                Err(_) => Err(Failure::Panicked),
            };
            match result {
                Ok(reports) => {
                    for (number, report) in own.into_iter().zip(reports) {
                        let _ = done.send((number, Ok(report)));
                    }
                }
                Err(failure) => {
                    for number in own {
                        let _ = done.send((number, Err(failure.clone())));
                    }
                }
            }
        });
        if let Err(error) = started {
            for number in numbers {
                results[number] = Err(Failure::Reported(error.to_string()));
            }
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
