use std::collections::{BTreeMap, HashMap};
use std::ops::Range;

use super::workflow::{Pin, image};
use super::yaml::Entry;
use super::{Fact, Found, Loose};
use crate::content::Side;
use crate::weakened::{Mark, quote};

const CAPABILITIES: [&str; 8] = [
    "ALL",
    "SYS_ADMIN",
    "SYS_MODULE",
    "SYS_PTRACE",
    "SYS_RAWIO",
    "DAC_READ_SEARCH",
    "NET_ADMIN",
    "BPF",
];
const LOCAL: [&str; 3] = ["127.0.0.1:", "[::1]:", "localhost:"];

#[derive(Default)]
struct Place {
    images: usize,
    walls: BTreeMap<&'static str, Vec<Range<usize>>>,
    loose: Vec<&'static str>,
    ports: Vec<(String, bool, Range<usize>, String)>,
}

#[derive(Default)]
pub struct Containers {
    places: BTreeMap<String, Place>,
    pub pins: Vec<Pin>,
}

fn unit(entry: &Entry, documents: &[String], compose: bool) -> Option<String> {
    let names = entry.names();
    if !compose {
        return documents.get(entry.document).cloned();
    }
    match names[..] {
        ["services", service, ..] => Some(service.to_string()),
        _ => None,
    }
}

pub fn read(entries: &[Entry], compose: bool, marks: &mut Vec<Mark<Fact>>) -> Containers {
    let count = entries.last().map_or(0, |entry| entry.document + 1);
    let mut documents = vec![String::new(); count];
    for entry in entries {
        match entry.names()[..] {
            ["kind"] | ["metadata", "name"] => {
                documents[entry.document] += &format!("{} ", entry.plain());
            }
            _ => {}
        }
    }
    let mut all = Containers::default();
    for entry in entries {
        let names = entry.names();
        let key = entry.key();
        let value = entry.plain();
        let holder = names.iter().rev().nth(1).copied().unwrap_or_default();
        let is_on = value == "true";
        if key == "image"
            && let Some(pin) = image(&entry.value, &entry.range)
        {
            all.pins.push(pin);
        }
        let is_role = documents[entry.document].contains("Role");
        let every = |name: &str| key == name && entry.items().any(|item| item == "*");
        if !compose
            && is_role
            && (every("verbs")
                || (holder == "roleRef" && key == "name" && value == "cluster-admin"))
        {
            let unit = documents[entry.document].clone();
            all.places.entry(unit.clone()).or_default();
            let fact = Fact::Cluster { admin: key == "name", unit };
            marks.push(Mark::new(fact, "cluster", key.as_bytes(), entry.range.clone()));
        }
        let Some(unit) = unit(entry, &documents, compose) else { continue };
        let place = all.places.entry(unit.clone()).or_default();
        place.images += usize::from(key == "image" || (compose && key == "build"));
        let is_socket = ["docker.sock", "containerd.sock", "crio.sock"]
            .iter()
            .any(|socket| value.contains(socket));
        let listed: Vec<String> = entry
            .items()
            .map(|item| item.trim_start_matches("CAP_").to_ascii_uppercase())
            .collect();
        let has = |name: &str| listed.iter().any(|item| item == name);
        let adds = key == "cap_add" || (key == "add" && holder == "capabilities");
        let drops = key == "cap_drop" || (key == "drop" && holder == "capabilities");
        let is_root = matches!(value.split(':').next(), Some("0" | "root"));
        let loose = match key {
            "privileged" if is_on => Some(Loose::Privileged),
            "allowPrivilegeEscalation" if is_on => Some(Loose::Escalation),
            "hostNetwork" | "hostPID" | "hostIPC" if is_on => Some(Loose::Host),
            "network_mode" | "pid" | "ipc" | "userns_mode" if compose && value == "host" => {
                Some(Loose::Host)
            }
            "security_opt" if value.contains("unconfined") || value.contains("label:disable") => {
                Some(Loose::Unconfined)
            }
            "runAsUser" if value == "0" => Some(Loose::Root),
            "path" if holder == "hostPath" && value == "/" => Some(Loose::Disk),
            "volumes" | "source" if compose && (value.starts_with("/:") || value == "/") => {
                Some(Loose::Disk)
            }
            "volumes" | "source" | "path" if is_socket => Some(Loose::Socket),
            _ if adds && CAPABILITIES.iter().any(|name| has(name)) => Some(Loose::Capability),
            _ => None,
        };
        if let Some(loose) = loose {
            let what = quote(format!("{key}: {value}").as_bytes());
            let kind = format!("{loose:?} {unit}");
            place.loose.push(match loose {
                Loose::Escalation => "allowPrivilegeEscalation",
                Loose::Root => "runAsUser",
                _ => "",
            });
            let text = what.clone();
            let fact = Fact::Isolation { loose, what, unit, new: false };
            marks.push(Mark::new(fact, &kind, text.as_bytes(), entry.range.clone()));
        }
        let wall = match key {
            "runAsNonRoot" if is_on => Some("runAsNonRoot"),
            "readOnlyRootFilesystem" if is_on => Some("readOnlyRootFilesystem"),
            "read_only" if compose && is_on => Some("read_only"),
            "allowPrivilegeEscalation" if value == "false" => Some("allowPrivilegeEscalation"),
            "runAsUser" if !is_root && !value.is_empty() => Some("runAsUser"),
            "user" if compose && names.len() == 3 && !is_root && !value.is_empty() => Some("user"),
            "security_opt" if value.contains("no-new-privileges") => Some("no-new-privileges"),
            _ if drops && has("ALL") => Some("cap_drop"),
            _ => None,
        };
        if let Some(wall) = wall {
            place.walls.entry(wall).or_default().push(entry.range.clone());
        }
        if compose && key == "ports" && names.len() == 3 && !value.is_empty() {
            for item in entry.items() {
                let local = LOCAL.iter().any(|start| item.starts_with(start));
                let inner = item.rsplit(':').next().unwrap_or(item).to_string();
                if item.contains(':') {
                    let shown = quote(item.as_bytes());
                    place.ports.push((inner, local, entry.range.clone(), shown));
                }
            }
        }
    }
    all
}

impl Containers {
    pub fn has(&self, unit: &str) -> bool {
        self.places.contains_key(unit)
    }
}

pub fn compare(before: &Containers, after: &Containers) -> Vec<Found> {
    let mut found = Vec::new();
    for (name, old) in &before.places {
        let Some(new) = after.places.get(name) else { continue };
        let side = Side::After;
        for (wall, places) in &old.walls {
            let left = new.walls.get(wall).map_or(0, Vec::len);
            let covered = new.loose.contains(wall)
                || (*wall == "runAsUser" && new.walls.contains_key("runAsNonRoot"));
            let gone = old.images.saturating_sub(new.images);
            if left + gone >= places.len() || covered || new.images == 0 && old.images > 0 {
                continue;
            }
            let fact = Fact::WallGone { wall: wall.to_string(), place: name.trim().to_string() };
            found.push(Found { side: Side::Before, fact, range: places[left].clone() });
        }
        for (port, local, range, shown) in &new.ports {
            let same = |one: &&(String, bool, Range<usize>, String)| one.0 == *port;
            let was = old.ports.iter().filter(same).collect::<Vec<_>>();
            let opened = !local && !was.is_empty() && was.iter().all(|one| one.1);
            if opened {
                let fact = Fact::Port { before: was[0].3.clone(), now: shown.clone() };
                found.push(Found { side, fact, range: range.clone() });
            }
        }
    }
    found
}

#[derive(Default)]
pub struct Image {
    from: Option<Range<usize>>,
    user: Option<String>,
    is_safe: bool,
    pub pins: Vec<Pin>,
}

pub fn dockerfile(text: &str, lines: &[Range<usize>]) -> Image {
    let mut image_read = Image::default();
    let mut stages: HashMap<String, (Option<String>, bool)> = HashMap::new();
    let mut current = String::new();
    for range in lines {
        let line = &text[range.clone()];
        let mut words = line.split_whitespace();
        let order = words.next().unwrap_or_default().to_ascii_uppercase();
        match &order[..] {
            "FROM" => {
                let words: Vec<_> = words.filter(|word| !word.starts_with("--")).collect();
                let base = words.first().copied().unwrap_or_default();
                let parent = stages.get(&base.to_ascii_lowercase());
                let safe = ["nonroot", "rootless", "unprivileged"];
                image_read.is_safe = safe.iter().any(|word| base.contains(word))
                    || parent.is_some_and(|parent| parent.1);
                image_read.user = parent.and_then(|parent| parent.0.clone());
                if parent.is_none() {
                    image_read.pins.extend(image(base, range));
                }
                let name = match words[..] {
                    [_, word, name, ..] if word.eq_ignore_ascii_case("as") => name,
                    _ => "",
                };
                current = name.to_ascii_lowercase();
                let stage = (image_read.user.clone(), image_read.is_safe);
                stages.insert(current.clone(), stage);
                image_read.from = Some(range.clone());
            }
            "USER" => {
                image_read.user = words.next().map(str::to_string);
                if let Some(stage) = stages.get_mut(&current) {
                    stage.0.clone_from(&image_read.user);
                }
            }
            "ENTRYPOINT" | "CMD" => {
                let drops = ["gosu", "su-exec", "setpriv", "runuser", "s6-setuidgid"];
                image_read.is_safe |= drops.iter().any(|name| line.contains(name));
            }
            _ => {}
        }
    }
    image_read
}

pub fn lost_user(before: &Image, after: &Image) -> Option<Found> {
    let is_root = |user: &Option<String>| match user.as_deref() {
        None => true,
        Some(user) => matches!(user.split(':').next(), Some("root" | "0")),
    };
    let from = after.from.clone()?;
    if is_root(&before.user) || !is_root(&after.user) || after.is_safe {
        return None;
    }
    let user = quote(before.user.as_deref().unwrap_or_default().as_bytes());
    Some(Found { side: Side::After, fact: Fact::RootUser { before: user }, range: from })
}
