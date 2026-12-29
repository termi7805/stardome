use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use crate::config::{self, Action, Applied, Treatment};
use crate::content::{Change, RepoPath, Side};
use crate::dismissals::{self, Dismissals, Entry};
use crate::findings::{self, Notice, Origin};
use crate::module::{self, Failure, Finding, Module, Need, Refusal, Report};
use crate::packages;
use crate::scope::{Base, Collected, Scope, Unreviewed};
use crate::texts::{Lang, Reason};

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
    pub level: Action,
    pub runs: bool,
    pub failures: Vec<Failure>,
    pub outside: BTreeSet<RepoPath>,
    pub remarks: BTreeSet<String>,
    pub asleep: bool,
    pub pending: Option<Pending>,
}

pub struct Pending {
    pub kinds: BTreeSet<&'static str>,
    pub need: Need,
}

pub struct Outcome {
    pub config: Applied,
    pub dismissals: Dismissals,
    pub expired: Vec<Entry>,
    pub unmatched: Vec<Entry>,
    pub turned_off: usize,
    pub only_changes: bool,
    pub base: Option<Base>,
    pub files: usize,
    pub ignored: usize,
    pub binaries: usize,
    pub modules: Vec<ModuleState>,
    pub notices: Vec<Notice>,
    pub unreviewed: BTreeSet<Unreviewed>,
    pub remarks: Vec<String>,
}

impl Outcome {
    pub fn relevant(&self) -> impl Iterator<Item = &Notice> {
        self.notices.iter().filter(|notice| notice.new != Some(false) && !notice.is_dismissed())
    }

    pub fn dismissed(&self) -> impl Iterator<Item = &Notice> {
        self.notices.iter().filter(|notice| notice.new != Some(false) && notice.is_dismissed())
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

pub fn review(
    Collected { scope, config, mut dismissals }: Collected,
    modules: &[Arc<dyn Module>],
    limit: Duration,
    lang: Lang,
) -> Outcome {
    let settings = &config.settings;
    let ignored = scope.ignored.files.len() + scope.now_ignored.files.len();
    let Scope { only_changes, base, worktree, index, now_ignored, ignored: undated, .. } = scope;
    let mut unreviewed = scope.unreviewed;
    let mut tell = |reason| _ = unreviewed.insert(Unreviewed { path: None, reason });
    config.mistakes.iter().cloned().map(Reason::Configuration).for_each(&mut tell);
    let personal = &config.personal;
    let place = personal.shown.clone().unwrap_or_default();
    let broken = personal.mistakes.iter().cloned();
    broken.map(|one| Reason::Default(place.clone(), one)).for_each(&mut tell);
    dismissals.mistakes.iter().cloned().map(Reason::Dismissals).for_each(&mut tell);
    settings.missing(modules).into_iter().map(Reason::NotAvailable).for_each(&mut tell);
    if !modules.is_empty() && !modules.iter().any(|module| settings.works(&**module)) {
        tell(Reason::EverythingOff);
    }
    let binaries = worktree
        .files
        .iter()
        .filter(|file| {
            file.side(Side::After).or(file.side(Side::Before)).is_some_and(|v| v.is_binary())
        })
        .count();
    let files = worktree.files.len();
    let held = |module: &dyn Module| {
        let not_consented = || {
            let text = lang.needs_consent(module.name());
            (!settings.consents(module.name())).then_some(Refusal { text, waits: false })
        };
        let refusal = module.refusal().or_else(not_consented);
        refusal.filter(|_| settings.works(module)).map(Failure::Held)
    };
    let mut states: Vec<_> = modules
        .iter()
        .map(|module| ModuleState {
            name: module.name().to_string(),
            level: settings.level(module.name()),
            runs: settings.runs(module.name()),
            failures: held(&**module).into_iter().collect(),
            outside: BTreeSet::new(),
            remarks: BTreeSet::new(),
            asleep: settings.runs(module.name()) && !settings.works(&**module),
            pending: None,
        })
        .collect();
    let views = [
        (Origin::Current, worktree),
        (Origin::Staged, index.unwrap_or_default()),
        (Origin::NowIgnored, now_ignored),
        (Origin::Ignored, undated),
    ];
    let takes = |module: &dyn Module, origin| {
        let is_its_own = matches!(origin, Origin::Current | Origin::Staged);
        settings.works(module)
            && module.refusal().is_none()
            && settings.consents(module.name())
            && (is_its_own || module.reads_ignored())
    };
    for (state, module) in states.iter_mut().zip(modules).filter(|(state, _)| state.asleep) {
        let changes = views.iter().filter(|(origin, _)| *origin != Origin::Ignored);
        let waiting = changes.flat_map(|(_, change)| module.waits_for(change));
        let read = waiting.filter(|(path, _)| settings.reads(&**module, path));
        let kinds: BTreeSet<_> = read.map(|(_, kind)| kind).collect();
        if !kinds.is_empty() {
            state.pending = Some(Pending { need: module.needs(&kinds), kinds });
        }
    }
    let mut paths = BTreeSet::new();
    let mut stages = Vec::new();
    let mut jobs = Vec::new();
    for (origin, change) in views {
        let versions = change.files.iter().flat_map(|file| [&file.before, &file.after]);
        paths.extend(versions.flatten().map(|version| version.path.clone()));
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
    let mut turned_off = BTreeSet::new();
    for (origin, change, before) in stages {
        let mut take = |view: &Change, is_before: bool| {
            let mut found = Vec::new();
            for (ModuleState { name, failures, outside, remarks, .. }, module) in
                states.iter_mut().zip(modules).filter(|_| !view.files.is_empty())
            {
                if !takes(&**module, origin) {
                    continue;
                }
                match results.next() {
                    Some(Ok(report)) => {
                        let Report {
                            findings,
                            unreviewed: skipped,
                            outside: not_its_own,
                            remarks: told,
                            doubts,
                            refused,
                        } = report;
                        remarks.extend(refused);
                        found.extend(findings.into_iter().map(|finding| (name.clone(), finding)));
                        if !is_before {
                            outside.extend(not_its_own);
                            remarks.extend(told);
                            unreviewed.extend(doubts.into_iter().map(|doubt| {
                                let reason = Reason::Module(name.clone(), doubt);
                                Unreviewed { path: None, reason }
                            }));
                            let skipped = skipped
                                .into_iter()
                                .filter(|(path, _)| settings.reads(&**module, path));
                            unreviewed.extend(skipped.map(|(path, reason)| {
                                let reason = Reason::Module(name.clone(), reason);
                                Unreviewed { path: Some(path), reason }
                            }));
                        }
                    }
                    Some(Err(failure)) if !failures.contains(&failure) => failures.push(failure),
                    _ => {}
                }
            }
            let mut found = findings::prepare(found, view);
            found.retain_mut(|notice| {
                let Finding { rule, location, .. } = &notice.finding;
                let treatment = settings.treatment(&notice.module, rule, &location.path);
                notice.blocks_from = match treatment {
                    _ if origin == Origin::Ignored && !settings.ignored_block() => None,
                    Treatment::BlockFrom(severity) => Some(severity),
                    Treatment::Off | Treatment::Warn => None,
                };
                if treatment == Treatment::Off && !is_before {
                    turned_off.insert((location.path.clone(), notice.fingerprint.clone()));
                }
                treatment != Treatment::Off
            });
            found
        };
        let mut current = take(&change, false);
        let known = take(&before, true);
        if only_changes && origin != Origin::Ignored {
            findings::mark_new(&mut current, &known, &change);
        }
        dismissals.apply(&mut current);
        findings::add(&mut notices, current, origin);
        if only_changes {
            let settings = config::review(&change, &personal.layer, modules, lang);
            let settings = settings.map(|one| (config::NAME, one));
            let accepted = dismissals::review(&change, &dismissals, lang);
            let own = settings.into_iter().chain(accepted.map(|one| (dismissals::NAME, one)));
            let found = own.map(|(name, finding)| (name.to_string(), finding)).collect();
            let mut found = findings::prepare(found, &change);
            findings::mark_new(&mut found, &[], &change);
            findings::add(&mut notices, found, origin);
        }
    }
    let was_judged = |entry: &Entry| {
        let path = RepoPath::new(entry.path.as_str());
        let module = modules.iter().zip(&states).find(|(_, state)| state.name == entry.module());
        let on = module.is_none_or(|(_, state)| {
            let treatment = settings.treatment(&state.name, &entry.rule, &path);
            state.runs && !state.asleep && state.failures.is_empty() && treatment != Treatment::Off
        });
        on && (!only_changes || paths.contains(&path))
            && !unreviewed.iter().any(|item| item.path.as_ref() == Some(&path))
    };
    let (expired, unmatched) = dismissals.leftovers(was_judged);
    findings::group(&mut notices, packages::NAME, |paths| lang.also_in(paths));
    Outcome {
        config,
        dismissals,
        expired,
        unmatched,
        turned_off: turned_off.len(),
        only_changes,
        base,
        files,
        ignored,
        binaries,
        modules: states,
        notices,
        unreviewed,
        remarks: Vec::new(),
    }
}
