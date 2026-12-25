use serde_json::{Map, Value, json};

use crate::clean;
use crate::content::{RepoPath, Side};
use crate::findings::Notice;
use crate::module::Severity;
use crate::outcome::{ModuleState, Outcome, Verdict, blocks};
use crate::texts::Lang;

const SCHEMA: &str =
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
        .map(|ModuleState { name, failures, outside }| {
            json!({
                "name": clean::text(name),
                "complete": failures.is_empty(),
                "notItsOwn": outside.iter().map(artifact).collect::<Vec<_>>(),
            })
        })
        .collect();
    let mut properties = json!({
        "verdict": match verdict {
            Verdict::Clean => "clean",
            Verdict::Warnings => "warnings",
            Verdict::Blocking => "blocking",
            Verdict::Incomplete => "incomplete",
        },
        "complete": outcome.is_complete(),
        "scope": if outcome.only_changes { "changes" } else { "everything" },
        "files": outcome.files,
        "modules": modules,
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
            "results": outcome.notices.iter().map(result).collect::<Vec<_>>(),
            "properties": properties,
        }],
    });
    format!("{log:#}\n")
}

fn result(notice: &Notice) -> Value {
    let finding = &notice.finding;
    let mut physical = Map::new();
    physical.insert("artifactLocation".into(), artifact(&finding.location.path));
    if let Some(place) = notice.place {
        physical.insert(
            "region".into(),
            json!({
                "startLine": place.start.0,
                "startColumn": place.start.1,
                "endLine": place.end.0,
                "endColumn": place.end.1,
            }),
        );
    }
    let mut result = json!({
        "ruleId": clean::text(&finding.rule),
        "level": match finding.severity {
            Severity::High => "error",
            Severity::Medium => "warning",
            Severity::Low => "note",
        },
        "message": {"text": clean::text(&finding.explanation)},
        "locations": [{"physicalLocation": physical}],
        "partialFingerprints": {"stardome/v1": notice.fingerprint},
        "properties": {
            "module": clean::text(&notice.module),
            "fix": clean::text(&finding.fix),
            "blocks": blocks(finding.severity) && notice.new != Some(false),
            "side": match finding.location.side {
                Side::Before => "before",
                Side::After => "after",
            },
            "staged": notice.staged,
        },
    });
    if let Some(new) = notice.new {
        result["baselineState"] = json!(if new { "new" } else { "unchanged" });
    }
    result
}

fn notification(id: &str, text: &str, locations: Vec<Value>) -> Value {
    let mut notification =
        json!({"descriptor": {"id": id}, "level": "error", "message": {"text": text}});
    if !locations.is_empty() {
        notification["locations"] = Value::Array(locations);
    }
    notification
}

fn artifact(path: &RepoPath) -> Value {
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
