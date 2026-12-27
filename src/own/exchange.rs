use std::collections::BTreeMap;
use std::ops::Range;

use serde_json::{Value, json};

use crate::clean;
use crate::content::{Change, File, RepoPath, Side, Version};
use crate::module::{Finding, Location, Report, Severity};
use crate::texts::Lang;

pub const FORMAT: u64 = 1;
pub const CHANGE: &str = "/change";
pub const LARGEST_ANSWER: usize = 4 << 20;
const MOST: usize = 1000;
const LONGEST_RULE: usize = 80;
const SIDES: [(Side, &str); 2] = [(Side::Before, "before"), (Side::After, "after")];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    NotJson,
    NotSarif,
    Failed(String),
}

pub struct Request<'a> {
    pub text: String,
    pub files: Vec<(RepoPath, &'a [u8])>,
    pub skipped: Vec<RepoPath>,
}

pub fn request<'a>(
    module: &str,
    change: &'a Change,
    covers: impl Fn(&RepoPath) -> bool,
    only_changes: bool,
    lang: Lang,
) -> Request<'a> {
    let (mut files, mut told, mut skipped) = (Vec::new(), Vec::new(), Vec::new());
    for file in &change.files {
        let versions = SIDES.map(|(side, _)| file.side(side));
        let present = || versions.iter().flatten();
        if !present().any(|version| covers(&version.path)) {
            continue;
        }
        let is_plain = |version: &&std::sync::Arc<Version>| {
            version.path.inside().is_some() && str::from_utf8(version.path.as_bytes()).is_ok()
        };
        if !present().all(is_plain) {
            skipped.extend(present().next_back().map(|version| version.path.clone()));
            continue;
        }
        let mut shown = |side: usize| {
            let version = versions[side]?;
            let path = String::from_utf8_lossy(version.path.as_bytes()).into_owned();
            let copy = format!("{}/{path}", SIDES[side].1);
            files.push((RepoPath::new(copy.as_str()), version.bytes()));
            Some(json!({
                "path": path,
                "file": format!("{CHANGE}/{copy}"),
                "link": version.symlink,
                "binary": version.is_binary(),
            }))
        };
        let (before, after) = (shown(0), shown(1));
        let lines = |range: &Range<usize>| json!({"start": range.start, "count": range.len()});
        let hunks = file.hunks.iter();
        let hunks =
            hunks.map(|one| json!({"before": lines(&one.removed), "after": lines(&one.added)}));
        told.push(json!({"before": before, "after": after, "lines": hunks.collect::<Vec<_>>()}));
    }
    let text = json!({
        "format": FORMAT,
        "module": module,
        "language": lang.pick("es", "en"),
        "scope": if only_changes { "changes" } else { "everything" },
        "starting": change.starting,
        "files": told,
    });
    Request { text: text.to_string(), files, skipped }
}

struct Reader<'a> {
    module: &'a str,
    change: &'a Change,
    given: BTreeMap<(Side, &'a [u8]), &'a Version>,
    lang: Lang,
}

pub fn answer(
    bytes: &[u8],
    module: &str,
    change: &Change,
    covers: impl Fn(&RepoPath) -> bool,
    lang: Lang,
) -> Result<Report, Trouble> {
    let log: Value = serde_json::from_slice(bytes).map_err(|_| Trouble::NotJson)?;
    if log["version"] != "2.1.0" {
        return Err(Trouble::NotSarif);
    }
    let covered = |file: &&File| {
        SIDES.iter().filter_map(|(side, _)| file.side(*side)).any(|version| covers(&version.path))
    };
    let mut given = BTreeMap::new();
    for file in change.files.iter().filter(covered) {
        for (side, _) in SIDES {
            if let Some(version) = file.side(side) {
                given.insert((side, version.path.as_bytes()), &**version);
            }
        }
    }
    let reader = Reader { module, change, given, lang };
    let mut report = Report::default();
    let runs = log["runs"].as_array().filter(|runs| !runs.is_empty()).ok_or(Trouble::NotSarif)?;
    for run in runs {
        reader.run(run, &mut report)?;
    }
    Ok(report)
}

impl Reader<'_> {
    fn run(&self, run: &Value, report: &mut Report) -> Result<(), Trouble> {
        self.notifications(run, report)?;
        let results = run["results"].as_array().ok_or(Trouble::NotSarif)?;
        let in_points = run["columnKind"] == "unicodeCodePoints";
        let (mut lost, mut left) = (0, 0);
        for result in results {
            let kind = match &result["kind"] {
                Value::Null => "fail",
                kind => kind.as_str().ok_or(Trouble::NotSarif)?,
            };
            if matches!(kind, "pass" | "notApplicable" | "informational") {
                continue;
            }
            let text = result["message"]["text"].as_str().map(str::trim);
            let text = text.filter(|text| !text.is_empty()).ok_or(Trouble::NotSarif)?;
            let severity = severity(run, result).ok_or(Trouble::NotSarif)?;
            if report.findings.len() == MOST {
                left += 1;
                continue;
            }
            let physical = &result["locations"][0]["physicalLocation"];
            let asked = side(&result["properties"]["side"]);
            let Some((side, version)) = self.version(&physical["artifactLocation"]["uri"], asked)
            else {
                lost += 1;
                continue;
            };
            let old = self.change.file(side, &version.path).and_then(|file| file.before.as_ref());
            let was = old.filter(|_| side == Side::After);
            let was = was.and_then(|old| range(old, &result["properties"]["was"], in_points));
            let was = was.map(|range| range.start);
            let shown = range(version, &physical["region"], in_points);
            let whole = range(version, &physical["contextRegion"], in_points);
            let whole = shown
                .clone()
                .zip(whole)
                .filter(|(shown, whole)| whole.start <= shown.start && shown.end <= whole.end);
            let (range, shown) = match whole {
                Some((shown, whole)) => (Some(whole.start..shown.end), Some(shown.start)),
                None => (shown, None),
            };
            let id = result["ruleId"].as_str().or(result["rule"]["id"].as_str());
            let told = clean::text(text);
            let fix = result["properties"]["fix"].as_str().map(str::trim);
            let fix = fix.filter(|fix| !fix.is_empty()).map(clean::text);
            report.findings.push(Finding {
                rule: format!("{}/{}", self.module, rule(id.unwrap_or_default())),
                severity,
                location: Location { path: version.path.clone(), side, range },
                explanation: self.lang.says(self.module, &told),
                fix: fix.unwrap_or_else(|| self.lang.look_yourself(self.module)),
                shown,
                was,
                context: None,
                detail: told,
                same: None,
            });
        }
        if lost > 0 {
            report.doubts.push(self.lang.lost_places(lost));
        }
        if left > 0 {
            report.doubts.push(self.lang.too_many_findings(left, MOST));
        }
        Ok(())
    }

    fn notifications(&self, run: &Value, report: &mut Report) -> Result<(), Trouble> {
        for invocation in run["invocations"].as_array().into_iter().flatten() {
            let mut told = false;
            for kind in ["toolExecutionNotifications", "toolConfigurationNotifications"] {
                let list = invocation[kind].as_array().into_iter().flatten();
                for one in list.filter(|one| one["level"] == "error") {
                    told = true;
                    let text = clean::text(one["message"]["text"].as_str().unwrap_or("?"));
                    let place = &one["locations"][0]["physicalLocation"]["artifactLocation"];
                    match self.version(&place["uri"], None) {
                        Some((_, version)) => {
                            report.unreviewed.push((version.path.clone(), text));
                        }
                        None if report.doubts.len() < MOST => report.doubts.push(text),
                        None => {}
                    }
                }
            }
            if invocation["executionSuccessful"] == false && !told {
                let why = invocation["exitCodeDescription"].as_str().unwrap_or_default();
                return Err(Trouble::Failed(clean::text(why)));
            }
        }
        Ok(())
    }

    fn version(&self, uri: &Value, asked: Option<Side>) -> Option<(Side, &Version)> {
        let text = uri.as_str()?;
        let path = decoded(text.strip_prefix("file://").unwrap_or(text))?;
        let inside = SIDES.iter().find_map(|(side, name)| {
            let folder = format!("{CHANGE}/{name}/");
            Some((*side, path.strip_prefix(folder.as_bytes())?))
        });
        let (asked, path) = match inside {
            Some((side, path)) => (Some(side), path),
            None => (asked, path.strip_prefix(b"./").unwrap_or(&path)),
        };
        let sides = match asked {
            Some(side) => vec![side],
            None => vec![Side::After, Side::Before],
        };
        let found =
            sides.into_iter().find_map(|side| Some((side, *self.given.get(&(side, path))?)));
        found.filter(|(side, version)| self.change.file(*side, &version.path).is_some())
    }
}

fn side(asked: &Value) -> Option<Side> {
    SIDES.iter().find(|(_, name)| asked == name).map(|(side, _)| *side)
}

fn severity(run: &Value, result: &Value) -> Option<Severity> {
    let by_rule = || {
        let driver = &run["tool"]["driver"]["rules"];
        let by_place = result["ruleIndex"].as_u64().and_then(|at| driver.get(at as usize));
        let by_id = || {
            let id = result["ruleId"].as_str()?;
            driver.as_array()?.iter().find(|rule| rule["id"] == id)
        };
        let rule = by_place.or_else(by_id)?;
        rule["defaultConfiguration"]["level"].as_str()
    };
    let level = match &result["level"] {
        Value::Null => by_rule().unwrap_or("warning"),
        level => level.as_str()?,
    };
    Some(match level {
        "error" => Severity::High,
        "warning" => Severity::Medium,
        "note" | "none" => Severity::Low,
        _ => return None,
    })
}

fn rule(id: &str) -> String {
    let plain = |c: char| if c.is_ascii_alphanumeric() || c == '.' || c == '_' { c } else { '-' };
    let id: String = id.chars().take(LONGEST_RULE).map(plain).collect();
    let id = id.split('-').filter(|part| !part.is_empty()).collect::<Vec<_>>().join("-");
    if id.is_empty() { "finding".to_string() } else { id }
}

fn decoded(uri: &str) -> Option<Vec<u8>> {
    let (mut bytes, mut path) = (uri.bytes(), Vec::new());
    while let Some(byte) = bytes.next() {
        if byte != b'%' {
            path.push(byte);
            continue;
        }
        let digit = |byte: Option<u8>| char::from(byte?).to_digit(16);
        let (high, low) = (digit(bytes.next())?, digit(bytes.next())?);
        path.push((high * 16 + low) as u8);
    }
    Some(path)
}

fn range(version: &Version, region: &Value, in_points: bool) -> Option<Range<usize>> {
    let number = |key: &str| region[key].as_u64().and_then(|number| usize::try_from(number).ok());
    let first = number("startLine")?;
    let last = number("endLine").unwrap_or(first);
    let place = |line: usize, column: Option<usize>, usual: fn(&Range<usize>) -> usize| {
        let range = version.line_range(line)?;
        let Some(column) = column else { return Some(usual(&range)) };
        let (mut left, mut at) = (column.checked_sub(1)?, range.start);
        for byte in &version.bytes()[range.clone()] {
            let is_start = byte & 0xc0 != 0x80;
            if is_start && left == 0 {
                return Some(at);
            }
            if is_start {
                left = left.saturating_sub(if *byte >= 0xf0 && !in_points { 2 } else { 1 });
            }
            at += 1;
        }
        Some(range.end)
    };
    let start = place(first, number("startColumn"), |line| line.start)?;
    let end = place(last, number("endColumn"), |line| line.end)?;
    (start <= end).then_some(start..end)
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;
    use crate::content::Content;

    const NAME: &str = "company:review";

    fn version(path: &str, text: &str) -> Option<Arc<Version>> {
        let content = Arc::new(Content::new(text.as_bytes().to_vec()));
        Some(Arc::new(Version { path: RepoPath::new(path), symlink: false, content }))
    }

    fn change() -> Change {
        Change::new(vec![
            File::new(version("src/a b.js", "one\n"), version("src/a b.js", "one\nñ😀two three\n")),
            File::new(version("gone.js", "old\n"), None),
            File::new(None, version("docs/x.md", "x\n")),
        ])
    }

    fn read(results: Value) -> Result<Report, Trouble> {
        let log = json!({"version": "2.1.0", "runs": [{"tool": {}, "results": results}]});
        let covers = |path: &RepoPath| !path.as_bytes().starts_with(b"docs/");
        answer(log.to_string().as_bytes(), NAME, &change(), covers, Lang::En)
    }

    fn at(uri: &str, region: Value) -> Value {
        json!([{"ruleId": "r", "message": {"text": "t"}, "locations": [{"physicalLocation": {
            "artifactLocation": {"uri": uri}, "region": region}}]}])
    }

    #[test]
    fn a_place_can_be_written_in_the_usual_ways_and_never_outside() {
        for uri in ["src/a%20b.js", "./src/a b.js", "/change/after/src/a%20b.js"] {
            let report =
                read(at(uri, json!({"startLine": 2, "startColumn": 4, "endColumn": 7}))).unwrap();
            let finding = &report.findings[0];
            assert_eq!(finding.location.path, RepoPath::new("src/a b.js"));
            assert_eq!(finding.location.range, Some(10..13), "{uri}");
            assert_eq!(
                (&finding.rule[..], finding.severity),
                ("company:review/r", Severity::Medium)
            );
        }
        assert_eq!(read(at("gone.js", json!({}))).unwrap().findings[0].location.side, Side::Before);
        let old = read(at("file:///change/before/src/a%20b.js", json!({"startLine": 1}))).unwrap();
        assert_eq!(old.findings[0].location.side, Side::Before);
        let outside = [
            "../x",
            "/etc/passwd",
            "src/../src/a b.js",
            "docs/x.md",
            "%2e%2e/x",
            "other.js",
            "https://x/src/a b.js",
            "/change/after/../after/src/a b.js",
            "%zz",
            "",
        ];
        for uri in outside {
            let report = read(at(uri, json!({}))).unwrap();
            assert_eq!((report.findings.len(), report.doubts.len()), (0, 1), "{uri}");
        }
    }

    #[test]
    fn an_odd_region_leaves_the_finding_in_the_whole_file() {
        for region in [
            json!({"startLine": 0}),
            json!({"startLine": 99}),
            json!({"startLine": -1}),
            json!({"startLine": 2, "endLine": 1}),
            json!({"startLine": 1, "startColumn": 0}),
            json!({"startLine": "1"}),
            json!(3),
            json!({"startLine": u64::MAX, "endLine": u64::MAX}),
        ] {
            let report = read(at("src/a b.js", region.clone())).unwrap();
            assert_eq!(report.findings[0].location.range, None, "{region}");
        }
        let long = read(at("src/a b.js", json!({"startLine": 2, "endColumn": 999}))).unwrap();
        assert_eq!(long.findings[0].location.range, Some(4..19));
    }

    #[test]
    fn a_rule_always_belongs_to_its_module() {
        let cases = [
            ("stardome:secrets/hardcoded-secret", "stardome-secrets-hardcoded-secret"),
            ("../../configuration/lowered", "..-..-configuration-lowered"),
            ("E501", "E501"),
            ("\u{202e}\n", "finding"),
            ("", "finding"),
        ];
        for (id, expected) in cases {
            assert_eq!(rule(id), expected);
        }
        assert!(rule(&"x".repeat(5000)).len() <= LONGEST_RULE);
    }

    #[test]
    fn what_is_not_an_answer_is_never_taken_for_no_findings() {
        let ask = |text: &str| answer(text.as_bytes(), NAME, &change(), |_| true, Lang::En).err();
        let deep = format!("{{\"version\":\"2.1.0\",\"runs\":{}", "[".repeat(100_000));
        for text in ["", "null x", "{", &deep[..]] {
            assert_eq!(ask(text), Some(Trouble::NotJson));
        }
        for text in [
            "{}",
            "[]",
            "null",
            r#"{"version":"2.1.0"}"#,
            r#"{"version":"2.1.0","runs":[]}"#,
            r#"{"version":"2.1.0","runs":[{}]}"#,
            r#"{"version":"3","runs":[{"results":[]}]}"#,
            r#"{"version":"2.1.0","runs":[{"results":[{}]}]}"#,
            r#"{"version":"2.1.0","runs":[{"results":[{"kind":3,"message":{"text":"x"}}]}]}"#,
            r#"{"version":"2.1.0","runs":[{"results":[{"level":"x","message":{"text":"x"}}]}]}"#,
        ] {
            assert_eq!(ask(text), Some(Trouble::NotSarif), "{text}");
        }
        let failed = r#"{"version":"2.1.0","runs":[{"results":[],"invocations":[{"executionSuccessful":false}]}]}"#;
        assert_eq!(ask(failed), Some(Trouble::Failed(String::new())));
        let told = r#"{"version":"2.1.0","runs":[{"results":[],"invocations":[{"executionSuccessful":false,
            "toolExecutionNotifications":[{"level":"error","message":{"text":"no"}}]}]}]}"#;
        let report = answer(told.as_bytes(), NAME, &change(), |_| true, Lang::En).unwrap();
        assert_eq!(report.doubts, ["no"]);
    }

    #[test]
    fn too_many_findings_are_cut_and_said() {
        let one = at("src/a b.js", json!({}))[0].clone();
        let report = read(Value::Array(vec![one; MOST + 5])).unwrap();
        assert_eq!((report.findings.len(), report.doubts.len()), (MOST, 1));
    }

    #[test]
    fn a_suppression_in_the_answer_hides_nothing() {
        let mut results = at("src/a b.js", json!({}));
        results[0]["suppressions"] = json!([{"kind": "inSource"}]);
        assert_eq!(read(results).unwrap().findings.len(), 1);
    }
}
