pub mod edit;
mod exchange;
mod fetch;
#[cfg(unix)]
mod gate;
#[cfg(not(unix))]
#[path = "nowhere.rs"]
mod gate;
#[cfg(unix)]
mod relay;
mod sandbox;
mod serve;
#[cfg_attr(not(unix), allow(dead_code))]
mod sites;
mod store;
mod texts;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Instant;
use std::{fs, io};

use serde_json::{Value, json};

use crate::config::own::{Network, Own, Source, is_commit, is_origin, name_of};
use crate::config::pattern::Pattern;
use crate::config::{self, Applied, Layer};
use crate::content::{Change, RepoPath};
use crate::dependencies::toolbox;
use crate::git::Repo;
use crate::module::{Module, Refusal, Report};
use crate::scope::{self, Obstacle};
use crate::texts::{Lang, Problem};
use crate::{Limits, clean, history, manage};
pub use exchange::FORMAT;
pub use fetch::Trouble as FetchTrouble;
#[cfg(not(unix))]
pub use gate::relay;
#[cfg(unix)]
pub use relay::relay;
use sandbox::{Lack, Program};
pub use serve::serve;
use sites::Refused;
pub use sites::{Internet, Outside};
pub use store::digest;
use store::{Approval, Store};

const CODE: usize = 16;
const MOST_SHOWN: usize = 512 << 10;
const SHOWN: [&str; 9] =
    ["name", "state", "command", "files", "from", "commit", "in", "network", "sites"];

type Modules<'a> = &'a [Arc<dyn Module>];

pub enum Hold {
    NoPlace,
    Lack(Lack),
    Pieces(Obstacle),
    NotThere(String),
    NoProgram(String),
    Fetch(FetchTrouble),
    New,
    Changed(Moved),
}

pub struct Moved {
    pub files: Vec<String>,
    pub parts: Option<Vec<String>>,
    day: u64,
}

pub struct Ready {
    own: Own,
    program: Option<Program>,
    command: Vec<String>,
    pieces: Vec<(RepoPath, Vec<u8>)>,
    left_out: Vec<RepoPath>,
    digest: String,
    sums: BTreeMap<String, String>,
    parts: BTreeMap<String, String>,
}

pub struct Offer<'a> {
    pub ready: &'a Ready,
    pub is_in_base: bool,
    pub has_base: bool,
    pub url: Option<String>,
    pub changed: Option<Moved>,
    pub code: &'a str,
}

struct Runner {
    own: Own,
    state: Result<Ready, Hold>,
    is_from_today: bool,
    only_changes: bool,
    way: Way,
    lang: Lang,
}

#[derive(Clone)]
pub struct Way {
    pub program: Option<PathBuf>,
    pub outside: Arc<dyn Outside>,
}

impl Hold {
    fn waits(&self) -> bool {
        matches!(self, Self::New | Self::Changed(_))
    }

    fn word(&self) -> &'static str {
        match self {
            Self::New => "pending",
            Self::Changed(_) => "changed",
            Self::Fetch(FetchTrouble::Missing) => "missing",
            _ => "unusable",
        }
    }
}

fn open(repo: &Repo, limits: &Limits) -> Result<Option<Store>, Problem> {
    let home = history::home(repo)?;
    Ok(Store::new(limits.own.as_deref(), &home, [&repo.root, &home]))
}

fn plain(word: &str) -> &str {
    word.strip_prefix("./").unwrap_or(word)
}

fn get_ready(
    own: &Own,
    repo: &Repo,
    limits: &Limits,
    tip: Option<&str>,
    store: &Store,
) -> Result<Ready, Hold> {
    if let Some(lack) = sandbox::lack(own.network == Network::Open) {
        return Err(Hold::Lack(lack));
    }
    let (words, pieces, left_out) = match &own.source {
        Source::Git { commit, .. } => {
            let found = fetch::load(&store.fetched(), commit).map_err(Hold::Fetch)?;
            (found.command, found.pieces, found.left_out)
        }
        Source::Project { command, files } => {
            let named = command.iter().filter(|word| !word.contains('*'));
            let named: Vec<_> = named.filter_map(|word| Pattern::new(plain(word))).collect();
            let wants = |path: &RepoPath| {
                let mut all = named.iter().chain(files.iter().map(|(_, place)| place));
                all.any(|place| place.covers(path))
            };
            let most = (fetch::MOST_FILES, fetch::LARGEST);
            let pieces = scope::pieces(repo, limits, tip, most, wants).map_err(Hold::Pieces)?;
            let is_there = |place: &Pattern| pieces.iter().any(|(path, _)| place.covers(path));
            if let Some((text, _)) = files.iter().find(|(_, place)| !is_there(place)) {
                return Err(Hold::NotThere(text.clone()));
            }
            (command.clone(), pieces, Vec::new())
        }
    };
    let first = words[0].clone();
    let is_piece = first.contains('/') && !first.starts_with('/');
    let (path, program) = if is_piece {
        let name = plain(&first);
        if !pieces.iter().any(|(path, _)| path.as_bytes() == name.as_bytes()) {
            return Err(Hold::NotThere(first));
        }
        (format!("{}/{name}", sandbox::HOME), None)
    } else {
        let program = sandbox::program(&first).ok_or(Hold::NoProgram(first))?;
        (program.path.clone(), Some(program))
    };
    let command: Vec<_> = [path].into_iter().chain(words.into_iter().skip(1)).collect();
    let sum = |bytes: &[u8]| store::digest([bytes]);
    let content = match &program {
        Some(program) if !program.is_of_the_system => {
            let failed = |_| Hold::NoProgram(program.path.clone());
            sum(&fs::read(&program.real).map_err(failed)?)
        }
        _ => String::new(),
    };
    let real = program.as_ref().map(|program| program.real.display().to_string());
    let sums: BTreeMap<_, _> =
        pieces.iter().map(|(path, bytes)| (path.shown(), sum(bytes))).collect();
    let (from, commit) = match &own.source {
        Source::Git { from, commit } => (&from[..], &commit[..]),
        Source::Project { .. } => ("", ""),
    };
    let (format, count) = (format!("{FORMAT} with in"), command.len().to_string());
    let real = real.unwrap_or_default();
    let network = match &own.network {
        Network::None => String::new(),
        Network::Sites(sites) => format!("only {}", sites.join(" ")),
        Network::Open => "network".to_string(),
    };
    let mut places: Vec<_> = own.places.iter().map(|(text, _)| &text[..]).collect();
    places.sort_unstable();
    places.dedup();
    let covered = places.len().to_string();
    let mut kinds = BTreeMap::new();
    let mut note = |kind: &str, texts: &[&str]| {
        let sum = store::digest(texts.iter().map(|text| text.as_bytes()));
        kinds.insert(kind.to_string(), sum);
    };
    let words: Vec<_> = command.iter().map(String::as_str).collect();
    note("source", &[from, commit]);
    note("command", &words);
    note("program", &[&real, &content]);
    note("network", &[&network]);
    note("in", &places);
    let head = [&format[..], &own.name[..], from, commit, &network, &real, &content, &covered];
    let head = head.into_iter().chain(places).chain([&count[..]]);
    let parts = head.chain(command.iter().map(String::as_str)).map(str::as_bytes);
    let parts = parts.chain(pieces.iter().flat_map(|(path, bytes)| [path.as_bytes(), bytes]));
    let digest = store::digest(parts);
    let own = own.clone();
    Ok(Ready { own, program, command, pieces, left_out, digest, sums, parts: kinds })
}

fn approved(ready: &Ready, list: Option<&Vec<Approval>>) -> Result<u64, Hold> {
    let list = list.map_or(&[][..], Vec::as_slice);
    if let Some(known) = list.iter().find(|known| known.digest == ready.digest) {
        return Ok(known.day);
    }
    let Some(last) = list.last() else { return Err(Hold::New) };
    let names = last.pieces.keys().chain(ready.sums.keys());
    let mut changed: Vec<_> =
        names.filter(|name| last.pieces.get(*name) != ready.sums.get(*name)).cloned().collect();
    changed.sort();
    changed.dedup();
    let parts = last.parts.as_ref().map(|old| {
        let is_other = |name: &&String| old.get(*name) != ready.parts.get(*name);
        let parts = ready.parts.keys().filter(is_other).cloned();
        parts.chain((!changed.is_empty()).then(|| "files".to_string())).collect()
    });
    Err(Hold::Changed(Moved { files: changed, parts, day: last.day }))
}

pub fn with_own(
    modules: Modules,
    folder: &Path,
    config: &Applied,
    only_changes: bool,
    limits: &Limits,
    lang: Lang,
) -> Result<Vec<Arc<dyn Module>>, Problem> {
    let settings = &config.settings;
    let mut all = modules.to_vec();
    if settings.own().is_empty() {
        return Ok(all);
    }
    let repo = Repo::find(folder, limits.git)?;
    let store = open(&repo, limits)?;
    let approvals = store.as_ref().map(Store::approvals).unwrap_or_default();
    for own in settings.own() {
        let mut day = None;
        let state = match &store {
            _ if !settings.runs(&own.name) => Err(Hold::New),
            None => Err(Hold::NoPlace),
            Some(store) => {
                let ready = get_ready(own, &repo, limits, config.tip.as_deref(), store);
                ready.and_then(|ready| {
                    day = Some(approved(&ready, approvals.get(&own.name))?);
                    Ok(ready)
                })
            }
        };
        let is_from_today = day == Some(history::today());
        let (own, way) = (own.clone(), limits.way.clone());
        all.push(Arc::new(Runner { own, state, is_from_today, only_changes, way, lang }));
    }
    Ok(all)
}

impl Module for Runner {
    fn name(&self) -> &str {
        &self.own.name
    }

    fn refusal(&self) -> Option<Refusal> {
        let hold = self.state.as_ref().err()?;
        Some(Refusal { text: self.lang.held(&self.own.name, hold), waits: hold.waits() })
    }

    fn review(&self, change: &Change, deadline: Instant) -> Result<Report, String> {
        let (name, lang) = (&self.own.name, self.lang);
        let ready = self.state.as_ref().map_err(|hold| lang.held(name, hold))?;
        let covers = |path: &RepoPath| self.own.covers(path);
        let request = exchange::request(name, change, covers, self.only_changes, lang);
        let mut report = Report::default();
        if !request.files.is_empty() {
            let job = sandbox::Job {
                command: &ready.command,
                pieces: &ready.pieces,
                request: &request,
                network: &self.own.network,
                way: &self.way,
                language: lang.pick("es", "en"),
            };
            let mut refused = Refused::default();
            let answer = sandbox::run(&job, deadline, &mut refused);
            let refused = lang.refused(name, &refused);
            let read = answer.map_err(|one| lang.not_run(&one)).and_then(|answer| {
                let read = exchange::answer(&answer, name, change, covers, lang);
                read.map_err(|trouble| lang.odd_answer(&trouble))
            });
            report = read.map_err(|why| match &refused {
                Some(refused) => format!("{why}. {refused}"),
                None => why,
            })?;
            report.refused = refused;
        }
        let skipped = request.skipped.into_iter();
        report.unreviewed.extend(skipped.map(|path| (path, lang.not_given().to_string())));
        report.remarks.extend(self.is_from_today.then(|| lang.new_approval(name)));
        Ok(report)
    }
}

struct Known {
    repo: Repo,
    store: Option<Store>,
    tip: Option<String>,
    base: Result<Layer, Problem>,
    folder: Result<Layer, Problem>,
}

impl Known {
    fn read(folder: &Path, modules: Modules, limits: &Limits) -> Result<Self, Problem> {
        let repo = Repo::find(folder, limits.git)?;
        let kept = scope::kept(&repo, limits, config::FILE, config::LARGEST)?;
        let wrong = |what| Problem::Settings(vec![config::Mistake { line: None, what }]);
        let read = |text: Result<Option<Vec<u8>>, config::Wrong>| {
            let text = text.map_err(wrong)?.unwrap_or_default();
            config::parse(&text, modules).map_err(Problem::Settings)
        };
        let (base, folder) = (read(kept.accepted), read(kept.folder));
        Ok(Self { store: open(&repo, limits)?, repo, tip: kept.tip, base, folder })
    }

    fn all(&self) -> Vec<(&Own, bool)> {
        let own = |layer| Result::as_ref(layer).map_or(&[][..], Layer::own).iter();
        let base = own(&self.base).map(|own| (own, true));
        let folder = own(&self.folder).filter(|_| self.tip.is_some());
        base.chain(folder.map(|own| (own, false))).collect()
    }

    fn state(
        &self,
        own: &Own,
        is_in_base: bool,
        limits: &Limits,
    ) -> (Option<Ready>, Result<u64, Hold>) {
        let Some(store) = &self.store else { return (None, Err(Hold::NoPlace)) };
        let tip = self.tip.as_deref().filter(|_| is_in_base);
        match get_ready(own, &self.repo, limits, tip, store) {
            Err(hold) => (None, Err(hold)),
            Ok(ready) => {
                let state = approved(&ready, store.approvals().get(&own.name));
                (Some(ready), state)
            }
        }
    }

    fn names(&self) -> Vec<String> {
        let mut names: Vec<_> = self.all().iter().map(|(own, _)| own.name.clone()).collect();
        names.sort();
        names.dedup();
        names
    }

    fn unknown(self, asked: &str) -> Problem {
        let known = self.names();
        match self.folder {
            Err(problem) => problem,
            Ok(_) => Problem::UnknownModule { asked: asked.to_string(), known },
        }
    }
}

fn listed(own: &Own, is_in_base: bool, state: &Result<u64, Hold>, lang: Lang) -> Value {
    let cleaned = |words: &[String]| words.iter().map(|word| clean::text(word)).collect::<Vec<_>>();
    let (command, files, from, commit) = match &own.source {
        Source::Project { command, files } => {
            let files: Vec<_> = files.iter().map(|(text, _)| text.clone()).collect();
            (Some(cleaned(command)), cleaned(&files), None, None)
        }
        Source::Git { from, commit } => (None, Vec::new(), Some(from), Some(commit)),
    };
    let moved = match state {
        Err(Hold::Changed(moved)) => Some(moved),
        _ => None,
    };
    let last = state.as_ref().ok().or(moved.map(|moved| &moved.day));
    json!({
        "name": own.name,
        "state": state.as_ref().map_or_else(Hold::word, |_| "approved"),
        "since": state.as_ref().ok().map(|day| history::date(*day)),
        "inBase": is_in_base,
        "text": state.as_ref().err().map(|hold| lang.held(&own.name, hold)),
        "command": command,
        "files": files,
        "from": from,
        "commit": commit,
        "in": own.places.iter().map(|(text, _)| clean::text(text)).collect::<Vec<_>>(),
        "network": own.network != Network::None,
        "sites": own.network.sites(),
        "lastApproval": last.map(|day| history::date(*day)),
        "changed": moved.map(|moved| &moved.files),
        "changedParts": moved.and_then(|moved| moved.parts.as_ref()),
    })
}

pub fn states(
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<Vec<Value>, Problem> {
    let known = Known::read(folder, modules, limits)?;
    let all = known.all().into_iter();
    let mut told: Vec<Value> = Vec::new();
    for (own, is_in_base) in all {
        let state = known.state(own, is_in_base, limits).1;
        let mut new = listed(own, is_in_base, &state, lang);
        let there = known.folder.as_ref().map(|layer| layer.own().contains(own));
        new["inFolder"] = there.unwrap_or(false).into();
        let same = |one: &Value| SHOWN.iter().all(|key| one[key] == new[key]);
        if !told.iter().any(same) {
            told.push(new);
        }
    }
    Ok(told)
}

pub fn list(
    json: bool,
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let states = states(folder, modules, limits, lang)?;
    Ok(match json {
        true => {
            let repo = Repo::find(folder, limits.git)?;
            let kept = scope::kept(&repo, limits, config::FILE, config::LARGEST)?;
            let text = kept.folder.as_ref().ok().and_then(|text| text.as_deref());
            let told = json!({
                "format": FORMAT,
                "base": kept.base(),
                "stamp": crate::edit::stamp(text),
                "modules": states,
            });
            format!("{told}\n")
        }
        false => lang.own_modules(&states),
    })
}

fn url(limits: &Limits, from: &str) -> String {
    format!("{}/{from}", limits.origin)
}

fn refuse_agents(limits: &Limits) -> Result<(), Problem> {
    if limits.is_agent { Err(Problem::Agent) } else { Ok(()) }
}

pub enum Step {
    Show,
    Read { file: String, code: String },
    Confirm(String),
}

pub fn approve(
    (name, step): (&str, &Step),
    json: bool,
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    if matches!(step, Step::Confirm(_)) {
        refuse_agents(limits)?;
    }
    let known = Known::read(folder, modules, limits)?;
    let all: Vec<_> = known.all().into_iter().filter(|(own, _)| own.name == name).collect();
    if all.is_empty() {
        return Err(known.unknown(name));
    }
    let (mut found, mut held) = (None, None);
    for (own, is_in_base) in all {
        match known.state(own, is_in_base, limits) {
            (Some(ready), Err(hold)) => {
                found = Some((ready, is_in_base, hold));
                break;
            }
            (None, Err(hold)) => held = held.or(Some(hold)),
            (_, Ok(_)) => {}
        }
    }
    let Some((ready, is_in_base, hold)) = found else {
        return Err(match held {
            Some(hold) => Problem::Held(lang.held(name, &hold)),
            None => Problem::AlreadyApproved(name.to_string()),
        });
    };
    let new_code = &ready.digest[..CODE];
    let changed = match hold {
        Hold::Changed(moved) => Some(moved),
        _ => None,
    };
    let from = match &ready.own.source {
        Source::Git { from, .. } => Some(url(limits, from)),
        Source::Project { .. } => None,
    };
    let has_base = known.tip.is_some();
    let offer = Offer { ready: &ready, is_in_base, has_base, url: from, changed, code: new_code };
    let code = match step {
        Step::Show => {
            return Ok(match json {
                true => format!("{}\n", offered(&offer, lang)),
                false => lang.offered(&offer),
            });
        }
        Step::Read { file, code } if code == new_code => return piece(&ready, file, json),
        Step::Read { code, .. } | Step::Confirm(code) => code,
    };
    if code != new_code {
        return Err(Problem::OldApproval(name.to_string()));
    }
    let approval = Approval {
        digest: ready.digest.clone(),
        day: history::today(),
        pieces: ready.sums.clone(),
        parts: Some(ready.parts.clone()),
    };
    let failed = |error: io::Error| Problem::NotApproved(error.to_string());
    known.store.as_ref().map_or(Ok(()), |store| store.approve(name, approval)).map_err(failed)?;
    let text = lang.approved(name, is_in_base);
    Ok(match json {
        true => {
            let told = json!({"format": FORMAT, "state": "approved", "name": name, "text": text});
            format!("{told}\n")
        }
        false => format!("{text}\n"),
    })
}

fn piece(ready: &Ready, file: &str, json: bool) -> Result<String, Problem> {
    let mut found = ready.pieces.iter().filter(|(path, _)| path.shown() == file);
    let (Some((path, bytes)), None) = (found.next(), found.next()) else {
        return Err(Problem::NoPiece(file.to_string()));
    };
    let mut end = bytes.len().min(MOST_SHOWN);
    while end < bytes.len() && end > 0 && bytes[end] & 0xc0 == 0x80 {
        end -= 1;
    }
    let text = str::from_utf8(&bytes[..end]).ok().filter(|text| !text.contains('\0'));
    if !json {
        let lines = text.map(|text| text.lines().map(clean::line).collect::<String>());
        return lines.ok_or_else(|| Problem::NotText(file.to_string()));
    }
    let told = json!({
        "format": FORMAT,
        "path": path.shown(),
        "size": bytes.len(),
        "sha256": ready.sums.get(&path.shown()),
        "binary": text.is_none(),
        "cut": end < bytes.len(),
        "content": text,
    });
    Ok(format!("{told}\n"))
}

fn offered(offer: &Offer, lang: Lang) -> Value {
    let Offer { ready, is_in_base, url, changed, code, .. } = offer;
    let commit = match &ready.own.source {
        Source::Git { commit, .. } => Some(commit),
        Source::Project { .. } => None,
    };
    let files = ready.pieces.iter().map(|(path, bytes)| {
        let name = path.shown();
        json!({"sha256": ready.sums.get(&name), "path": name, "size": bytes.len()})
    });
    json!({
        "format": FORMAT,
        "state": "offered",
        "name": ready.own.name,
        "inBase": is_in_base,
        "from": url,
        "commit": commit,
        "command": ready.command.iter().map(|word| clean::text(word)).collect::<Vec<_>>(),
        "program": ready.program.as_ref().map(|one| clean::text(&one.real.display().to_string())),
        "files": files.collect::<Vec<_>>(),
        "leftOut": ready.left_out.iter().map(RepoPath::shown).collect::<Vec<_>>(),
        "changed": changed.as_ref().map(|moved| &moved.files),
        "changedParts": changed.as_ref().and_then(|moved| moved.parts.as_ref()),
        "lastApproval": changed.as_ref().map(|moved| history::date(moved.day)),
        "network": ready.own.network != Network::None,
        "sites": ready.own.network.sites(),
        "in": ready.own.places.iter().map(|(text, _)| clean::text(text)).collect::<Vec<_>>(),
        "warnings": lang.warnings(offer),
        "code": code,
        "text": lang.offered(offer),
    })
}

pub fn revoke(
    name: &str,
    json: bool,
    folder: &Path,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    refuse_agents(limits)?;
    let repo = Repo::find(folder, limits.git)?;
    let store =
        open(&repo, limits)?.ok_or_else(|| Problem::Held(lang.held(name, &Hold::NoPlace)))?;
    let had = store.revoke(name).map_err(|error| Problem::NotApproved(error.to_string()))?;
    if !had {
        return Err(Problem::NothingApproved(name.to_string()));
    }
    let told = json!({"state": "revoked", "name": name});
    Ok(answered(json, told, lang.revoked(name)))
}

fn answered(json: bool, mut told: Value, text: String) -> String {
    if !json {
        return text;
    }
    (told["format"], told["text"]) = (FORMAT.into(), text.trim_end().into());
    format!("{told}\n")
}

pub fn add(
    (asked, commit): (Option<&str>, Option<&str>),
    json: bool,
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    refuse_agents(limits)?;
    let known = Known::read(folder, modules, limits)?;
    let no_place = || Problem::Held(lang.no_place().to_string());
    let place = known.store.as_ref().ok_or_else(no_place)?.fetched();
    let Some(from) = asked else {
        let mut brought = Vec::new();
        for (own, _) in known.all() {
            let Source::Git { from, commit } = &own.source else { continue };
            if fetch::load(&place, commit).is_ok() || brought.contains(&own.name) {
                continue;
            }
            fetch::bring(&place, &url(limits, from), Some(commit), &known.repo, limits.git)?;
            brought.push(own.name.clone());
        }
        let told = json!({"state": "brought", "names": brought});
        return Ok(answered(json, told, lang.brought(&brought)));
    };
    let name = name_of(from).filter(|_| is_origin(from));
    let name = name.ok_or_else(|| Problem::WrongOrigin(from.to_string()))?;
    if let Some(commit) = commit.filter(|commit| !is_commit(commit)) {
        return Err(Problem::WrongCommit(commit.to_string()));
    }
    let layer = known.folder?;
    let old = layer.own().iter().find(|own| own.name == name);
    let is_other = |own: &Own| !matches!(&own.source, Source::Git { from: old, .. } if old == from);
    if old.is_some_and(is_other) {
        return Err(Problem::NameTaken(name));
    }
    let url = url(limits, from);
    let commit = fetch::bring(&place, &url, commit, &known.repo, limits.git)?;
    let network = fetch::load(&place, &commit).map(|found| found.network).unwrap_or_default();
    manage::pin((&name, from, &commit, &network), &known.repo, modules, limits, lang)?;
    let told = json!({"state": "added", "name": name, "from": url, "commit": commit});
    Ok(answered(json, told, lang.added(&name, &url, &commit)))
}

pub fn place() -> Option<PathBuf> {
    toolbox::data_folder().map(|folder| folder.join("modules"))
}
