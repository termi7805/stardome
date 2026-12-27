use std::fs::{self, File};
use std::io::{self, Read};
use std::path::Path;

use crate::config::personal;

pub const NAMES: [&str; 3] = ["AGENTS.md", "CLAUDE.md", "GEMINI.md"];
const SHARED: &str = NAMES[0];
const HEADING: &str = "## Guidelines suggested by Stardome";
const LARGEST: u64 = 1 << 20;
const IMPORTS: [&str; 2] = ["@AGENTS.md", "@./AGENTS.md"];

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Obstacle {
    Link(String),
    NotAFile(String),
    TooLarge(String),
    NotText(String),
    Unreadable(String, String),
    Unwritten(String, String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Addition {
    pub file: &'static str,
    pub creates: bool,
    pub line: usize,
    pub adds: String,
    pub result: String,
}

fn link_to(root: &Path, file: &str) -> Option<Option<&'static str>> {
    let place = root.join(file);
    if !place.symlink_metadata().is_ok_and(|found| found.is_symlink()) {
        return None;
    }
    let real = place.canonicalize().ok();
    let other = NAMES.into_iter().filter(|other| *other != file).find(|other| {
        let other = root.join(other);
        let is_file = other.symlink_metadata().is_ok_and(|found| found.is_file());
        is_file && real.is_some() && other.canonicalize().ok() == real
    });
    Some(other)
}

pub fn read(root: &Path, file: &str) -> Result<Option<String>, Obstacle> {
    let name = file.to_string();
    let place = root.join(file);
    let failed = |error: io::Error| Obstacle::Unreadable(name.clone(), error.to_string());
    let found = match place.symlink_metadata() {
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        found => found.map_err(failed)?,
    };
    if found.is_symlink() {
        return Err(Obstacle::Link(name));
    }
    if !found.is_file() {
        return Err(Obstacle::NotAFile(name));
    }
    let mut bytes = Vec::new();
    let opened = File::open(&place).map_err(failed)?;
    opened.take(LARGEST + 1).read_to_end(&mut bytes).map_err(failed)?;
    if bytes.len() as u64 > LARGEST {
        return Err(Obstacle::TooLarge(name));
    }
    String::from_utf8(bytes).map(Some).map_err(|_| Obstacle::NotText(name))
}

fn usual(root: &Path) -> Result<Vec<&'static str>, Obstacle> {
    let mut files = Vec::new();
    for file in NAMES {
        match link_to(root, file) {
            Some(Some(_)) => continue,
            Some(None) => return Err(Obstacle::Link(file.to_string())),
            None => {}
        }
        let text = read(root, file)?;
        let is_covered = file != SHARED
            && text.as_ref().is_some_and(|text| {
                let words = text.lines().flat_map(str::split_whitespace);
                words.into_iter().any(|word| IMPORTS.contains(&word))
            });
        if !is_covered && (text.is_some() || file != "GEMINI.md") {
            files.push(file);
        }
    }
    Ok(files)
}

pub fn additions(
    root: &Path,
    asked: &[&'static str],
    text: &str,
) -> Result<Vec<Addition>, Obstacle> {
    let files = if asked.is_empty() { usual(root)? } else { asked.to_vec() };
    let mut additions = Vec::new();
    for file in files {
        let current = read(root, file)?;
        let creates = current.is_none();
        let current = current.unwrap_or_default();
        if !holds(&current, text) {
            let (at, adds) = insertion(&current, text);
            let line = current[..at].matches('\n').count() + 1;
            let result = format!("{}{adds}{}", &current[..at], &current[at..]);
            additions.push(Addition { file, creates, line, adds, result });
        }
    }
    Ok(additions)
}

fn bullet(text: &str) -> String {
    format!("- {text}")
}

fn holds(current: &str, text: &str) -> bool {
    let bullet = bullet(text);
    current.lines().any(|line| line == bullet)
}

pub fn holders(root: &Path, text: &str) -> Vec<&'static str> {
    let holds = |file: &&str| read(root, file).ok().flatten().is_some_and(|own| holds(&own, text));
    NAMES.into_iter().filter(holds).collect()
}

fn insertion(current: &str, text: &str) -> (usize, String) {
    let end = if current.contains("\r\n") { "\r\n" } else { "\n" };
    let bullet = bullet(text);
    let mut at = 0;
    let mut section = None;
    for line in current.split_inclusive('\n') {
        at += line.len();
        match section {
            None if line.trim_end() == HEADING => section = Some(at),
            Some(_) if line.starts_with("- ") => section = Some(at),
            Some(_) if line.trim().is_empty() => {}
            Some(_) => break,
            None => {}
        }
    }
    match section {
        Some(place) => {
            let last = current[..place].lines().next_back().unwrap_or_default();
            let gap = if last.trim_end() == HEADING { end } else { "" };
            let start = if current[..place].ends_with('\n') { "" } else { end };
            (place, format!("{start}{gap}{bullet}{end}"))
        }
        None => {
            let gap = match current {
                "" => String::new(),
                text if text.ends_with('\n') => end.to_string(),
                _ => end.repeat(2),
            };
            (current.len(), format!("{gap}{HEADING}{end}{end}{bullet}{end}"))
        }
    }
}

fn without(current: &str, text: &str) -> String {
    let bullet = bullet(text);
    let lines: Vec<_> = current.split_inclusive('\n').collect();
    let is_blank = |line: &&str| line.trim().is_empty();
    let kept: Vec<_> =
        lines.into_iter().filter(|line| line.trim_end_matches(['\r', '\n']) != bullet).collect();
    let Some(heading) = kept.iter().position(|line| line.trim_end() == HEADING) else {
        return kept.concat();
    };
    let next = kept[heading + 1..].iter().find(|line| !is_blank(line));
    if next.is_some_and(|line| !line.starts_with('#')) {
        return kept.concat();
    }
    let gap = kept[heading + 1..].iter().take_while(|line| is_blank(line)).count();
    let before = &kept[..heading];
    let rest = &kept[heading + 1 + gap..];
    let extra = usize::from(rest.is_empty() && before.last().is_some_and(is_blank));
    [&before[..before.len() - extra], rest].concat().concat()
}

pub fn save(root: &Path, file: &str, text: &str) -> Result<(), Obstacle> {
    let failed = |error: io::Error| Obstacle::Unwritten(file.to_string(), error.to_string());
    personal::put(root, file, text).map_err(failed)
}

pub fn remove(root: &Path, text: &str) -> Result<Vec<&'static str>, Obstacle> {
    let files = holders(root, text);
    for file in &files {
        let rest = without(&read(root, file)?.unwrap_or_default(), text);
        if rest.trim().is_empty() {
            let failed =
                |error: io::Error| Obstacle::Unwritten(file.to_string(), error.to_string());
            fs::remove_file(root.join(file)).map_err(failed)?;
        } else {
            save(root, file, &rest)?;
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn with(current: &str, text: &str) -> String {
        let (at, adds) = insertion(current, text);
        format!("{}{adds}{}", &current[..at], &current[at..])
    }

    #[test]
    fn what_is_added_can_be_taken_out_and_leaves_the_rest_as_it_was() {
        for start in ["", "# Rules\n", "# Rules\n\n- Be kind.\n", "# Rules\r\n\r\n- Be kind.\r\n"] {
            let one = with(start, "One.");
            let two = with(&one, "Two.");
            assert!(one.starts_with(start) && holds(&one, "One.") && !holds(&one, "Two."));
            assert_eq!(two.matches(HEADING).count(), 1, "{two}");
            assert_eq!(without(&two, "Two."), one);
            assert_eq!(without(&one, "One."), start);
            assert_eq!(two.contains("\r\n"), start.contains("\r\n"));
            assert_eq!(two.matches('\n').count(), two.lines().count());
        }
        assert_eq!(without(&with("# Rules", "One."), "One."), "# Rules\n");
    }

    #[test]
    fn a_section_in_the_middle_keeps_what_follows() {
        let text = format!("# A\n\n{HEADING}\n\n- One.\n\n# B\n\n- Other.\n");
        let both = format!("# A\n\n{HEADING}\n\n- One.\n- Two.\n\n# B\n\n- Other.\n");
        assert_eq!(with(&text, "Two."), both);
        assert_eq!(without(&both, "Two."), text);
        assert_eq!(without(&text, "One."), "# A\n\n# B\n\n- Other.\n");
        let noted = format!("{HEADING}\n\nWritten by hand.\n- One.\n");
        assert_eq!(without(&noted, "One."), format!("{HEADING}\n\nWritten by hand.\n"));
    }
}
