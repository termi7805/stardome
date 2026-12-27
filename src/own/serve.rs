use std::fs;
use std::io::{self, Read};
use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};

use super::exchange::FORMAT;
use crate::content::{Change, Content, File, RepoPath, Version};
use crate::module::Module;
use crate::texts::Problem;
use crate::{Limits, clean, findings, sarif};

const LARGEST: u64 = 64 << 20;

fn version(told: &Value, limits: &Limits) -> io::Result<Option<Arc<Version>>> {
    if told.is_null() {
        return Ok(None);
    }
    let odd = || io::Error::from(io::ErrorKind::InvalidData);
    let path = told["path"].as_str().ok_or_else(odd)?;
    let place = Path::new(told["file"].as_str().ok_or_else(odd)?);
    if !place.symlink_metadata()?.is_file() {
        return Err(odd());
    }
    let mut bytes = Vec::new();
    fs::File::open(place)?.take(limits.file + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limits.file {
        return Err(odd());
    }
    let symlink = told["link"].as_bool().ok_or_else(odd)?;
    let content = Arc::new(Content::new(bytes));
    Ok(Some(Arc::new(Version { path: RepoPath::new(path), symlink, content })))
}

fn change(input: impl Read, limits: &Limits) -> io::Result<Change> {
    let mut text = Vec::new();
    input.take(LARGEST).read_to_end(&mut text)?;
    let told: Value = serde_json::from_slice(&text)?;
    let files = told["files"].as_array().filter(|_| told["format"] == FORMAT);
    let files = files.ok_or(io::ErrorKind::InvalidData)?.iter().map(|file| {
        Ok(File::new(version(&file["before"], limits)?, version(&file["after"], limits)?))
    });
    let mut change = Change::new(files.collect::<io::Result<_>>()?);
    change.starting = told["starting"] == true;
    Ok(change)
}

pub fn serve(
    name: &str,
    modules: &[Arc<dyn Module>],
    limits: &Limits,
    input: impl Read,
) -> Result<String, Problem> {
    let module = modules.iter().find(|module| module.name() == name);
    let module = module.ok_or_else(|| Problem::UnknownModule {
        asked: name.to_string(),
        known: modules.iter().map(|module| module.name().to_string()).collect(),
    })?;
    let change = change(input, limits).map_err(|error| Problem::Request(error.to_string()))?;
    let report = module.review(&change, Instant::now() + limits.module);
    let report = report.map_err(Problem::Request)?;
    let notes = report.unreviewed.iter().map(|(path, why)| {
        json!({
            "level": "error",
            "message": {"text": clean::text(why)},
            "locations": [{"physicalLocation": {"artifactLocation": sarif::artifact(path)}}],
        })
    });
    let results = report.findings.iter().map(|finding| {
        let location = &finding.location;
        let file = change.file(location.side, &location.path);
        let version = file.and_then(|file| file.side(location.side));
        let place = version.zip(location.range.as_ref());
        let shown = place.map(|(version, range)| {
            let start = finding.shown.filter(|at| range.contains(at)).unwrap_or(range.start);
            findings::place(version, &(start..range.end))
        });
        let place = place.map(|(version, range)| findings::place(version, range));
        let old = file.and_then(|file| file.before.as_ref()).zip(finding.was);
        let rule = finding.rule.split_once('/').map_or(&finding.rule[..], |(_, rule)| rule);
        let mut told = sarif::plain(finding, rule, shown);
        if let Some(place) = place.filter(|_| finding.shown.is_some()) {
            told["locations"][0]["physicalLocation"]["contextRegion"] = sarif::region(place);
        }
        if let Some((line, column)) = old.map(|(old, at)| old.position(at)) {
            told["properties"]["was"] = json!({"startLine": line, "startColumn": column});
        }
        told
    });
    let log = json!({
        "$schema": sarif::SCHEMA,
        "version": "2.1.0",
        "runs": [{
            "tool": {"driver": {"name": name, "version": env!("CARGO_PKG_VERSION")}},
            "columnKind": "unicodeCodePoints",
            "invocations": [{
                "executionSuccessful": report.unreviewed.is_empty(),
                "toolExecutionNotifications": notes.collect::<Vec<_>>(),
            }],
            "results": results.collect::<Vec<_>>(),
        }],
    });
    Ok(format!("{log}\n"))
}
