mod fallback;
mod shapes;
mod tool;
mod worth;

use std::collections::{BTreeMap, HashSet};
use std::io::{self, BufRead, IsTerminal, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use std::time::Instant;

use serde_json::Value;

use crate::content::{Change, Side, Version};
use crate::git;
use crate::module::{Finding, Location, Module, Report, Severity};
use crate::programs::{self, Fault};
use crate::texts::Lang;
pub use tool::Toolbox;
use tool::quiet;
pub use tool::{Missing, VERSION};
pub use worth::Worth;

pub const NAME: &str = "stardome:secrets";
const MOST_FINDINGS: usize = 1000;
const NEARBY: usize = 20;
const LONGEST_OUTPUT: usize = 64 << 20;
const OPTIONS: [&str; 12] = [
    "stdin",
    "--git-diff",
    "--jsonl",
    "--validate=false",
    "--analyze=false",
    "--no-allow-signatures",
    "--exit-code=0",
    "--match-context=0C",
    "--log-level=fatal",
    "--no-banner",
    "--no-color",
    "--max-decode-depth=5",
];
const LIGHTER: [(&str, &str); 2] = [("GOMAXPROCS", "2"), ("GOGC", "400")];
const KEPT_NAMES: [&str; 3] = [".coveralls.yml", "nuget.config", "nx.json"];
const SKIPPED_KINDS: [&str; 13] = [
    "bmp", "gif", "jpg", "jpeg", "png", "svg", "tif", "tiff", "eot", "otf", "ttf", "woff", "woff2",
];
const ARCHIVES: [&[u8]; 6] = [
    b"PK\x03\x04",
    b"\x1f\x8b",
    b"BZh",
    b"\xfd7zXZ\x00",
    b"7z\xbc\xaf\x27\x1c",
    b"\x28\xb5\x2f\xfd",
];

const RULES: [&str; 2] = ["stardome:secrets/hardcoded-secret", "stardome:secrets/possible-secret"];

pub struct Secrets {
    lang: Lang,
    program: OnceLock<Result<PathBuf, Missing>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Problem {
    Slow,
    Endless,
    Failed,
    Garbled,
    TooMany,
    WideText,
}

#[derive(Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Hit {
    severity: std::cmp::Reverse<Severity>,
    lines: Option<[usize; 4]>,
    kind: String,
    sure: bool,
    decoded: bool,
    worth: Worth,
}

impl Secrets {
    pub fn new(lang: Lang) -> Self {
        Self { lang, program: OnceLock::new() }
    }

    fn settle(&self, toolbox: &Toolbox, console: &mut dyn Write, answer: Option<&mut dyn BufRead>) {
        self.program.get_or_init(|| {
            let missing = match toolbox.find() {
                Ok(program) => return Ok(program),
                Err(missing) => missing,
            };
            let Some((answer, release)) = answer.zip(toolbox.release) else { return Err(missing) };
            let Some(folder) = &toolbox.folder else { return Err(missing) };
            let question = self.lang.ask_download(&missing, release.size as u64, folder);
            let mut line = String::new();
            let asked = write!(console, "{question} ").and_then(|()| console.flush());
            let heard = asked.and_then(|()| answer.read_line(&mut line));
            let agrees =
                ["s", "si", "sí", "y", "yes"].contains(&line.trim().to_lowercase().as_str());
            if heard.is_err() || !agrees {
                return Err(missing);
            }
            let _ = writeln!(console, "{}", self.lang.downloading());
            toolbox.download()
        });
    }

    fn scan(
        &self,
        program: &Path,
        versions: &[Arc<Version>],
        deadline: Instant,
    ) -> Result<Vec<Vec<Hit>>, Problem> {
        let mut command = quiet(program);
        command.args(OPTIONS).envs(LIGHTER);
        let sent = versions.to_vec();
        let feed = move |input: &mut io::BufWriter<_>| {
            sent.iter().enumerate().try_for_each(|(index, version)| send(input, index, version))
        };
        let answer = programs::run(command, feed, LONGEST_OUTPUT, deadline);
        let answer = answer.map_err(|fault| match fault {
            Fault::Slow => Problem::Slow,
            Fault::Endless => Problem::Endless,
            Fault::Start(_) => Problem::Failed,
        })?;
        if answer.code != Some(0) {
            return Err(Problem::Failed);
        }
        read(&answer.out, versions).ok_or(Problem::Garbled)
    }

    fn finding(&self, version: &Version, hit: Hit) -> Finding {
        let rule = if hit.sure { RULES[0] } else { RULES[1] };
        let (explanation, fix) = self.lang.secret(&hit.kind, hit.sure, hit.decoded, hit.worth);
        Finding {
            rule: rule.to_string(),
            severity: hit.severity.0,
            location: Location {
                path: version.path.clone(),
                side: Side::After,
                range: hit.lines.and_then(|[line, column, last_line, last_column]| {
                    let (first, last) = (version.line_range(line)?, version.line_range(last_line)?);
                    let start = (first.start + column.saturating_sub(1)).min(first.end);
                    let end = (last.start + last_column).min(last.end);
                    Some(if start < end { start..end } else { first })
                }),
            },
            explanation,
            fix: fix.to_string(),
            shown: None,
            was: None,
            context: None,
            detail: format!("{} {}", hit.kind, hit.decoded),
        }
    }
}

impl Module for Secrets {
    fn name(&self) -> &str {
        NAME
    }

    fn rules(&self) -> &'static [&'static str] {
        &RULES
    }

    fn prefers_together(&self) -> bool {
        true
    }

    fn prepare(&self, folder: &Path, console: &mut dyn Write) {
        let toolbox = Toolbox::system(git::root(folder).unwrap_or(folder));
        let stdin = io::stdin();
        let interactive = stdin.is_terminal() && io::stderr().is_terminal();
        let mut stdin = stdin.lock();
        let answer = interactive.then_some(&mut stdin as &mut dyn BufRead);
        self.settle(&toolbox, console, answer);
    }

    fn review(&self, change: &Change, deadline: Instant) -> Result<Report, String> {
        let mut reports = self.review_together(&[change], deadline)?;
        Ok(reports.pop().unwrap_or_default())
    }

    fn review_together(
        &self,
        changes: &[&Change],
        deadline: Instant,
    ) -> Result<Vec<Report>, String> {
        let program = match self.program.get() {
            Some(Ok(program)) => program,
            Some(Err(missing)) => return Err(self.lang.tool_missing(missing)),
            None => return Err(self.lang.tool_missing(&Missing::Absent)),
        };
        let mut reports: Vec<_> = changes.iter().map(|_| Report::default()).collect();
        let (mut versions, mut owners) = (Vec::new(), Vec::new());
        for (owner, change) in changes.iter().enumerate() {
            let report = &mut reports[owner];
            for version in change.files.iter().filter_map(|file| file.after.as_ref()) {
                let bytes = version.bytes();
                if bytes.starts_with(b"\xff\xfe") || bytes.starts_with(b"\xfe\xff") {
                    let reason = self.lang.secrets_problem(Problem::WideText).to_string();
                    report.unreviewed.push((version.path.clone(), reason));
                } else if ARCHIVES.iter().any(|start| bytes.starts_with(start)) {
                    report.outside.push(version.path.clone());
                }
                if !bytes.is_empty() {
                    versions.push(version.clone());
                    owners.push(owner);
                }
            }
        }
        if versions.is_empty() {
            return Ok(reports);
        }
        let mut places = Vec::new();
        for index in 0..versions.len() {
            if let Some((rewritten, lines)) = fallback::rewritten(&versions[index]) {
                versions.push(rewritten);
                places.push((index, lines));
            }
        }
        let mut found = self
            .scan(program, &versions, deadline)
            .map_err(|problem| self.lang.secrets_problem(problem).to_string())?;
        let more = found.split_off(versions.len() - places.len());
        for ((index, lines), hits) in places.iter().zip(more) {
            add_fallbacks(&mut found[*index], lines, hits);
        }
        for ((owner, version), mut hits) in owners.into_iter().zip(&versions).zip(found) {
            let report = &mut reports[owner];
            add_unseen(&mut hits, shapes::find(version));
            hits.iter_mut().for_each(|hit| grade(hit, version));
            hits.sort();
            if hits.len() > MOST_FINDINGS {
                let reason = self.lang.secrets_problem(Problem::TooMany).to_string();
                report.unreviewed.push((version.path.clone(), reason));
                hits.truncate(MOST_FINDINGS);
            }
            report.findings.extend(hits.into_iter().map(|hit| self.finding(version, hit)));
        }
        Ok(reports)
    }
}

fn add_fallbacks(known: &mut Vec<Hit>, places: &[fallback::Lines], mut more: Vec<Hit>) {
    for hit in &mut more {
        hit.lines = hit.lines.and_then(|[line, ..]| places.get(line.checked_sub(1)?).copied());
    }
    add_unseen(known, more);
}

fn grade(hit: &mut Hit, version: &Version) {
    let guessed = hit.kind.starts_with("generic-") || shapes::NAMED.contains(&&hit.kind[..]);
    if hit.sure || hit.decoded || hit.severity.0 != Severity::Medium || !guessed {
        return;
    }
    let Some(lines) = hit.lines else { return };
    hit.worth = worth::worth(version, lines);
    hit.severity.0 = match hit.worth {
        Worth::Random => Severity::High,
        Worth::Unknown => Severity::Medium,
        Worth::Example => Severity::Low,
    };
}

fn add_unseen(known: &mut Vec<Hit>, mut more: Vec<Hit>) {
    more.sort();
    let mut told = HashSet::new();
    let mut direct: Vec<_> = known.iter().filter_map(|hit| hit.lines).collect();
    direct.sort_unstable();
    more.retain(|hit| {
        let Some([line, start, _, end]) = hit.lines else { return true };
        let near = direct.partition_point(|direct| (direct[0], direct[1]) <= (line, end));
        let seen = direct[..near]
            .iter()
            .rev()
            .take(NEARBY)
            .any(|direct| (direct[2], direct[3]) >= (line, start));
        !seen && told.insert([line, start])
    });
    known.append(&mut more);
}

fn send(output: &mut impl Write, index: usize, version: &Version) -> io::Result<()> {
    let name = neutral_name(version.path.as_bytes());
    let (path, bytes, lines) = (format!("{index}/{name}"), version.bytes(), version.line_count());
    writeln!(output, "diff --git a/{path} b/{path}\nnew file mode 100644")?;
    writeln!(output, "--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{lines} @@")?;
    for line in bytes.split_inclusive(|byte| *byte == b'\n') {
        output.write_all(b"+")?;
        output.write_all(line)?;
    }
    if !bytes.ends_with(b"\n") {
        output.write_all(b"\n\\ No newline at end of file\n")?;
    }
    Ok(())
}

fn neutral_name(path: &[u8]) -> String {
    let path = String::from_utf8_lossy(path).to_lowercase();
    let name = path.rsplit('/').next().unwrap_or_default();
    if KEPT_NAMES.contains(&name) {
        return name.to_string();
    }
    let kind = name.rsplit_once('.').map_or("", |(_, kind)| kind);
    let plain = !kind.is_empty() && kind.bytes().all(|byte| byte.is_ascii_alphanumeric());
    match plain && !SKIPPED_KINDS.contains(&kind) {
        true => format!("file.{kind}"),
        false => "file".to_string(),
    }
}

fn read(output: &[u8], versions: &[Arc<Version>]) -> Option<Vec<Vec<Hit>>> {
    let mut found: BTreeMap<usize, Vec<Hit>> = BTreeMap::new();
    let (mut count, mut closed) = (0, false);
    for line in output.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
        let record: Value = serde_json::from_slice(line).ok()?;
        if closed {
            return None;
        }
        if let Some(scan) = record.get("scan") {
            let sent: u64 = versions.iter().map(|version| version.bytes().len() as u64).sum();
            let whole = scan["state"] == "complete"
                && scan["betterleaks_version"] == VERSION
                && scan["num_findings"] == count
                && scan["bytes_scanned"] == sent;
            if !whole {
                return None;
            }
            closed = true;
            continue;
        }
        let (index, hit) = hit(record.get("finding")?)?;
        if index >= versions.len() {
            return None;
        }
        found.entry(index).or_default().push(hit);
        count += 1;
    }
    let mut take = |index| found.remove(&index).unwrap_or_default();
    closed.then(|| (0..versions.len()).map(&mut take).collect())
}

fn hit(finding: &Value) -> Option<(usize, Hit)> {
    let kind = finding["rule_id"].as_str()?;
    let known =
        |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-_.".contains(&byte);
    if kind.is_empty() || kind.len() > 80 || !kind.bytes().all(known) {
        return None;
    }
    let kind = kind.split('.').next().unwrap_or(kind).to_string();
    let place = &finding["location"];
    let index = place["path"].as_str()?.split('/').next()?.parse().ok()?;
    let number = |name: &str| place[name].as_u64().map(|number| number as usize);
    let column = |name: &str| number(name).unwrap_or(0);
    let lines = number("start_line").map(|line| {
        let last = number("end_line").unwrap_or(line);
        [line, column("start_column"), last, column("end_column")]
    });
    let sure = finding["confidence"] == "high";
    let severity = match (kind.ends_with("-id"), sure) {
        (true, _) => Severity::Low,
        (false, true) => Severity::High,
        (false, false) => Severity::Medium,
    };
    let decoded = finding.get("encodings").is_some();
    Some((
        index,
        Hit {
            severity: std::cmp::Reverse(severity),
            lines,
            kind,
            sure,
            decoded,
            worth: Worth::Unknown,
        },
    ))
}

#[cfg(test)]
mod tests;
