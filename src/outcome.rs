use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use crate::content::{Change, RepoPath, Side};
use crate::findings::{self, Notice, Origin};
use crate::module::{self, Failure, Module, Report};
use crate::scope::{Base, Scope, Unreviewed};
use crate::texts::Reason;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    Clean,
    Warnings,
    Blocking,
    Incomplete,
}

impl Verdict {
    pub fn exit_code(self) -> u8 {
        match self {
            Self::Clean | Self::Warnings => 0,
            Self::Blocking => 1,
            Self::Incomplete => 3,
        }
    }
}

pub struct ModuleState {
    pub name: String,
    pub failures: Vec<Failure>,
    pub outside: BTreeSet<RepoPath>,
}

pub struct Outcome {
    pub only_changes: bool,
    pub base: Option<Base>,
    pub files: usize,
    pub ignored: usize,
    pub binaries: usize,
    pub modules: Vec<ModuleState>,
    pub notices: Vec<Notice>,
    pub unreviewed: BTreeSet<Unreviewed>,
}

impl Outcome {
    pub fn relevant(&self) -> impl Iterator<Item = &Notice> {
        self.notices.iter().filter(|notice| notice.new != Some(false))
    }

    pub fn is_complete(&self) -> bool {
        let failed = self.modules.iter().any(|module| !module.failures.is_empty());
        !self.modules.is_empty() && !failed && self.unreviewed.is_empty()
    }

    pub fn verdict(&self) -> Verdict {
        if self.relevant().any(Notice::blocks) {
            Verdict::Blocking
        } else if !self.is_complete() {
            Verdict::Incomplete
        } else if self.relevant().next().is_some() {
            Verdict::Warnings
        } else {
            Verdict::Clean
        }
    }
}

pub fn review(scope: Scope, modules: &[Arc<dyn Module>], limit: Duration) -> Outcome {
    let ignored = scope.ignored.files.len() + scope.now_ignored.files.len();
    let Scope { only_changes, base, worktree, index, now_ignored, ignored: undated, .. } = scope;
    let mut unreviewed = scope.unreviewed;
    let binaries = worktree
        .files
        .iter()
        .filter(|file| {
            file.side(Side::After).or(file.side(Side::Before)).is_some_and(|v| v.is_binary())
        })
        .count();
    let files = worktree.files.len();
    let mut states: Vec<_> = modules
        .iter()
        .map(|module| ModuleState {
            name: module.name().to_string(),
            failures: Vec::new(),
            outside: BTreeSet::new(),
        })
        .collect();
    let views = [
        (Origin::Current, worktree),
        (Origin::Staged, index.unwrap_or_default()),
        (Origin::NowIgnored, now_ignored),
        (Origin::Ignored, undated),
    ];
    let takes = |module: &dyn Module, origin| {
        matches!(origin, Origin::Current | Origin::Staged) || module.reads_ignored()
    };
    let mut stages = Vec::new();
    let mut jobs = Vec::new();
    for (origin, change) in views {
        let before = Arc::new(change.starting_point());
        let change = Arc::new(change);
        for view in [&change, &before] {
            if !view.files.is_empty() {
                let takers = modules.iter().filter(|module| takes(&***module, origin));
                jobs.extend(takers.map(|module| (module.clone(), view.clone())));
            }
        }
        stages.push((origin, change, before));
    }
    let mut results = module::run_all(&jobs, limit).into_iter();
    let mut notices = Vec::new();
    for (origin, change, before) in stages {
        let mut take = |view: &Change, is_before: bool| {
            let mut found = Vec::new();
            for (ModuleState { name, failures, outside }, module) in
                states.iter_mut().zip(modules).filter(|_| !view.files.is_empty())
            {
                if !takes(&**module, origin) {
                    continue;
                }
                match results.next() {
                    Some(Ok(report)) => {
                        let Report { findings, unreviewed: skipped, outside: not_its_own } = report;
                        found.extend(findings.into_iter().map(|finding| (name.clone(), finding)));
                        if !is_before {
                            outside.extend(not_its_own);
                            unreviewed.extend(skipped.into_iter().map(|(path, reason)| {
                                let reason = Reason::Module(name.clone(), reason);
                                Unreviewed { path: Some(path), reason }
                            }));
                        }
                    }
                    Some(Err(failure)) if !failures.contains(&failure) => failures.push(failure),
                    _ => {}
                }
            }
            findings::prepare(found, view)
        };
        let mut current = take(&change, false);
        let known = take(&before, true);
        if only_changes && origin != Origin::Ignored {
            findings::mark_new(&mut current, &known, &change);
        }
        findings::add(&mut notices, current, origin);
    }
    Outcome { only_changes, base, files, ignored, binaries, modules: states, notices, unreviewed }
}
