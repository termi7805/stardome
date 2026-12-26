use std::collections::BTreeSet;
use std::io;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;

use serde_json::{Value, json};
use toml_edit::{DocumentMut, Item, Table, value};

use crate::config::{self, Action, Mistake, Profile, Settings, Source};
use crate::dependencies::download::{self, Event};
use crate::dependencies::toolbox::{self, Offer, Toolbox};
use crate::dependencies::{self, ECOSYSTEMS};
use crate::dismissals::{self, Entry};
use crate::git::{self, Repo};
use crate::module::Module;
use crate::scope::{self, Kept};
use crate::texts::{Lang, Problem};
use crate::{Console, Limits, clean, programs};

const FORMAT: u32 = 1;
const PROFILE: &str = "profile";
const IGNORED: &str = "ignored_settings";
const MODULES: &str = "modules";
const USUAL: &str = "default";
const BOM: char = '\u{feff}';
const PROFILES: [&str; 3] = ["basic", "recommended", "strict"];
const LEVELS: [&str; 4] = ["block", "warn", "off", USUAL];
const IGNORED_LEVELS: [&str; 2] = ["block", "warn"];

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
        Ok(None) => Ok(Settings::default()),
        Ok(Some(text)) => config::parse(text, modules),
        Err(what) => Err(vec![Mistake { line: None, what: what.clone() }]),
    };
    let (settings, mistakes) = match read {
        Ok(settings) => (settings, Vec::new()),
        Err(mistakes) => (Settings::default(), mistakes),
    };
    let module = |module: &Arc<dyn Module>| {
        let name = module.name();
        let [title, about] = lang.module_told(name).unwrap_or([name, ""]);
        json!({
            "name": name,
            "title": title,
            "about": about,
            "action": action(settings.level(name)),
            "own": settings.is_set(name),
        })
    };
    let told = json!({
        "format": FORMAT,
        "file": config::FILE,
        "exists": !matches!(kept.folder, Ok(None)),
        "base": base(&kept),
        "applied": kept.same,
        "mistakes": lang.mistakes(config::FILE, &mistakes),
        "profile": profile(settings.profile),
        "ignoredSettings": if settings.ignored_block { "block" } else { "warn" },
        "modules": modules.iter().map(module).collect::<Vec<_>>(),
        "exceptions": settings.exceptions().map(|one| json!({
            "target": clean::text(&one.shown()),
            "action": action(one.action),
        })).collect::<Vec<_>>(),
        "dismissals": dismissed(&repo, limits, lang)?,
    });
    Ok(format!("{told}\n"))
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
            "name": lang.rule_name(&entry.rule),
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
    folder: &Path,
    modules: Modules,
    limits: &Limits,
    lang: Lang,
) -> Result<String, Problem> {
    let is_module = modules.iter().any(|module| module.name() == key);
    let options = match key {
        PROFILE => &PROFILES[..],
        IGNORED => &IGNORED_LEVELS[..],
        _ if is_module => &LEVELS[..],
        _ => {
            let names = modules.iter().map(|module| module.name());
            let known = [PROFILE, IGNORED].into_iter().chain(names).map(str::to_string);
            return Err(Problem::UnknownSetting { asked: key.to_string(), known: known.collect() });
        }
    };
    if !options.contains(&asked) {
        return Err(Problem::UnknownValue { asked: asked.to_string(), options: options.to_vec() });
    }
    let repo = Repo::find(folder, limits.git)?;
    let unusable = |mistakes| Problem::Settings(mistakes);
    let current = scope::in_folder(&repo, limits, config::FILE, config::LARGEST)
        .map_err(|what| unusable(vec![Mistake { line: None, what }]))?;
    let written = match &current {
        Some(bytes) => {
            config::parse(bytes, modules).map_err(unusable)?;
            String::from_utf8_lossy(bytes).into_owned()
        }
        None => lang.starting_file(modules.iter().map(|module| module.name())),
    };
    let text = edited(&written, (key, asked), is_module)?;
    config::parse(text.as_bytes(), modules).map_err(unusable)?;
    put(&repo.root, config::FILE, &text).map_err(|error| Problem::NotChanged(error.to_string()))?;
    Ok(lang.changed(key, asked))
}

fn edited(written: &str, (key, asked): (&str, &str), is_module: bool) -> Result<String, Problem> {
    let text = written.trim_start_matches(BOM);
    let mark = &written[..written.len() - text.len()];
    let table = config::table(text).map_err(Problem::Settings)?;
    let table = table.get_ref();
    let inside = is_module.then(|| table.get(MODULES).and_then(|table| table.get_ref().as_table()));
    let found = inside.unwrap_or(Some(table)).and_then(|table| table.get_key_value(key));
    let text = match found {
        Some((name, _)) if asked == USUAL => {
            without_line(text, name.span().start, key).map_or_else(|| taken(text, key), Ok)?
        }
        Some((_, old)) => {
            let place = old.span();
            format!("{}\"{asked}\"{}", &text[..place.start], &text[place.end..])
        }
        None if asked == USUAL => text.to_string(),
        None => added(text, (key, asked), is_module)?,
    };
    Ok(format!("{mark}{text}"))
}

fn without_line(text: &str, at: usize, key: &str) -> Option<String> {
    let start = text[..at].rfind('\n').map_or(0, |end| end + 1);
    let end = text[at..].find('\n').map_or(text.len(), |end| at + end + 1);
    let alone: DocumentMut = text[start..end].parse().ok()?;
    let is_alone = alone.len() == 1 && alone.contains_key(key);
    is_alone.then(|| format!("{}{}", &text[..start], &text[end..]))
}

fn taken(text: &str, key: &str) -> Result<String, Problem> {
    rewritten(text, |file| {
        if let Some(table) = file.get_mut(MODULES).and_then(Item::as_table_like_mut) {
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
        text.parse().map_err(|error| Problem::NotChanged(format!("{error}")))?;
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

pub fn put(root: &Path, file: &str, text: &str) -> io::Result<()> {
    let temporary = root.join(format!(".{file}.{}", std::process::id()));
    let created = std::fs::File::options().write(true).create_new(true).open(&temporary);
    let written = created.and_then(|mut new| {
        io::Write::write_all(&mut new, text.as_bytes())?;
        match root.join(file).symlink_metadata() {
            Ok(old) if old.is_file() => new.set_permissions(old.permissions()),
            _ => Ok(()),
        }
    });
    let placed = written.and_then(|()| std::fs::rename(&temporary, root.join(file)));
    placed.inspect_err(|error| {
        if error.kind() != io::ErrorKind::AlreadyExists {
            let _ = std::fs::remove_file(&temporary);
        }
    })
}

fn base(kept: &Kept) -> Option<String> {
    match &kept.source {
        Source::Base(name) => Some(clean::text(name)),
        Source::Folder | Source::NoCommits => None,
    }
}

fn profile(profile: Profile) -> &'static str {
    match profile {
        Profile::Basic => PROFILES[0],
        Profile::Recommended => PROFILES[1],
        Profile::Strict => PROFILES[2],
    }
}

fn action(action: Action) -> &'static str {
    match action {
        Action::Block => LEVELS[0],
        Action::Warn => LEVELS[1],
        Action::Off => LEVELS[2],
    }
}
