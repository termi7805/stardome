use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fmt::Write;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use std::{io, path::Path};

use toml::Spanned;
use toml::de::{DeTable, DeValue};
use toml_datetime::{Date, Datetime};

use crate::clean;
use crate::config::{self, Edited, How, Mistake, Source, Written, Wrong, renamed};
use crate::content::{Change, Content, RepoPath, Side, Version};
use crate::findings::{self, Notice, Origin};
use crate::git::Repo;
use crate::module::{Finding, Location, Severity};
use crate::secrets;
use crate::texts::{Lang, Problem};

pub const FILE: &str = "stardome-dismissals.toml";
pub const LARGEST: u64 = 256 << 10;
pub const NAME: &str = "dismissals";
pub const RULES: [&str; 3] = ["dismissals/added", "dismissals/invalid", "dismissals/changed"];
pub const SHORTEST_ID: usize = 8;
pub const LONGEST_REASON: usize = 500;

const VERSION: &str = "1";
const FINGERPRINT: usize = 32;
const MOST_MISTAKES: usize = 20;
const HEADER: &str = "\
# Stardome findings that a person has dismissed, each with its reason.
# They count once they are in the base branch: a change cannot dismiss its own findings.
# Written by \"stardome ignore\", which keeps the order and drops any other comment.
# If two branches add entries in the same place, keep them all.
";

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    pub rule: String,
    pub severity: Severity,
    pub reason: String,
    pub expires: Option<Date>,
    finding: String,
    content: String,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Applied,
    Expired,
    Pending,
}

#[derive(Clone, Debug)]
pub struct Dismissal {
    pub state: State,
    pub reason: String,
    pub expires: Option<Date>,
    pub was_in: Option<String>,
}

pub struct Dismissals {
    pub source: Source,
    pub found: bool,
    pub mistakes: Vec<Mistake>,
    pub other_in_folder: bool,
    pub pending: Vec<Entry>,
    pub elsewhere: BTreeSet<RepoPath>,
    entries: Vec<Entry>,
    gone: BTreeSet<RepoPath>,
    used: BTreeSet<usize>,
    today: Date,
}

pub struct Fact {
    pub how: How,
    pub added: Vec<Entry>,
    pub mistakes: Vec<Mistake>,
}

impl Dismissal {
    pub fn is_applied(&self) -> bool {
        self.state == State::Applied
    }
}

impl Entry {
    pub fn new(notice: &Notice, reason: &str, expires: Option<Date>) -> Result<Self, Problem> {
        let Finding { rule, severity, location, .. } = &notice.finding;
        if config::is_own(rule) || notice.seal.is_empty() {
            return Err(Problem::NotDismissable(rule.clone()));
        }
        let path = String::from_utf8(location.path.as_bytes().to_vec());
        Ok(Self {
            path: path.map_err(|_| Problem::OddName(location.path.shown()))?,
            rule: rule.clone(),
            severity: *severity,
            reason: reason.to_string(),
            expires,
            finding: notice.seal.clone(),
            content: notice.content.clone(),
        })
    }

    pub fn module(&self) -> &str {
        config::owner(&self.rule)
    }

    pub fn finding(&self) -> &str {
        &self.finding
    }

    pub fn is_over(&self) -> bool {
        self.has_expired(today())
    }

    fn key(&self) -> (&str, &str, &str) {
        (&self.path, &self.rule, &self.finding)
    }

    fn is_within(&self, other: &Self) -> bool {
        let sooner = match (self.expires, other.expires) {
            (_, None) => true,
            (None, Some(_)) => false,
            (Some(mine), Some(limit)) => mine <= limit,
        };
        self.key() == other.key()
            && self.content == other.content
            && self.reason == other.reason
            && self.severity <= other.severity
            && sooner
    }

    fn is_about(&self, notice: &Notice) -> bool {
        self.finding == notice.seal
            && self.rule == notice.finding.rule
            && self.severity >= notice.finding.severity
    }

    fn is_at(&self, notice: &Notice) -> bool {
        self.path.as_bytes() == notice.finding.location.path.as_bytes()
    }

    fn has_expired(&self, today: Date) -> bool {
        self.expires.is_some_and(|last| last < today)
    }
}

impl Dismissals {
    pub fn new(accepted: Written, proposed: Result<Option<Vec<u8>>, Wrong>, repo: &Repo) -> Self {
        let Written { source, text, other_in_folder, .. } = accepted;
        let found = !matches!(text, Ok(None));
        let entries = match (&source, text) {
            (Source::Folder, _) | (_, Ok(None)) => Ok(Vec::new()),
            (_, Ok(Some(text))) => read(&text),
            (_, Err(what)) => Err(vec![Mistake { line: None, what }]),
        };
        let (entries, mistakes) = match entries {
            Ok(entries) => (entries, Vec::new()),
            Err(mistakes) => (Vec::new(), mistakes),
        };
        let pending = proposed.ok().flatten().and_then(|text| read(&text).ok());
        let pending = without(pending.unwrap_or_default(), &entries);
        let is_gone = |path: &RepoPath| {
            let place = path.inside().map(|path| repo.root.join(path).symlink_metadata());
            place.is_some_and(|place| {
                let error = place.err().map(|error| error.kind());
                matches!(error, Some(io::ErrorKind::NotFound | io::ErrorKind::NotADirectory))
            })
        };
        let paths = entries.iter().map(|entry| RepoPath::new(entry.path.as_str()));
        let gone: BTreeSet<_> = paths.filter(is_gone).collect();
        let elsewhere = repo.ignores(&gone).unwrap_or_default();
        let (used, today) = (BTreeSet::new(), today());
        Self {
            source,
            found,
            mistakes,
            other_in_folder,
            pending,
            elsewhere,
            entries,
            gone,
            used,
            today,
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn apply(&mut self, notices: &mut [Notice]) {
        let index = |entries: &[Entry]| {
            let mut places: HashMap<String, Vec<usize>> = HashMap::new();
            for (at, entry) in entries.iter().enumerate() {
                places.entry(entry.finding.clone()).or_default().push(at);
            }
            places
        };
        let (accepted, proposed) = (index(&self.entries), index(&self.pending));
        let mut moved: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
        for (number, notice) in notices.iter_mut().enumerate() {
            let candidates = accepted.get(&notice.seal).into_iter().flatten().copied();
            let about: Vec<_> =
                candidates.filter(|at| self.entries[*at].is_about(notice)).collect();
            if let Some(at) = about.iter().find(|at| self.entries[**at].is_at(notice)) {
                self.settle(*at, notice);
            } else {
                let same_file = about.into_iter().filter(|at| {
                    let entry = &self.entries[*at];
                    let path = RepoPath::new(entry.path.as_str());
                    self.gone.contains(&path) && entry.content == notice.content
                });
                same_file.for_each(|at| moved.entry(at).or_default().push(number));
            }
            let mut waiting = proposed.get(&notice.seal).into_iter().flatten();
            let waiting = waiting.find(|at| {
                let entry = &self.pending[**at];
                entry.is_about(notice) && entry.is_at(notice)
            });
            if let Some(at) = waiting.filter(|_| !notice.is_dismissed()) {
                notice.dismissal = Some(self.pending[*at].dismissal(State::Pending, None));
            }
        }
        for (at, places) in moved {
            if let [only] = places[..]
                && notices[only].dismissal.is_none()
            {
                self.settle(at, &mut notices[only]);
            }
        }
    }

    fn settle(&mut self, at: usize, notice: &mut Notice) {
        let entry = &self.entries[at];
        let state = if entry.has_expired(self.today) { State::Expired } else { State::Applied };
        let was_in = (!entry.is_at(notice)).then(|| entry.path.clone());
        notice.dismissal = Some(entry.dismissal(state, was_in));
        self.used.insert(at);
    }

    pub fn leftovers(&self, was_judged: impl Fn(&Entry) -> bool) -> (Vec<Entry>, Vec<Entry>) {
        let expired = self.entries.iter().filter(|entry| entry.has_expired(self.today));
        let unmatched = self.entries.iter().enumerate().filter(|(at, entry)| {
            let here = !self.elsewhere.contains(&RepoPath::new(entry.path.as_str()));
            !self.used.contains(at) && !entry.has_expired(self.today) && here && was_judged(entry)
        });
        (expired.cloned().collect(), unmatched.map(|(_, entry)| entry.clone()).collect())
    }
}

impl Entry {
    fn dismissal(&self, state: State, was_in: Option<String>) -> Dismissal {
        Dismissal { state, reason: self.reason.clone(), expires: self.expires, was_in }
    }
}

fn without(entries: Vec<Entry>, accepted: &[Entry]) -> Vec<Entry> {
    let known: HashMap<_, _> = accepted.iter().map(|entry| (entry.key(), entry)).collect();
    let is_new = |entry: &Entry| !known.get(&entry.key()).is_some_and(|old| entry.is_within(old));
    entries.into_iter().filter(is_new).collect()
}

pub fn review(change: &Change, dismissals: &Dismissals, lang: Lang) -> Option<Finding> {
    let path = RepoPath::new(FILE);
    let Edited { how, side, file, before, after } = config::edited(change, &path)?;
    let read_version = |version: &Arc<Version>| match version.symlink {
        true => Err(vec![Mistake { line: None, what: Wrong::Link }]),
        false => read(version.bytes()),
    };
    let old = before.and_then(|version| read_version(version).ok()).unwrap_or_default();
    let (entries, mistakes) = match after.map(read_version) {
        Some(Ok(entries)) => (entries, Vec::new()),
        Some(Err(mistakes)) => (Vec::new(), mistakes),
        None => (Vec::new(), Vec::new()),
    };
    if after.is_some() && mistakes.is_empty() && entries == dismissals.entries {
        return None;
    }
    let added = without(without(entries, &dismissals.entries), &old);
    let (rule, severity) = match (&mistakes[..], &added[..]) {
        ([], []) => (RULES[2], Severity::Low),
        ([], _) => (RULES[0], Severity::High),
        _ => (RULES[1], Severity::High),
    };
    let range = after.and_then(|version| {
        let line = match (mistakes.first(), added.first()) {
            (Some(mistake), _) => mistake.line,
            (_, Some(entry)) => version
                .lines()
                .find(|(_, line)| line.ends_with(quoted(&entry.finding).as_bytes()))
                .map(|(number, _)| number),
            _ => file.and_then(|file| {
                file.hunks.iter().map(|hunk| hunk.added.start).find(|line| *line > 0)
            }),
        };
        line.and_then(|line| version.line_range(line))
    });
    let (explanation, fix) = lang.dismissals_changed(&Fact { how, added, mistakes });
    let (rule, fix) = (rule.to_string(), fix.to_string());
    let location = Location { path, side, range };
    let (context, detail) = (None, String::new());
    Some(Finding {
        rule,
        severity,
        location,
        explanation,
        fix,
        shown: None,
        was: None,
        same: None,
        context,
        detail,
    })
}

pub fn read(bytes: &[u8]) -> Result<Vec<Entry>, Vec<Mistake>> {
    let text = config::text(bytes, LARGEST)?;
    let table = config::table(text)?;
    let mut reader = Reader { text, wrong: Vec::new() };
    let entries = reader.entries(table.get_ref());
    if reader.wrong.is_empty() {
        return Ok(entries);
    }
    reader.wrong.sort_by_key(|(at, _)| *at);
    let mistakes = reader.wrong.into_iter().take(MOST_MISTAKES);
    let line = |at| Some(config::line_at(text.as_bytes(), at));
    Err(mistakes.map(|(at, what)| Mistake { line: line(at), what }).collect())
}

struct Reader<'a> {
    text: &'a str,
    wrong: Vec<(usize, Wrong)>,
}

impl Reader<'_> {
    fn entries(&mut self, table: &DeTable) -> Vec<Entry> {
        let mut entries = Vec::new();
        let mut version = false;
        for (key, value) in table {
            let at = key.span().start;
            match (&key.get_ref()[..], value.get_ref()) {
                ("version", _) => {
                    version = true;
                    let written = self.text.get(value.span()).unwrap_or_default();
                    if written != VERSION {
                        self.wrong.push((at, Wrong::Version(written.to_string())));
                    }
                }
                (NAME, DeValue::Array(items)) => {
                    let known = &mut BTreeSet::new();
                    entries = items.iter().filter_map(|item| self.entry(item, known)).collect();
                }
                (NAME, _) => self.wrong.push((at, Wrong::Kind(NAME.to_string()))),
                (key, _) => self.wrong.push((at, Wrong::Key(key.to_string()))),
            }
        }
        if !version {
            self.wrong.push((0, Wrong::Missing("version")));
        }
        entries
    }

    fn entry(
        &mut self,
        value: &Spanned<DeValue>,
        known: &mut BTreeSet<[String; 3]>,
    ) -> Option<Entry> {
        let DeValue::Table(table) = value.get_ref() else {
            self.wrong.push((value.span().start, Wrong::Kind(NAME.to_string())));
            return None;
        };
        let mistakes = self.wrong.len();
        let start = table.iter().map(|(key, _)| key.span().start).min();
        let start = start.unwrap_or(value.span().start);
        let mut texts: BTreeMap<String, String> = BTreeMap::new();
        let mut expires = None;
        for (key, value) in table {
            let (key, at) = (&key.get_ref()[..], key.span().start);
            let written = self.text.get(value.span()).unwrap_or_default().to_string();
            match (key, value.get_ref()) {
                (
                    "expires",
                    DeValue::Datetime(Datetime { date: Some(date), time: None, offset: None }),
                ) => expires = Some(*date),
                ("expires", _) => self.wrong.push((at, Wrong::Date(written))),
                (
                    "file" | "rule" | "severity" | "reason" | "finding" | "content",
                    DeValue::String(text),
                ) => {
                    if let Some(what) = wrong_text(key, text) {
                        self.wrong.push((at, what));
                    }
                    texts.insert(key.to_string(), text.to_string());
                }
                ("file" | "rule" | "severity" | "reason" | "finding" | "content", _) => {
                    self.wrong.push((at, Wrong::Kind(key.to_string())));
                }
                (key, _) => self.wrong.push((at, Wrong::Key(key.to_string()))),
            }
        }
        if self.wrong.len() > mistakes {
            return None;
        }
        let mut take = |key: &'static str| {
            let text = texts.remove(key);
            if text.is_none() {
                self.wrong.push((start, Wrong::Missing(key)));
            }
            text
        };
        let entry = Entry {
            path: take("file")?,
            rule: take("rule")?,
            severity: severity(&take("severity")?)?,
            reason: take("reason")?,
            expires,
            finding: take("finding")?,
            content: take("content")?,
        };
        let (path, rule, finding) = entry.key();
        if !known.insert([path, rule, finding].map(str::to_string)) {
            self.wrong.push((start, Wrong::Repeated));
        }
        Some(entry)
    }
}

fn wrong_text(key: &str, text: &str) -> Option<Wrong> {
    match key {
        "file" if text.is_empty() => Some(Wrong::Missing("file")),
        "reason" if text.trim().is_empty() => Some(Wrong::Missing("reason")),
        "severity" if severity(text).is_none() => Some(Wrong::Severity(text.to_string())),
        "rule" if config::is_own(text) => Some(Wrong::AlwaysOn),
        "rule" if !text.contains('/') || renamed::name(text).is_some() => {
            Some(Wrong::Rule(text.to_string()))
        }
        "finding" | "content" => {
            let hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
            let whole = text.len() == FINGERPRINT && text.bytes().all(hex);
            (!whole).then(|| Wrong::Fingerprint(key.to_string()))
        }
        _ => None,
    }
}

pub fn severity(name: &str) -> Option<Severity> {
    [Severity::Low, Severity::Medium, Severity::High].into_iter().find(|one| level(*one) == name)
}

pub fn level(severity: Severity) -> &'static str {
    match severity {
        Severity::Low => "low",
        Severity::Medium => "medium",
        Severity::High => "high",
    }
}

pub fn id(text: &str) -> Result<String, Problem> {
    let id = text.to_ascii_lowercase();
    let whole = id.bytes().all(|byte| byte.is_ascii_hexdigit());
    match whole && (SHORTEST_ID..=FINGERPRINT).contains(&id.len()) {
        true => Ok(id),
        false => Err(Problem::WrongId(text.to_string())),
    }
}

pub fn reason(text: &str) -> Result<String, Problem> {
    let reason = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match reason.chars().count() {
        0 => Err(Problem::NoReason),
        1..=LONGEST_REASON => Ok(reason),
        _ => Err(Problem::LongReason),
    }
}

pub fn date(text: &str) -> Result<Date, Problem> {
    let written = text.parse::<Datetime>().ok();
    let Some(Datetime { date: Some(date), time: None, offset: None }) = written else {
        return Err(Problem::WrongDate(text.to_string()));
    };
    if date < today() { Err(Problem::PastDate(date)) } else { Ok(date) }
}

pub fn today() -> Date {
    let last = Date { year: u16::MAX, month: 12, day: 31 };
    let elapsed = SystemTime::now().duration_since(UNIX_EPOCH);
    elapsed.map_or(last, |elapsed| day(elapsed.as_secs() / 86400))
}

pub fn day(since_epoch: u64) -> Date {
    let days = since_epoch + 719_468;
    let (era, rest) = (days / 146_097, days % 146_097);
    let year = (rest - rest / 1460 + rest / 36_524 - rest / 146_096) / 365;
    let in_year = rest - (365 * year + year / 4 - year / 100);
    let shifted = (5 * in_year + 2) / 153;
    let month = if shifted < 10 { shifted + 3 } else { shifted - 9 };
    let year = year + era * 400 + u64::from(month <= 2);
    let day = in_year - (153 * shifted + 2) / 5 + 1;
    Date { year: u16::try_from(year).unwrap_or(u16::MAX), month: month as u8, day: day as u8 }
}

pub fn check_secrecy(
    repo: &Repo,
    notice: &Notice,
    reason: &str,
    limit: u64,
) -> Result<(), Problem> {
    let Finding { location: Location { path, side, .. }, explanation, detail, .. } =
        &notice.finding;
    if matches!(notice.origin, Origin::NowIgnored | Origin::Ignored) {
        let masked = explanation.contains('…') || detail.contains('…');
        return if masked { Err(Problem::MayHoldAKey) } else { Ok(()) };
    }
    if *side == Side::Before {
        return Ok(());
    }
    let missing = || Problem::NotCommitted(path.shown());
    let head = repo.commit("HEAD".as_ref())?.ok_or_else(missing)?;
    let name = str::from_utf8(path.as_bytes()).map_err(|_| missing())?;
    let id = repo.entry(&head, name)?.ok_or_else(missing)?.id;
    let sizes = repo.sizes(&BTreeSet::from([id.clone()]))?;
    if sizes.get(&id).is_none_or(|size| *size > limit) {
        return Err(missing());
    }
    let bytes = repo.blobs(std::slice::from_ref(&id))?.remove(&id).ok_or_else(missing)?;
    let content = Arc::new(Content::new(bytes));
    let version = Version { path: path.clone(), symlink: false, content };
    if findings::content(&version) != notice.content {
        return Err(missing());
    }
    let is_told = notice.module == secrets::NAME
        && told_piece(&version, notice).is_some_and(|piece| reason.contains(&piece));
    if is_told { Err(Problem::KeyInReason) } else { Ok(()) }
}

fn told_piece(version: &Version, notice: &Notice) -> Option<String> {
    let place = notice.place?;
    let line = version.line_range(place.start.0)?;
    let line = String::from_utf8_lossy(&version.bytes()[line]);
    let end = if place.start.0 == place.end.0 { place.end.1 } else { usize::MAX };
    let length = end.saturating_sub(place.start.1);
    let told: String = line.chars().skip(place.start.1 - 1).take(length).collect();
    let mut pieces = told.split(|c: char| c.is_whitespace() || "\"'`=:,;".contains(c));
    pieces.rfind(|piece| piece.chars().count() >= 3).map(str::to_string)
}

pub fn current(text: Result<Option<Vec<u8>>, Wrong>) -> Result<Vec<Entry>, Vec<Mistake>> {
    let text = text.map_err(|what| vec![Mistake { line: None, what }])?;
    text.map_or(Ok(Vec::new()), |text| read(&text))
}

pub fn add(root: &Path, text: Result<Option<Vec<u8>>, Wrong>, entry: Entry) -> Result<(), Problem> {
    let mut entries = current(text).map_err(Problem::Dismissals)?;
    entries.retain(|old| old.key() != entry.key());
    entries.push(entry);
    save(root, entries)
}

pub fn remove(
    root: &Path,
    text: Result<Option<Vec<u8>>, Wrong>,
    finding: &str,
    file: Option<&str>,
) -> Result<Entry, Problem> {
    let mut entries = current(text).map_err(Problem::Dismissals)?;
    let asked = |entry: &Entry| {
        entry.finding.starts_with(finding) && file.is_none_or(|file| entry.path == file)
    };
    let mut found = entries.extract_if(.., |entry| asked(entry)).collect::<Vec<_>>();
    if found.len() > 1 {
        let shown = |entry: &Entry| {
            format!("{}  {}  {}", entry.finding, clean::text(&entry.path), entry.rule)
        };
        return Err(Problem::SeveralFindings(found.iter().map(shown).collect()));
    }
    let removed = found.pop().ok_or_else(|| Problem::NoDismissal(finding.to_string()))?;
    save(root, entries)?;
    Ok(removed)
}

fn save(root: &Path, mut entries: Vec<Entry>) -> Result<(), Problem> {
    entries.sort_by(|one, other| one.key().cmp(&other.key()));
    let text = write(&entries);
    if text.len() as u64 > LARGEST {
        return Err(Problem::TooManyDismissals);
    }
    config::personal::put(root, FILE, &text).map_err(|error| Problem::NotSaved(error.to_string()))
}

fn write(entries: &[Entry]) -> String {
    let mut text = format!("{HEADER}version = {VERSION}\n");
    for entry in entries {
        let _ = write!(
            text,
            "\n[[{NAME}]]\nfile = {}\nrule = {}\nseverity = {}\nreason = {}\n",
            quoted(&entry.path),
            quoted(&entry.rule),
            quoted(level(entry.severity)),
            quoted(&entry.reason),
        );
        if let Some(date) = entry.expires {
            let _ = writeln!(text, "expires = {date}");
        }
        let (finding, content) = (quoted(&entry.finding), quoted(&entry.content));
        let _ = writeln!(text, "finding = {finding}\ncontent = {content}");
    }
    text
}

fn quoted(text: &str) -> String {
    let mut quoted = String::from("\"");
    for character in text.chars() {
        match character {
            '"' | '\\' => quoted.extend(['\\', character]),
            character if clean::deceives(character) => {
                let _ = write!(quoted, "\\U{:08X}", character as u32);
            }
            character => quoted.push(character),
        }
    }
    quoted + "\""
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(path: &str, finding: char) -> Entry {
        Entry {
            path: path.to_string(),
            rule: "stardome:traps/swallowed-error".to_string(),
            severity: Severity::Medium,
            reason: "It is an \"example\" \\ ñ\u{202e}".to_string(),
            expires: Some(Date { year: 2030, month: 2, day: 28 }),
            finding: finding.to_string().repeat(FINGERPRINT),
            content: "c".repeat(FINGERPRINT),
        }
    }

    #[test]
    fn what_is_written_is_read_back() {
        let odd = Entry { expires: None, ..entry("ra\"ro\\\n\u{200b}ñ.js", 'a') };
        let entries = [odd, entry("src/a.js", 'b')];
        let text = write(&entries);
        assert_eq!(read(text.as_bytes()).unwrap(), entries, "{text}");
        assert!(!text.contains(['\u{202e}', '\u{200b}']), "{text}");
        assert_eq!(read(write(&[]).as_bytes()), Ok(Vec::new()));
    }

    #[test]
    fn every_mistake_has_its_line() {
        const OLD: &str = "trampas/error-ignorado";
        let good = write(&[entry("a", 'a')]);
        let finding = "a".repeat(FINGERPRINT);
        let cases = [
            ("version = 1\n", "", 1, Wrong::Missing("version")),
            ("version = 1", "version = 2", 5, Wrong::Version("2".into())),
            ("version = 1", "version = 1\nx = 1", 6, Wrong::Key("x".into())),
            ("rule = ", "rules = ", 9, Wrong::Key("rules".into())),
            ("file = \"a\"", "file = 1", 8, Wrong::Kind("file".into())),
            ("file = \"a\"", "file = \"\"", 8, Wrong::Missing("file")),
            ("\"medium\"", "\"mild\"", 10, Wrong::Severity("mild".into())),
            ("2030-02-28", "\"2030-02-28\"", 12, Wrong::Date("\"2030-02-28\"".into())),
            ("2030-02-28", "2030-02-28T00:00:00Z", 12, Wrong::Date("2030-02-28T00:00:00Z".into())),
            (&finding, "abc", 13, Wrong::Fingerprint("finding".into())),
            ("stardome:traps/swallowed-error", "traps", 9, Wrong::Rule("traps".into())),
            ("stardome:traps/swallowed-error", "dismissals/added", 9, Wrong::AlwaysOn),
            ("stardome:traps/swallowed-error", "configuracion/rebajada", 9, Wrong::AlwaysOn),
            ("stardome:traps/swallowed-error", OLD, 9, Wrong::Rule(OLD.into())),
            ("stardome:", "", 9, Wrong::Rule("traps/swallowed-error".into())),
            ("[[dismissals]]", "<<<<<<< HEAD\n[[dismissals]]", 7, Wrong::Conflict),
        ];
        for (from, to, line, what) in cases {
            let text = good.replacen(from, to, 1);
            assert_eq!(
                read(text.as_bytes()),
                Err(vec![Mistake { line: Some(line), what }]),
                "{text}"
            );
        }
        let twice = good.clone() + &good[good.find("\n[[").unwrap()..];
        assert_eq!(read(twice.as_bytes()).unwrap_err()[0].what, Wrong::Repeated);
        let without_reason = good.lines().filter(|line| !line.starts_with("reason"));
        let text = without_reason.collect::<Vec<_>>().join("\n");
        assert_eq!(read(text.as_bytes()).unwrap_err()[0].what, Wrong::Missing("reason"));
        assert_eq!(read("x = 1\n".repeat(3).as_bytes()).unwrap_err().len(), 1);
    }

    #[test]
    fn only_an_entry_that_allows_the_same_or_less_is_already_accepted() {
        let old = entry("a", 'a');
        let later = Some(Date { year: 2030, month: 3, day: 1 });
        let sooner = Some(Date { year: 2030, month: 2, day: 27 });
        let cases = [
            (old.clone(), true),
            (Entry { expires: sooner, ..old.clone() }, true),
            (Entry { severity: Severity::Low, ..old.clone() }, true),
            (Entry { expires: later, ..old.clone() }, false),
            (Entry { expires: None, ..old.clone() }, false),
            (Entry { severity: Severity::High, ..old.clone() }, false),
            (Entry { reason: "Other".into(), ..old.clone() }, false),
            (Entry { path: "b".into(), ..old.clone() }, false),
            (Entry { rule: "x/y".into(), ..old.clone() }, false),
            (Entry { content: "d".repeat(FINGERPRINT), ..old.clone() }, false),
            (entry("a", 'b'), false),
        ];
        for (new, expected) in cases {
            assert_eq!(new.is_within(&old), expected, "{new:?}");
        }
    }

    #[test]
    fn days_become_dates() {
        let cases = [
            (0, (1970, 1, 1)),
            (59, (1970, 3, 1)),
            (11_016, (2000, 2, 29)),
            (11_017, (2000, 3, 1)),
            (20_088, (2024, 12, 31)),
            (20_089, (2025, 1, 1)),
            (47_541, (2100, 3, 1)),
        ];
        for (days, (year, month, day)) in cases {
            assert_eq!(super::day(days), Date { year, month, day });
        }
    }

    #[test]
    fn an_entry_counts_until_the_end_of_its_day() {
        let one = entry("a", 'a');
        let on = |day| one.has_expired(Date { year: 2030, month: 2, day });
        assert!(!on(27) && !on(28) && one.has_expired(Date { year: 2030, month: 3, day: 1 }));
    }
}
