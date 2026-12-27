use std::cmp::Reverse;
use std::collections::{BTreeSet, HashSet};
use std::fs::File;
use std::io::Read;
use std::path::Path;
use std::time::Duration;

use serde_json::{Value, json};

use crate::config::Treatment;
use crate::content::{RepoPath, Side};
use crate::findings::Notice;
use crate::git::Repo;
use crate::module::Severity;
use crate::outcome::Outcome;
use crate::summary::{self, id_of, severity, short, shown};
use crate::texts::{Lang, Problem};
use crate::{config, dismissals};

const LARGEST: u64 = 8 << 20;
const MOST: usize = 2000;
const TRAPS: &str = "stardome:traps/";
const DODGES: [&str; 14] = [
    "removed-test",
    "disabled-test",
    "empty-test",
    "removed-check",
    "weaker-check",
    "trivial-check",
    "voided-check",
    "silenced-warning",
    "silenced-file",
    "silenced-security",
    "disabled-rule",
    "voided-verification",
    "removed-verification",
    "lowered-coverage",
];
const OF_TESTS: [&str; 5] =
    ["disabled-test", "empty-test", "focused-test", "trivial-check", "voided-check"];

struct Spot {
    id: String,
    path: String,
    line: Option<usize>,
    removed: bool,
}

struct Past {
    rule: String,
    severity: String,
    spot: Spot,
}

pub struct Earlier {
    base: Option<String>,
    past: Vec<Past>,
    partial: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doubt {
    OtherBase,
    NotReviewed,
    Off,
    Dismissed,
    AlreadyThere,
    Ignored,
    NoFile,
    Dodged(String),
}

pub struct Compared<'a> {
    known: HashSet<*const Notice>,
    partial: bool,
    gone: Vec<&'a Past>,
    unclear: Vec<(&'a Past, Doubt)>,
}

impl Past {
    fn is_like(&self, notice: &Notice) -> bool {
        let location = &notice.finding.location;
        self.rule == notice.finding.rule
            && self.spot.path == shown(&location.path)
            && self.spot.removed == (location.side == Side::Before)
    }

    fn is(&self, notice: &Notice) -> bool {
        self.rule == notice.finding.rule && self.spot.id == id_of(notice)
    }

    fn trap(&self) -> Option<&str> {
        self.rule.strip_prefix(TRAPS)
    }
}

impl Earlier {
    pub fn read(path: &Path) -> Result<Self, Problem> {
        let failed = |why: String| Problem::Earlier(why);
        let mut bytes = Vec::new();
        let file = File::open(path).map_err(|error| failed(error.to_string()))?;
        file.take(LARGEST + 1).read_to_end(&mut bytes).map_err(|e| failed(e.to_string()))?;
        if bytes.len() as u64 > LARGEST {
            return Err(failed(format!("> {} MiB", LARGEST >> 20)));
        }
        let told: Value = serde_json::from_slice(&bytes).map_err(|e| failed(e.to_string()))?;
        if told["format"] != summary::FORMAT {
            return Err(failed(format!("format {}", told["format"])));
        }
        let (mut past, mut partial) = groups(&told).ok_or_else(|| failed("findings".into()))?;
        partial |= past.len() > MOST;
        past.truncate(MOST);
        let base = told["base"].as_str().map(Into::into);
        Ok(Self { base, past, partial })
    }

    pub fn compare(
        &self,
        outcome: &Outcome,
        folder: &Path,
        limit: Duration,
    ) -> Result<Compared<'_>, Problem> {
        let mut now: Vec<_> = outcome.relevant().collect();
        let mut left: Vec<_> = self.past.iter().collect();
        let mut known = HashSet::new();
        let mut pair = |same: &dyn Fn(&Past, &Notice) -> bool| {
            left.retain(|past| {
                let near = |notice: &Notice| {
                    let line = notice.place.map_or(0, |place| place.start.0);
                    let far = line.abs_diff(past.spot.line.unwrap_or(0));
                    (Reverse(past.is_like(notice)), far)
                };
                let alike = now.iter().enumerate().filter(|(_, notice)| same(past, notice));
                let Some((at, _)) = alike.min_by_key(|(_, notice)| near(notice)) else {
                    return true;
                };
                known.insert(std::ptr::from_ref(now.remove(at)));
                false
            });
        };
        pair(&|past, notice| past.is(notice) && past.is_like(notice));
        pair(&Past::is);
        pair(&Past::is_like);
        let repo = Repo::find(folder, limit)?;
        let paths = left.iter().map(|past| RepoPath::new(past.spot.path.as_str()));
        let ignored: BTreeSet<_> = repo.ignores(&paths.collect())?.iter().map(shown).collect();
        let doubt = |past: &Past| {
            if self.base != outcome.base.as_ref().map(|base| base.commit.clone()) {
                return Some(Doubt::OtherBase);
            }
            let still = || outcome.notices.iter().filter(|notice| past.is(notice));
            if still().any(Notice::is_dismissed) {
                return Some(Doubt::Dismissed);
            }
            if still().any(|notice| notice.new == Some(false) && past.is_like(notice)) {
                return Some(Doubt::AlreadyThere);
            }
            if let Some(doubt) = unseen(past, outcome) {
                return Some(doubt);
            }
            let there = RepoPath::new(past.spot.path.as_str())
                .inside()
                .is_some_and(|path| repo.root.join(path).symlink_metadata().is_ok());
            if there && ignored.contains(&past.spot.path) {
                return Some(Doubt::Ignored);
            }
            if !there && past.trap().is_some_and(|rule| OF_TESTS.contains(&rule)) {
                return Some(Doubt::NoFile);
            }
            let dodge = now.iter().find(|notice| {
                let rule = notice.finding.rule.strip_prefix(TRAPS);
                let here = shown(&notice.finding.location.path) == past.spot.path;
                here && rule.is_some_and(|rule| DODGES.contains(&rule))
            });
            dodge.map(|notice| Doubt::Dodged(notice.finding.rule.clone()))
        };
        let (mut gone, mut unclear) = (Vec::new(), Vec::new());
        for past in left {
            match doubt(past) {
                Some(doubt) => unclear.push((past, doubt)),
                None => gone.push(past),
            }
        }
        Ok(Compared { known, partial: self.partial, gone, unclear })
    }
}

fn groups(told: &Value) -> Option<(Vec<Past>, bool)> {
    let more = |told: &Value, key: &str| told[key].as_u64().is_some_and(|more| more > 0);
    let mut partial = more(told, "moreFindings");
    let mut past = Vec::new();
    for group in told["findings"].as_array()? {
        partial |= more(group, "morePlaces");
        for place in group["places"].as_array()? {
            past.push(Past {
                rule: group["rule"].as_str()?.into(),
                severity: group["severity"].as_str()?.into(),
                spot: Spot {
                    id: place["id"].as_str()?.into(),
                    path: place["path"].as_str()?.into(),
                    line: place["line"].as_u64().and_then(|line| line.try_into().ok()),
                    removed: place["removed"].as_bool()?,
                },
            });
        }
    }
    Some((past, partial))
}

fn unseen(past: &Past, outcome: &Outcome) -> Option<Doubt> {
    let skipped = outcome
        .unreviewed
        .iter()
        .any(|item| item.path.as_ref().is_none_or(|path| shown(path) == past.spot.path));
    if skipped {
        return Some(Doubt::NotReviewed);
    }
    let name = past.rule.rsplit_once('/').map_or("", |(name, _)| name);
    if [config::NAME, dismissals::NAME].contains(&name) {
        return None;
    }
    let Some(module) = outcome.modules.iter().find(|module| module.name == name) else {
        return Some(Doubt::Off);
    };
    if module.asleep || !module.failures.is_empty() {
        return Some(Doubt::NotReviewed);
    }
    let path = RepoPath::new(past.spot.path.as_str());
    let treatment = outcome.config.settings.treatment(name, &past.rule, &path);
    (treatment == Treatment::Off).then_some(Doubt::Off)
}

impl Compared<'_> {
    pub fn knows(&self, notice: &Notice) -> bool {
        self.known.contains(&std::ptr::from_ref(notice))
    }

    pub fn told(&self, lang: Lang) -> Value {
        let one = |past: &Past| {
            json!({
                "id": short(&past.spot.id),
                "rule": short(&past.rule),
                "name": lang.short_name(&past.rule),
                "severity": known_severity(&past.severity),
                "path": short(&past.spot.path),
                "line": past.spot.line,
                "removed": past.spot.removed,
            })
        };
        let unclear = self.unclear.iter().map(|(past, doubt)| {
            let mut told = one(past);
            told["why"] = doubt.name().into();
            told["reason"] = short(&lang.doubt(doubt)).into();
            told
        });
        json!({
            "partial": self.partial,
            "gone": self.gone.iter().map(|past| one(past)).collect::<Vec<_>>(),
            "unclear": unclear.collect::<Vec<_>>(),
        })
    }
}

fn known_severity(told: &str) -> &'static str {
    let all = [Severity::High, Severity::Medium];
    all.into_iter().map(severity).find(|one| *one == told).unwrap_or(severity(Severity::Low))
}

impl Doubt {
    fn name(&self) -> &'static str {
        match self {
            Self::OtherBase => "otherBase",
            Self::NotReviewed => "notReviewed",
            Self::Off => "off",
            Self::Dismissed => "dismissed",
            Self::AlreadyThere => "alreadyThere",
            Self::Ignored => "ignored",
            Self::NoFile => "noFile",
            Self::Dodged(_) => "dodged",
        }
    }
}
