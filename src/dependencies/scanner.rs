use std::borrow::Cow;
use std::cmp::Ordering;
use std::collections::{BTreeMap, BTreeSet};
use std::env;
use std::path::Path;
use std::process::Command;
use std::time::Instant;

use serde_json::Value;

use super::kinds::ECOSYSTEMS;
use super::toolbox::{Missing, Toolbox};
use super::versions;
use crate::content::RepoPath;
use crate::module::Severity;
use crate::programs::{self, Fault};
use crate::temporary::Temporary;

const LONGEST_ANSWER: usize = 64 << 20;
const SETTINGS: &str = "settings.toml";
const NO_DATA: &str = "could not load db for ";
const EXPECTED: [&str; 3] =
    ["extraction failed on specified lockfile", "No package sources found", "Error running "];

pub struct Staged<'a> {
    pub name: &'static str,
    pub text: Cow<'a, [u8]>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    Missing(Missing),
    Start(String),
    Slow,
    Endless,
    Strange,
}

#[derive(Debug, Default)]
pub struct Answer {
    pub files: Vec<Option<Vec<Package>>>,
    pub without_data: BTreeSet<String>,
}

#[derive(Clone, Debug)]
pub struct Package {
    pub ecosystem: String,
    pub name: String,
    pub version: String,
    pub only_development: bool,
    pub flaws: Vec<Flaw>,
}

impl Package {
    pub fn named(ecosystem: &str, name: &str, version: &str) -> Self {
        let [ecosystem, name, version] = [ecosystem, name, version].map(str::to_string);
        Self { ecosystem, name, version, only_development: false, flaws: Vec::new() }
    }
}

#[derive(Clone, Debug)]
pub struct Flaw {
    pub ids: BTreeSet<String>,
    pub shown: String,
    pub severity: Severity,
    pub score: Option<String>,
    pub malicious: bool,
    pub notice: bool,
    pub fix: Option<String>,
    pub never_ends: bool,
}

pub fn scan(toolbox: &Toolbox, staged: &[Staged], deadline: Instant) -> Result<Answer, Trouble> {
    let program = toolbox.scanner().map_err(Trouble::Missing)?;
    let data = toolbox.data_home().ok_or(Trouble::Missing(Missing::NoFolder))?;
    let paths: Vec<_> = staged
        .iter()
        .enumerate()
        .map(|(number, file)| RepoPath::new(format!("files/{number}/{}", file.name)))
        .collect();
    let settings = RepoPath::new(SETTINGS);
    let mut files: Vec<_> = paths.iter().zip(staged.iter().map(|file| &file.text[..])).collect();
    files.push((&settings, b""));
    let folder = Temporary::write(&files).map_err(|error| Trouble::Start(error.to_string()))?;
    let command = command(&program, &data, folder.folder());
    let answer = programs::run(command, LONGEST_ANSWER, deadline).map_err(|fault| match fault {
        Fault::Start(detail) => Trouble::Start(detail),
        Fault::Slow | Fault::Stopped => Trouble::Slow,
        Fault::Endless => Trouble::Endless,
    })?;
    read(answer, folder.folder(), staged.len()).ok_or(Trouble::Strange)
}

fn command(program: &Path, data: &Path, folder: &Path) -> Command {
    let mut command = Command::new(program);
    command.env_clear();
    let kept = ["SystemRoot", "SystemDrive"].iter().filter(|_| cfg!(windows));
    command.envs(kept.filter_map(|name| Some((name, env::var_os(name)?))));
    command.env("OSV_SCANNER_LOCAL_DB_CACHE_DIRECTORY", data);
    command.args(["scan", "source", "--offline", "--no-resolve", "--no-ignore", "--recursive"]);
    command.args(["--all-packages", "--all-vulns", "--format", "json", "--verbosity", "error"]);
    command.arg("--config").arg(folder.join(SETTINGS)).arg(folder.join("files"));
    command.current_dir(folder);
    command
}

pub fn read(answer: programs::Answer, folder: &Path, count: usize) -> Option<Answer> {
    let home = folder.file_name()?.to_str()?;
    let mut result = Answer { files: vec![Some(Vec::new()); count], ..Answer::default() };
    let errors = String::from_utf8_lossy(&answer.err);
    let mut told = false;
    for line in errors.lines().filter(|line| !line.trim().is_empty()) {
        told = true;
        if let Some(number) = number(line, home) {
            *result.files.get_mut(number)? = None;
        } else if let Some((_, rest)) = line.split_once(NO_DATA) {
            result.without_data.insert(rest.split_once(" ecosystem")?.0.to_string());
        } else if !EXPECTED.iter().any(|known| line.starts_with(known)) {
            return None;
        }
    }
    let clean = matches!(answer.code, Some(0 | 1)) || (told && answer.code.is_some());
    if !clean {
        return None;
    }
    if answer.code == Some(128) && answer.out.trim_ascii().is_empty() {
        return Some(result);
    }
    let told: Value = serde_json::from_slice(&answer.out).ok()?;
    for source in told["results"].as_array()? {
        let number = number(source["source"]["path"].as_str()?, home)?;
        let packages = source["packages"].as_array()?.iter().map(package);
        let packages = packages.collect::<Option<Vec<_>>>()?;
        if let Some(known) = result.files.get_mut(number)? {
            known.extend(packages);
        }
    }
    Some(result)
}

fn number(line: &str, home: &str) -> Option<usize> {
    let (_, rest) = line.split_once(home)?;
    let mut parts = rest.split(['/', '\\']).filter(|part| !part.is_empty());
    (parts.next()? == "files").then(|| parts.next()?.parse().ok())?
}

fn package(told: &Value) -> Option<Package> {
    let text = |key: &str| told["package"][key].as_str().unwrap_or_default().to_string();
    let (name, version, ecosystem) = (text("name"), text("version"), text("ecosystem"));
    let known = told["vulnerabilities"].as_array().map_or(&[][..], Vec::as_slice);
    let known: BTreeMap<_, _> =
        known.iter().filter_map(|one| Some((one["id"].as_str()?, one))).collect();
    let groups = told["groups"].as_array().map_or(&[][..], Vec::as_slice);
    let flaw = |group: &Value| flaw(group, &known, (&ecosystem, &name, &version));
    let flaws = groups.iter().map(flaw).collect::<Option<Vec<_>>>()?;
    let covered = known.keys().all(|id| flaws.iter().any(|flaw| flaw.ids.contains(*id)));
    let groups = told["dependency_groups"].as_array().map_or(&[][..], Vec::as_slice);
    let is_development = |group: &Value| matches!(group.as_str(), Some("dev" | "test"));
    let only_development = !groups.is_empty() && groups.iter().all(is_development);
    covered.then_some(Package { ecosystem, name, version, only_development, flaws })
}

fn flaw(
    group: &Value,
    known: &BTreeMap<&str, &Value>,
    package: (&str, &str, &str),
) -> Option<Flaw> {
    let list = |key: &str| {
        let list = group[key].as_array().map_or(&[][..], Vec::as_slice);
        list.iter().filter_map(|id| id.as_str().map(str::to_string)).collect::<Vec<_>>()
    };
    let own = list("ids");
    let ids: BTreeSet<_> = own.iter().cloned().chain(list("aliases")).collect();
    let malicious = ids.iter().any(|id| id.starts_with("MAL-"));
    let named = |start: &str| ids.iter().find(|id| id.starts_with(start));
    let shown = named(if malicious { "MAL-" } else { "CVE-" }).or(own.first())?.clone();
    let records: Vec<_> = own.iter().filter_map(|id| known.get(&id[..]).copied()).collect();
    let score = group["max_severity"].as_str().filter(|score| score.parse::<f32>().is_ok());
    let notice =
        !malicious && score.is_none() && !records.is_empty() && records.iter().all(is_notice);
    let severity = match score.and_then(|score| score.parse::<f32>().ok()) {
        _ if malicious => Severity::High,
        Some(7.0..) => Severity::High,
        Some(4.0..) => Severity::Medium,
        Some(_) => Severity::Low,
        None if notice => Severity::Low,
        None => records.iter().filter_map(worded).max().unwrap_or(Severity::Medium),
    };
    let endless = records.iter().any(|record| never_ends(record, package));
    let fixes = records.iter().filter_map(|record| fix(record, package));
    let fix = fixes.max_by(|one, other| versions::compare(one, other));
    Some(Flaw {
        ids,
        shown,
        severity,
        score: score.map(str::to_string),
        malicious,
        notice,
        never_ends: endless && fix.is_none(),
        fix,
    })
}

fn is_notice(record: &&Value) -> bool {
    let affected = record["affected"].as_array().map_or(&[][..], Vec::as_slice);
    let informational = |one: &Value| one["database_specific"]["informational"].is_string();
    !affected.is_empty() && affected.iter().all(informational)
}

fn worded(record: &&Value) -> Option<Severity> {
    let word = record["database_specific"]["severity"].as_str()?;
    Some(match word.to_ascii_uppercase().as_str() {
        "CRITICAL" | "HIGH" => Severity::High,
        "MODERATE" | "MEDIUM" => Severity::Medium,
        "LOW" => Severity::Low,
        _ => return None,
    })
}

fn ranges<'a>(
    record: &'a Value,
    (ecosystem, name): (&'a str, &'a str),
) -> impl Iterator<Item = &'a Value> {
    let is_it = move |one: &&Value| {
        let place = one["package"]["ecosystem"].as_str().unwrap_or_default();
        let other = one["package"]["name"].as_str().unwrap_or_default();
        place.split(':').next() == Some(ecosystem) && same_name(ecosystem, other, name)
    };
    let affected = record["affected"].as_array().into_iter().flatten().filter(is_it);
    let ranges = affected.filter_map(|one| one["ranges"].as_array()).flatten();
    ranges.filter(|range| range["type"].as_str() != Some("GIT"))
}

fn never_ends(record: &Value, (ecosystem, name, version): (&str, &str, &str)) -> bool {
    ranges(record, (ecosystem, name)).any(|range| {
        let mut inside = false;
        for event in range["events"].as_array().into_iter().flatten() {
            inside = match event["introduced"].as_str() {
                Some(from) => from == "0" || versions::compare(from, version) != Ordering::Greater,
                None => false,
            };
        }
        inside
    })
}

fn fix(record: &Value, (ecosystem, name, version): (&str, &str, &str)) -> Option<String> {
    let mut found: Vec<&str> = Vec::new();
    for range in ranges(record, (ecosystem, name)) {
        let mut inside = false;
        for event in range["events"].as_array()? {
            if let Some(from) = event["introduced"].as_str() {
                inside = versions::compare(from, version) != Ordering::Greater;
            } else if let Some(fixed) = event["fixed"].as_str() {
                if inside && versions::compare(fixed, version) == Ordering::Greater {
                    found.push(fixed);
                }
                inside = false;
            }
        }
    }
    found.into_iter().min_by(|one, other| versions::compare(one, other)).map(str::to_string)
}

pub fn same_name(ecosystem: &str, one: &str, other: &str) -> bool {
    plain(ecosystem, one) == plain(ecosystem, other)
}

pub fn plain<'a>(ecosystem: &str, name: &'a str) -> Cow<'a, str> {
    match ecosystem {
        "PyPI" => Cow::Owned(name.to_lowercase().replace(['_', '.'], "-")),
        "NuGet" | "Packagist" | "Hackage" | "SwiftURL" => Cow::Owned(name.to_lowercase()),
        _ => Cow::Borrowed(name),
    }
}

pub fn has_data(ecosystem: &str) -> bool {
    ECOSYSTEMS.contains(&ecosystem)
}
