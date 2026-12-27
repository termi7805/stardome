use serde_json::{Map, Value, json};

use crate::clean;
use crate::config::{Action, Origin as From, Source};
use crate::content::{RepoPath, Side};
use crate::dismissals::{Dismissal, Entry, State};
use crate::findings::{Notice, Origin, Place};
use crate::module::{Finding, Severity};
use crate::outcome::{ModuleState, Outcome};
use crate::summary;
use crate::texts::Lang;

pub const SCHEMA: &str =
    "https://docs.oasis-open.org/sarif/sarif/v2.1.0/errata01/os/schemas/sarif-schema-2.1.0.json";

pub fn render(outcome: &Outcome, lang: Lang) -> String {
    let verdict = outcome.verdict();
    let mut notifications: Vec<_> = outcome
        .unreviewed
        .iter()
        .map(|item| {
            let locations: Vec<_> = item
                .path
                .iter()
                .map(|path| json!({"physicalLocation": {"artifactLocation": artifact(path)}}))
                .collect();
            notification("unreviewed", &lang.reason(&item.reason), locations)
        })
        .collect();
    for ModuleState { name, failures, .. } in &outcome.modules {
        for failure in failures {
            let message = format!("{}: {}", clean::text(name), lang.failure(failure));
            notifications.push(notification("module-failed", &message, Vec::new()));
        }
    }
    if outcome.modules.is_empty() {
        notifications.push(notification("no-modules", lang.no_modules(), Vec::new()));
    }
    let modules: Vec<_> = outcome
        .modules
        .iter()
        .map(|state| {
            let ModuleState { name, level, runs, failures, outside, remarks, .. } = state;
            json!({
                "name": clean::text(name),
                "complete": *runs && !state.asleep && failures.is_empty(),
                "level": match level {
                    Action::Off => "off",
                    Action::Warn => "warn",
                    Action::Block => "block",
                },
                "pending": state.pending.as_ref().map(|pending| summary::pending_of(name, pending, lang)),
                "remarks": remarks.iter().map(|one| clean::text(one)).collect::<Vec<_>>(),
                "notItsOwn": outside.iter().map(artifact).collect::<Vec<_>>(),
            })
        })
        .collect();
    let by_default = outcome.config.settings.set_by(From::Default).into_iter();
    let by_default = by_default.map(|one| (clean::text(one.name), json!(one.value)));
    let mut properties = json!({
        "verdict": summary::name(verdict),
        "complete": outcome.is_complete(),
        "scope": if outcome.only_changes { "changes" } else { "everything" },
        "files": outcome.files,
        "ignoredFiles": outcome.ignored,
        "modules": modules,
        "configuration": {
            "profile": outcome.config.settings.profile().word(),
            "source": match outcome.config.source {
                _ if !outcome.config.found => "default",
                Source::Folder => "folder",
                Source::Base(_) | Source::NoCommits => "base",
            },
            "valid": outcome.config.mistakes.is_empty(),
            "otherInFolder": outcome.config.other_in_folder,
            "byDefault": by_default.collect::<Map<_, _>>(),
            "defaultValid": outcome.config.personal.mistakes.is_empty(),
            "turnedOff": outcome.turned_off,
        },
        "dismissals": {
            "source": match outcome.dismissals.source {
                _ if !outcome.dismissals.found => "none",
                Source::Folder => "folder",
                Source::Base(_) | Source::NoCommits => "base",
            },
            "valid": outcome.dismissals.mistakes.is_empty(),
            "otherInFolder": outcome.dismissals.other_in_folder,
            "applied": outcome.dismissed().count(),
            "expired": entries(&outcome.expired),
            "unmatched": entries(&outcome.unmatched),
        },
    });
    if let Some(base) = &outcome.base {
        properties["base"] = json!({"name": clean::text(&base.name), "commit": base.commit});
    }
    let log = json!({
        "$schema": SCHEMA,
        "version": "2.1.0",
        "runs": [{
            "tool": {"driver": {
                "name": "Stardome",
                "version": env!("CARGO_PKG_VERSION"),
                "semanticVersion": env!("CARGO_PKG_VERSION"),
            }},
            "language": match lang { Lang::Es => "es", Lang::En => "en" },
            "columnKind": "unicodeCodePoints",
            "originalUriBaseIds": {"ROOT": {"description": {"text": lang.root()}}},
            "invocations": [{
                "executionSuccessful": outcome.is_complete(),
                "exitCode": verdict.exit_code(),
                "toolExecutionNotifications": notifications,
            }],
            "results": outcome.notices.iter().map(|notice| result(notice, lang)).collect::<Vec<_>>(),
            "properties": properties,
        }],
    });
    format!("{log:#}\n")
}

pub fn region(place: Place) -> Value {
    json!({
        "startLine": place.start.0,
        "startColumn": place.start.1,
        "endLine": place.end.0,
        "endColumn": place.end.1,
    })
}

pub fn plain(finding: &Finding, rule: &str, place: Option<Place>) -> Value {
    let mut physical = Map::new();
    physical.insert("artifactLocation".into(), artifact(&finding.location.path));
    if let Some(place) = place {
        physical.insert("region".into(), region(place));
    }
    json!({
        "ruleId": clean::text(rule),
        "level": match finding.severity {
            Severity::High => "error",
            Severity::Medium => "warning",
            Severity::Low => "note",
        },
        "message": {"text": clean::text(&finding.explanation)},
        "locations": [{"physicalLocation": physical}],
        "properties": {
            "fix": clean::text(&finding.fix),
            "side": match finding.location.side {
                Side::Before => "before",
                Side::After => "after",
            },
        },
    })
}

fn result(notice: &Notice, lang: Lang) -> Value {
    let finding = &notice.finding;
    let ignored = matches!(notice.origin, Origin::NowIgnored | Origin::Ignored);
    let mut result = plain(finding, &finding.rule, notice.place);
    if ignored {
        let message = clean::text(&finding.explanation);
        result["message"]["text"] = json!(format!("{message} {}", lang.ignored(notice)));
    }
    result["partialFingerprints"] = json!({"stardome/v1": notice.fingerprint});
    for (name, value) in [
        ("module", json!(clean::text(&notice.module))),
        ("blocks", json!(notice.blocks())),
        ("staged", json!(notice.origin == Origin::Staged)),
        ("ignored", json!(ignored)),
    ] {
        result["properties"][name] = value;
    }
    result["suppressions"] = notice.dismissal.iter().map(suppression).collect();
    if let Some(new) = notice.new {
        result["baselineState"] = json!(if new { "new" } else { "unchanged" });
    }
    result
}

fn suppression(dismissal: &Dismissal) -> Value {
    let mut suppression = json!({
        "kind": "external",
        "status": if dismissal.is_applied() { "accepted" } else { "underReview" },
        "justification": clean::text(&dismissal.reason),
        "properties": {
            "state": match dismissal.state {
                State::Applied => "applied",
                State::Expired => "expired",
                State::Pending => "notInBase",
            },
        },
    });
    if let Some(date) = dismissal.expires {
        suppression["properties"]["expires"] = json!(date.to_string());
    }
    if let Some(path) = &dismissal.was_in {
        suppression["properties"]["dismissedIn"] = artifact(&RepoPath::new(path.as_str()));
    }
    suppression
}

fn entries(entries: &[Entry]) -> Vec<Value> {
    let entry = |entry: &Entry| {
        let mut shown = json!({
            "ruleId": clean::text(&entry.rule),
            "artifactLocation": artifact(&RepoPath::new(entry.path.as_str())),
            "justification": clean::text(&entry.reason),
        });
        if let Some(date) = entry.expires {
            shown["expires"] = json!(date.to_string());
        }
        shown
    };
    entries.iter().map(entry).collect()
}

fn notification(id: &str, text: &str, locations: Vec<Value>) -> Value {
    let mut notification =
        json!({"descriptor": {"id": id}, "level": "error", "message": {"text": text}});
    if !locations.is_empty() {
        notification["locations"] = Value::Array(locations);
    }
    notification
}

pub fn artifact(path: &RepoPath) -> Value {
    let uri: String = path
        .as_bytes()
        .iter()
        .map(|byte| match byte {
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' | b'/' => {
                char::from(*byte).to_string()
            }
            byte => format!("%{byte:02X}"),
        })
        .collect();
    json!({"uri": uri, "uriBaseId": "ROOT"})
}
