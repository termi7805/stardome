use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use serde_json::{Value, json};
use toml_edit::{DocumentMut, Item, Table, value};

use crate::config::own::Network;
use crate::config::personal::{self, Personal, put};
use crate::config::{self, IGNORED, Layer, Mistake, Origin, PROFILE, Settings, Source, rules};
use crate::dependencies::download::{self, Event};
use crate::dependencies::toolbox::{self, Offer, Toolbox};
use crate::dependencies::{self, ECOSYSTEMS};
use crate::dismissals::{self, Entry};
use crate::git::{self, Repo};
use crate::module::Module;
use crate::scope::{self, Kept};
use crate::texts::{Lang, Problem};
use crate::{Console, Limits, clean, own, programs};

const FORMAT: u32 = 1;
const ALL: &str = "all";
const MODULES: &str = "modules";
const USUAL: &str = "default";
const BOM: char = '\u{feff}';
const PROFILES: [&str; 4] = ["basic", "recommended", "strict", USUAL];
const LEVELS: [&str; 4] = ["block", "warn", "off", USUAL];
const IGNORED_LEVELS: [&str; 3] = ["block", "warn", USUAL];

type Modules<'a> = &'a [Arc<dyn Module>];

pub fn settings(
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let repo = Repo::find(folder, limits.git)?;
    let kept = scope::kept(&repo, limits, config::FILE, config::LARGEST)?;
    let read = match &kept.folder {
        Ok(None) => Ok(Layer::default()),
        Ok(Some(text)) => config::parse(text, modules),
        Err(what) => Err(vec![Mistake { line: None, what: what.clone() }]),
    };
    let (own, mistakes) = match read {
        Ok(own) => (own, Vec::new()),
        Err(mistakes) => (Layer::default(), mistakes),
    };
    let personal = Personal::read(limits.defaults.as_deref(), modules);
    let settings = Settings::new(own, personal.layer.clone());
    let place = clean::text(personal.shown.as_deref().unwrap_or_default());
    let origins = ["project", "default", "builtin"];
    let mut told = told(&settings, origins, modules, lang);
    let is_there = |text: &Result<Option<Vec<u8>>, _>| matches!(text, Ok(Some(_)));
    told["ownModules"] = match is_there(&kept.folder) || is_there(&kept.accepted) {
        true => own::states(folder, modules, limits, lang)?.into(),
        false => json!([]),
    };
    let more = json!({
        "scope": "project",
        "file": config::FILE,
        "exists": !matches!(kept.folder, Ok(None)),
        "base": base(&kept),
        "applied": kept.same,
        "mistakes": lang.mistakes(config::FILE, &mistakes),
        "default": {
            "file": place,
            "exists": personal.exists(),
            "mistakes": lang.mistakes(&place, &personal.mistakes),
        },
        "dismissals": dismissed(&repo, limits, lang)?,
    });
    join(&mut told, more);
    Ok(format!("{told}\n"))
}

pub fn default_settings(modules: Modules, limits: &Limits, lang: Lang) -> String {
    let personal = Personal::read(limits.defaults.as_deref(), modules);
    let settings = Settings::new(personal.layer.clone(), Layer::default());
    let place = clean::text(personal.shown.as_deref().unwrap_or_default());
    let origins = ["default", "builtin", "builtin"];
    let mut told = told(&settings, origins, modules, lang);
    let more = json!({
        "scope": "default",
        "file": place,
        "exists": personal.exists(),
        "base": null,
        "applied": true,
        "mistakes": lang.mistakes(&place, &personal.mistakes),
        "default": null,
        "dismissals": {"file": dismissals::FILE, "mistakes": [], "entries": []},
    });
    join(&mut told, more);
    format!("{told}\n")
}

fn told(settings: &Settings, origins: [&str; 3], modules: Modules, lang: Lang) -> Value {
    let from = |setting: &str| match settings.origin(setting) {
        Origin::Project => origins[0],
        Origin::Default => origins[1],
        Origin::Usual => origins[2],
    };
    let module = |name: &str| {
        let [title, about] = lang.module_told(name).unwrap_or([name, ""]);
        json!({
            "name": name,
            "title": title,
            "about": about,
            "action": settings.level(name).word(),
            "own": settings.origin(name) == Origin::Project,
            "from": from(name),
            "followed": settings.without(name).level(name).word(),
        })
    };
    let has_own = !settings.rules().is_empty() || settings.origin(rules::NAME) != Origin::Usual;
    let names = modules.iter().map(|module| module.name()).chain(has_own.then_some(rules::NAME));
    let names = names.chain(settings.own().iter().map(|own| &own.name[..]));
    let followed = settings.without_own();
    json!({
        "format": FORMAT,
        "profile": settings.profile().word(),
        "profileFrom": from(PROFILE),
        "ignoredSettings": settings.ignored().word(),
        "ignoredSettingsFrom": from(IGNORED),
        "followed": {
            "profile": followed.profile().word(),
            "ignoredSettings": followed.ignored().word(),
        },
        "modules": names.map(module).collect::<Vec<_>>(),
        "exceptions": settings.exceptions().map(|one| json!({
            "target": clean::text(&one.shown()),
            "action": one.action.word(),
        })).collect::<Vec<_>>(),
    })
}

fn join(told: &mut Value, more: Value) {
    if let (Some(told), Value::Object(more)) = (told.as_object_mut(), more) {
        told.extend(more);
    }
}

fn dismissed(repo: &Repo, limits: &Limits, lang: Lang) -> Result<Value, Problem> {
    let kept = scope::kept(repo, limits, dismissals::FILE, dismissals::LARGEST)?;
    let accepted = match (&kept.source, &kept.accepted) {
        (Source::Base(_), Ok(Some(text))) => dismissals::read(text).unwrap_or_default(),
        _ => Vec::new(),
    };
    let (entries, mistakes) = match dismissals::current(kept.folder) {
        Ok(entries) => (entries, Vec::new()),
        Err(mistakes) => (Vec::new(), mistakes),
    };
    let entry = |entry: &Entry| {
        json!({
            "finding": entry.finding(),
            "path": clean::text(&entry.path),
            "rule": clean::text(&entry.rule),
            "name": lang.short_name(&entry.rule),
            "reason": clean::text(&entry.reason),
            "expires": entry.expires.map(|date| date.to_string()),
            "expired": entry.is_over(),
            "applied": accepted.contains(entry) && !entry.is_over(),
        })
    };
    Ok(json!({
        "file": dismissals::FILE,
        "mistakes": lang.mistakes(dismissals::FILE, &mistakes),
        "entries": entries.iter().map(entry).collect::<Vec<_>>(),
    }))
}

pub fn set(
    (key, asked): (&str, &str),
    folder: Option<&Path>,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let own = folder.map_or_else(Vec::new, |folder| own_names(folder, modules, limits));
    let is_module = key == rules::NAME
        || modules.iter().any(|module| module.name() == key)
        || own.iter().any(|name| name == key);
    let options = match key {
        PROFILE => &PROFILES[..],
        IGNORED => &IGNORED_LEVELS[..],
        ALL => &[USUAL][..],
        _ if is_module => &LEVELS[..],
        _ => {
            let names = modules.iter().map(|module| module.name());
            let known = [PROFILE, IGNORED].into_iter().chain(names).chain([rules::NAME, ALL]);
            let known = known.map(str::to_string).chain(own).collect();
            return Err(Problem::UnknownSetting { asked: key.to_string(), known });
        }
    };
    if !options.contains(&asked) {
        return Err(Problem::UnknownValue { asked: asked.to_string(), options: options.to_vec() });
    }
    match folder {
        Some(folder) => set_in_project((key, asked), folder, modules, limits, lang),
        None => set_by_default((key, asked), modules, limits, lang),
    }
}

fn own_names(folder: &Path, modules: Modules, limits: &Limits) -> Vec<String> {
    let text = Repo::find(folder, limits.git)
        .ok()
        .and_then(|repo| scope::in_folder(&repo, limits, config::FILE, config::LARGEST).ok()?);
    let layer = text.and_then(|text| config::parse(&text, modules).ok()).unwrap_or_default();
    layer.own().iter().map(|own| own.name.clone()).collect()
}

pub fn pin(
    (name, from, commit, network): (&str, &str, &str, &Network),
    repo: &Repo,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<(), Problem> {
    let file = config::FILE;
    let wrong = |what| Problem::Settings(vec![Mistake { line: None, what }]);
    let current = scope::in_folder(repo, limits, file, config::LARGEST).map_err(wrong)?;
    let start = || lang.starting_file(modules.iter().map(|module| module.name()), false);
    let text = current.map(|text| String::from_utf8_lossy(&text).into_owned());
    let text = text.unwrap_or_else(start);
    let body = text.trim_start_matches(BOM);
    let new = rewritten(body, |file| {
        let table = file.entry(MODULES).or_insert_with(|| Item::Table(Table::new()));
        let is_plain = table.is_table();
        let Some(table) = table.as_table_like_mut() else { return };
        if table.get(name).is_none() {
            let new = match is_plain {
                true => Item::Table(Table::new()),
                false => Item::Value(toml_edit::InlineTable::new().into()),
            };
            table.insert(name, new);
        }
        if let Some(own) = table.get_mut(name).and_then(Item::as_table_like_mut) {
            own.insert("from", value(from));
            own.insert("commit", value(commit));
            let network = match network {
                Network::None => None,
                Network::Sites(sites) => Some(value(sites.iter().collect::<toml_edit::Array>())),
                Network::Open => Some(value(true)),
            };
            if let Some(network) = network.filter(|_| own.get("network").is_none()) {
                own.insert("network", network);
            }
        }
    })?;
    config::parse(new.as_bytes(), modules).map_err(Problem::Settings)?;
    let new = format!("{}{new}", &text[..text.len() - body.len()]);
    let failed = |error: io::Error| Problem::NotChanged(file.to_string(), error.to_string());
    put(&repo.root, file, &new).map_err(failed)
}

fn set_in_project(
    (key, asked): (&str, &str),
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let repo = Repo::find(folder, limits.git)?;
    let file = config::FILE;
    let current = scope::in_folder(&repo, limits, file, config::LARGEST)
        .map_err(|what| Problem::Settings(vec![Mistake { line: None, what }]))?;
    let start = || lang.starting_file(modules.iter().map(|module| module.name()), false);
    let read = |text: &[u8]| config::parse(text, modules).map(drop).map_err(Problem::Settings);
    if let Some(text) = changed(current, start, (key, asked), read)? {
        let failed = |error: io::Error| Problem::NotChanged(file.to_string(), error.to_string());
        put(&repo.root, file, &text).map_err(failed)?;
    }
    Ok(lang.changed(key, (asked != USUAL).then_some(asked)))
}

fn set_by_default(
    (key, asked): (&str, &str),
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let place = limits.defaults.as_deref().ok_or(Problem::NoDefaults)?;
    let Personal { shown, text, mistakes, .. } = Personal::read(Some(place), modules);
    let shown = shown.unwrap_or_default();
    let unusable = |mistakes| Problem::DefaultSettings(shown.clone(), mistakes);
    if !mistakes.is_empty() {
        return Err(unusable(mistakes));
    }
    let start = || lang.starting_file(modules.iter().map(|module| module.name()), true);
    let read = |text: &[u8]| config::parse_default(text, modules).map(drop).map_err(unusable);
    if let Some(text) = changed(text, start, (key, asked), read)? {
        let failed = |error: io::Error| Problem::NotChanged(shown.clone(), error.to_string());
        personal::save(place, &text).map_err(failed)?;
    }
    Ok(lang.default_changed(&shown, key, (asked != USUAL).then_some(asked)))
}

fn changed(
    current: Option<Vec<u8>>,
    start: impl Fn() -> String,
    (key, asked): (&str, &str),
    read: impl Fn(&[u8]) -> Result<(), Problem>,
) -> Result<Option<String>, Problem> {
    let written = match current {
        Some(bytes) => {
            read(&bytes)?;
            String::from_utf8_lossy(&bytes).into_owned()
        }
        None if asked == USUAL => return Ok(None),
        None => start(),
    };
    let text = match key {
        ALL => {
            let mut text = written;
            for key in keys(&text)? {
                text = edited(&text, (&key, USUAL))?;
            }
            text
        }
        _ => edited(&written, (key, asked))?,
    };
    read(text.as_bytes())?;
    Ok(Some(text))
}

fn keys(written: &str) -> Result<Vec<String>, Problem> {
    let table = config::table(written.trim_start_matches(BOM)).map_err(Problem::Settings)?;
    let table = table.get_ref();
    let top = [PROFILE, IGNORED].into_iter().filter(|key| table.contains_key(*key));
    let modules = table.get(MODULES).and_then(|modules| modules.get_ref().as_table());
    let modules = modules.into_iter().flat_map(|modules| modules.keys());
    Ok(top.map(str::to_string).chain(modules.map(|key| key.get_ref().to_string())).collect())
}

fn edited(written: &str, (key, asked): (&str, &str)) -> Result<String, Problem> {
    let is_module = ![PROFILE, IGNORED].contains(&key);
    let text = written.trim_start_matches(BOM);
    let mark = &written[..written.len() - text.len()];
    let table = config::table(text).map_err(Problem::Settings)?;
    let table = table.get_ref();
    let inside = is_module.then(|| table.get(MODULES).and_then(|table| table.get_ref().as_table()));
    let found = inside.unwrap_or(Some(table)).and_then(|table| table.get_key_value(key));
    let text = match found {
        Some((_, old)) if is_module && old.get_ref().is_table() => rewritten(text, |file| {
            let own = file.get_mut(MODULES).and_then(|table| table.get_mut(key));
            let Some(own) = own.and_then(Item::as_table_like_mut) else { return };
            match asked {
                USUAL => _ = own.remove("level"),
                asked => _ = own.insert("level", value(asked)),
            }
        })?,
        Some((name, _)) if asked == USUAL => {
            let start = name.span().start;
            let without = without_line(text, start, key, !is_module);
            without.map_or_else(|| taken(text, key, is_module), Ok)?
        }
        Some((_, old)) => {
            let place = old.span();
            format!("{}\"{asked}\"{}", &text[..place.start], &text[place.end..])
        }
        None if asked == USUAL => text.to_string(),
        None if is_module => added(text, (key, asked), is_module)?,
        None => uncommented(text, key, asked)
            .map_or_else(|| added(text, (key, asked), is_module), Ok)?,
    };
    Ok(format!("{mark}{text}"))
}

fn uncommented(text: &str, key: &str, asked: &str) -> Option<String> {
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let rest = line.strip_prefix('#').map(str::trim_start);
        let rest = rest.and_then(|rest| rest.strip_prefix(key)).map(str::trim_start);
        if rest.is_some_and(|rest| rest.starts_with("= \"")) {
            let end = at + line.trim_end().len();
            let new = format!("{}{key} = \"{asked}\"{}", &text[..at], &text[end..]);
            let table = config::table(&new).ok()?;
            let value = table.get_ref().get(key)?.get_ref().as_str()?;
            return (value == asked).then_some(new);
        }
        at += line.len();
    }
    None
}

fn without_line(text: &str, at: usize, key: &str, keeps: bool) -> Option<String> {
    let start = text[..at].rfind('\n').map_or(0, |end| end + 1);
    let end = text[at..].find('\n').map_or(text.len(), |end| at + end + 1);
    let alone: DocumentMut = text[start..end].parse().ok()?;
    let is_alone = alone.len() == 1 && alone.contains_key(key);
    let end = if keeps { start } else { end };
    let mark = if keeps { "# " } else { "" };
    is_alone.then(|| format!("{}{mark}{}", &text[..start], &text[end..]))
}

fn taken(text: &str, key: &str, is_module: bool) -> Result<String, Problem> {
    rewritten(text, |file| {
        if !is_module {
            file.remove(key);
        } else if let Some(table) = file.get_mut(MODULES).and_then(Item::as_table_like_mut) {
            table.remove(key);
        }
    })
}

fn added(text: &str, (key, asked): (&str, &str), is_module: bool) -> Result<String, Problem> {
    rewritten(text, |file| {
        if !is_module {
            file.insert(key, value(asked));
            return;
        }
        let table = file.entry(MODULES).or_insert_with(|| Item::Table(Table::new()));
        if let Some(table) = table.as_table_like_mut() {
            table.insert(key, value(asked));
        }
    })
}

fn rewritten(text: &str, change: impl FnOnce(&mut DocumentMut)) -> Result<String, Problem> {
    let mut file: DocumentMut =
        text.parse().map_err(|error| Problem::NotEditable(format!("{error}")))?;
    change(&mut file);
    let plain = file.to_string().replace("\r\n", "\n");
    Ok(if text.contains("\r\n") { plain.replace('\n', "\r\n") } else { plain })
}

pub fn tools(folder: &Path, limits: &Limits, lang: Lang) -> String {
    let toolbox = Toolbox::system();
    let missing_scanner = toolbox.scanner().err();
    let present: Vec<_> = ECOSYSTEMS.into_iter().filter(|name| toolbox.has(name)).collect();
    let ready: Vec<_> = present.iter().map(|name| toolbox.data(name)).collect();
    let needed = needed(folder, limits).ok();
    let asked = needed.iter().flatten().copied();
    let missing: Vec<_> = asked.filter(|name| !present.contains(name)).collect();
    let damaged = present.iter().zip(&ready).filter(|(_, data)| data.is_err());
    let lacking: Vec<_> = missing.iter().chain(damaged.map(|(name, _)| name)).copied().collect();
    let is_complete = lacking.is_empty() && (missing_scanner.is_none() || present.is_empty());
    let data = present.iter().zip(&ready).map(|(name, data)| {
        let data = data.as_ref().ok();
        json!({
            "ecosystem": name,
            "ready": data.is_some(),
            "size": data.map(|data| data.size),
            "date": data.map(|data| dismissals::day(data.day()).to_string()),
            "days": data.map(|data| data.days()),
            "old": data.is_some_and(|data| data.days() > dependencies::OLD),
        })
    });
    let all: Vec<_> = present.iter().chain(&missing).copied().collect();
    let told = json!({
        "format": FORMAT,
        "folder": toolbox.folder.as_ref().map(|folder| folder.display().to_string()),
        "from": toolbox::HOSTS,
        "ready": toolbox.is_set_up(),
        "scanner": {
            "name": "OSV-Scanner",
            "version": toolbox::VERSION,
            "ready": missing_scanner.is_none(),
            "detail": missing_scanner.map(|missing| lang.scanner_state(&missing)),
            "download": toolbox.release.map(|release| release.size),
        },
        "data": data.collect::<Vec<_>>(),
        "needed": needed,
        "missing": lacking,
        "install": if is_complete { Some(0) } else { toolbox.missing_size(&lacking) },
        "update": toolbox.missing_size(&all),
        "size": toolbox.size(),
    });
    format!("{told}\n")
}

fn needed(folder: &Path, limits: &Limits) -> Result<BTreeSet<&'static str>, Problem> {
    let repo = Repo::find(folder, limits.git)?;
    let paths = repo.index()?.entries.into_keys().chain(repo.untracked()?.files);
    Ok(paths.filter_map(|path| dependencies::ecosystem(&path)).collect())
}

pub fn download(
    asked: &[String],
    json: bool,
    folder: &Path,
    limits: &Limits,
    console: &mut Console,
) -> Result<String, Problem> {
    let done = fetch(asked, json, folder, limits, console);
    if !json {
        return done.map(|place| console.lang.downloaded(&place));
    }
    if let Err(problem) = &done {
        let kind = match problem {
            Problem::Download(trouble) => trouble.kind(),
            _ => "other",
        };
        let text = console.lang.problem(problem);
        say(console, &json!({"event": "error", "kind": kind, "text": text}));
    }
    done.map(|_| format!("{}\n", json!({"event": "done"})))
}

fn fetch(
    asked: &[String],
    json: bool,
    folder: &Path,
    limits: &Limits,
    console: &mut Console,
) -> Result<String, Problem> {
    let toolbox = Toolbox::system();
    let mut chosen = BTreeSet::new();
    for name in asked {
        let known = ECOSYSTEMS.iter().find(|known| known.eq_ignore_ascii_case(name));
        chosen.insert(*known.ok_or_else(|| Problem::UnknownEcosystem(name.clone()))?);
    }
    if chosen.is_empty() {
        chosen.extend(ECOSYSTEMS.into_iter().filter(|name| toolbox.has(name)));
        match needed(folder, limits) {
            Err(problem) if chosen.is_empty() => return Err(problem),
            needed => chosen.extend(needed.into_iter().flatten()),
        }
    }
    if chosen.is_empty() {
        return Err(Problem::NoEcosystem);
    }
    let failed = Problem::Download;
    let root = git::root(folder).unwrap_or(folder);
    let curl = programs::find("curl", root).ok_or(failed(toolbox::Trouble::NoCurl))?;
    let closed = Arc::new(AtomicBool::new(false));
    if json {
        let closed = closed.clone();
        thread::spawn(move || {
            let _ = io::copy(&mut io::stdin(), &mut io::sink());
            closed.store(true, Ordering::Relaxed);
        });
    }
    let mut last = None;
    let mut tell = |event: Event| {
        match event {
            Event::Plan { scanner, offers, total } if json => {
                let offer = |offer: &Offer| {
                    json!({
                        "ecosystem": offer.ecosystem,
                        "size": offer.size,
                        "current": offer.is_current,
                    })
                };
                let data: Vec<_> = offers.iter().map(offer).collect();
                let plan =
                    json!({"event": "plan", "scanner": scanner, "data": data, "total": total});
                say(console, &plan);
            }
            Event::Plan { scanner, offers, .. } => {
                let plan = console.lang.download_plan(scanner, offers);
                let _ = write!(console.err, "{plan}");
            }
            Event::Progress { what, done, total } if json && last != Some(done) => {
                last = Some(done);
                let progress =
                    json!({"event": "progress", "what": what, "done": done, "total": total});
                say(console, &progress);
            }
            Event::Progress { .. } => {}
        }
        !closed.load(Ordering::Relaxed)
    };
    download::download(&toolbox, &curl, chosen, &mut tell).map_err(failed)?;
    Ok(toolbox.folder.unwrap_or_default().display().to_string())
}

fn say(console: &mut Console, event: &Value) {
    let _ = writeln!(console.out, "{event}").and_then(|()| console.out.flush());
}

pub fn remove_downloads(lang: Lang) -> Result<String, Problem> {
    let toolbox = Toolbox::system();
    let place = toolbox.folder.clone().unwrap_or_default().display().to_string();
    toolbox.remove().map_err(Problem::NotRemoved)?;
    Ok(lang.downloads_removed(&place))
}

pub fn restore(
    (finding, file): (&str, Option<&str>),
    folder: &Path,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let repo = Repo::find(folder, limits.git)?;
    let current = scope::in_folder(&repo, limits, dismissals::FILE, dismissals::LARGEST);
    let removed = dismissals::remove(&repo.root, current, finding, file)?;
    Ok(lang.restored(&removed))
}

fn base(kept: &Kept) -> Option<String> {
    match &kept.source {
        Source::Base(name) => Some(clean::text(name)),
        Source::Folder | Source::NoCommits => None,
    }
}
