use std::collections::BTreeMap;
use std::env;
use std::path::Path;
use std::process::Command;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use serde_json::Value;
use serde_json::value::RawValue;

use super::{CRATES, NPM, PACKAGIST, PYPI, calendar};
use crate::programs::{self, Fault};

const MOST_ASKED: usize = 200;
const AT_ONCE: usize = 6;
const LARGEST: usize = 32 << 20;
const ALL: Duration = Duration::from_secs(60);
const SPARE: Duration = Duration::from_secs(5);
const LONGEST_NAME: usize = 214;
const COULD_NOT_CONNECT: [i32; 4] = [5, 6, 7, 28];

pub type Asked = (&'static str, String);

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Trouble {
    NoCurl,
    NoConnection,
    Busy,
    Odd,
    TooLarge,
    TooMany,
    Slow,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    Withdrawn,
    PointsToNear,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Found {
    Nothing,
    Undated,
    Since(u64, Option<Mark>),
    Unknown(Trouble),
}

impl Found {
    pub fn is_told(&self) -> bool {
        !matches!(self, Self::Unknown(_))
    }
}

pub struct Client<'a> {
    pub curl: Option<&'a Path>,
    pub address: Option<&'a str>,
}

pub fn is_name(ecosystem: &str, name: &str) -> bool {
    let part = |part: &str, more: &str| {
        part.starts_with(|c: char| c.is_ascii_alphanumeric())
            && part.chars().all(|c| c.is_ascii_alphanumeric() || more.contains(c))
    };
    let whole = match (ecosystem, name.split_once('/')) {
        (NPM, Some((scope, name))) => {
            scope.strip_prefix('@').is_some_and(|scope| part(scope, "-_.")) && part(name, "-_.")
        }
        (PACKAGIST, Some((vendor, name))) => part(vendor, "-_.") && part(name, "-_."),
        (NPM | PYPI, None) => part(name, "-_."),
        (CRATES, None) => part(name, "-_"),
        _ => false,
    };
    whole && name.len() <= LONGEST_NAME
}

fn page((ecosystem, name): &Asked) -> String {
    match *ecosystem {
        PYPI => format!("simple/{name}/"),
        PACKAGIST => format!("p2/{name}.json"),
        CRATES => {
            let name = name.to_lowercase();
            match name.len() {
                1 | 2 => format!("{}/{name}", name.len()),
                3 => format!("3/{}/{name}", &name[..1]),
                _ => format!("{}/{}/{name}", &name[..2], &name[2..4]),
            }
        }
        _ => name.replacen('/', "%2F", 1),
    }
}

pub fn host(ecosystem: &str) -> &'static str {
    match ecosystem {
        PYPI => "pypi.org",
        CRATES => "index.crates.io",
        PACKAGIST => "repo.packagist.org",
        _ => "registry.npmjs.org",
    }
}

fn well_known(ecosystem: &'static str) -> Asked {
    let name = match ecosystem {
        PYPI => "six",
        CRATES => "cfg-if",
        PACKAGIST => "psr/log",
        _ => "isarray",
    };
    (ecosystem, name.to_string())
}

impl Client<'_> {
    pub fn ask(&self, asked: &[Asked], deadline: Instant) -> BTreeMap<Asked, Found> {
        let now = Instant::now();
        let deadline = (now + ALL).min(deadline.checked_sub(SPARE).unwrap_or(now));
        let mut found = self.ask_all(&asked[..asked.len().min(MOST_ASKED)], deadline);
        let left = asked.iter().skip(MOST_ASKED).cloned();
        found.extend(left.map(|one| (one, Found::Unknown(Trouble::TooMany))));
        let absent = |ecosystem: &&str| {
            found.iter().any(|(one, found)| one.0 == *ecosystem && *found == Found::Nothing)
        };
        let doubtful = [NPM, PYPI, CRATES, PACKAGIST].into_iter().filter(absent);
        let checks: Vec<_> = doubtful.map(well_known).collect();
        for ((ecosystem, _), answer) in self.ask_all(&checks, deadline) {
            if !matches!(answer, Found::Since(..)) {
                let wrong = found
                    .iter_mut()
                    .filter(|(one, found)| one.0 == ecosystem && **found == Found::Nothing);
                wrong.for_each(|(_, found)| *found = Found::Unknown(Trouble::Odd));
            }
        }
        found
    }

    fn ask_all(&self, asked: &[Asked], deadline: Instant) -> BTreeMap<Asked, Found> {
        let found = Mutex::new(BTreeMap::new());
        let stopped = Mutex::new(BTreeMap::<&str, Trouble>::new());
        let turn = AtomicUsize::new(0);
        let work = || {
            while let Some(one) = asked.get(turn.fetch_add(1, Ordering::Relaxed)) {
                let known = stopped.lock().ok().and_then(|all| all.get(one.0).cloned());
                let answer = known.map_or_else(|| self.look_up(one, deadline), Found::Unknown);
                if let Found::Unknown(why @ (Trouble::NoConnection | Trouble::Busy)) = &answer
                    && let Ok(mut stopped) = stopped.lock()
                {
                    stopped.insert(one.0, why.clone());
                }
                if let Ok(mut found) = found.lock() {
                    found.insert(one.clone(), answer);
                }
            }
        };
        thread::scope(|scope| {
            for _ in 1..AT_ONCE.min(asked.len()) {
                scope.spawn(work);
            }
            work();
        });
        found.into_inner().unwrap_or_default()
    }

    fn look_up(&self, asked: &Asked, deadline: Instant) -> Found {
        let Some(curl) = self.curl else { return Found::Unknown(Trouble::NoCurl) };
        if Instant::now() >= deadline {
            return Found::Unknown(Trouble::Slow);
        }
        let (scheme, host) = match self.address {
            Some(address) => ("=http", format!("{address}/{}", asked.0)),
            None => ("=https", format!("https://{}", host(asked.0))),
        };
        let mut command = Command::new(curl);
        command.args(["-q", "--silent", "--globoff", "--path-as-is", "--tlsv1.2"]);
        command.args(["--proto", scheme, "--user-agent", "stardome"]);
        command.args(["--connect-timeout", "5", "--max-time", "20", "--max-filesize"]);
        command.arg(LARGEST.to_string()).args(["--write-out", "\\n%{http_code}"]);
        if asked.0 == PYPI {
            command.args(["--header", "Accept: application/vnd.pypi.simple.v1+json"]);
        }
        command.arg(format!("{host}/{}", page(asked))).current_dir(env::temp_dir());
        let answer = match programs::run(command, LARGEST + 16, deadline) {
            Ok(answer) => answer,
            Err(Fault::Start(_)) => return Found::Unknown(Trouble::NoCurl),
            Err(Fault::Endless) => return Found::Unknown(Trouble::TooLarge),
            Err(_) => return Found::Unknown(Trouble::Slow),
        };
        let end = answer.out.iter().rposition(|byte| *byte == b'\n').unwrap_or(0);
        let (body, status) = answer.out.split_at(end);
        match (answer.code, status.trim_ascii()) {
            (Some(0), b"200") => read(asked, body),
            (Some(0), b"404") => Found::Nothing,
            (Some(0), b"429") => Found::Unknown(Trouble::Busy),
            (Some(63), _) => Found::Unknown(Trouble::TooLarge),
            (Some(code), _) if COULD_NOT_CONNECT.contains(&code) => {
                Found::Unknown(Trouble::NoConnection)
            }
            _ => Found::Unknown(Trouble::Odd),
        }
    }
}

fn read(asked: &Asked, body: &[u8]) -> Found {
    let known = match asked.0 {
        CRATES => crates(&asked.1, body).map(|day| Found::Since(day, None)),
        PYPI => python(&asked.1, body).map(|day| Found::Since(day, None)),
        PACKAGIST => packagist(&asked.1, body),
        _ => npm(&asked.1, body),
    };
    known.unwrap_or(Found::Unknown(Trouble::Odd))
}

type Fields<'a> = BTreeMap<String, &'a RawValue>;

fn field(fields: &Fields, name: &str) -> Option<Value> {
    serde_json::from_str(fields.get(name)?.get()).ok()
}

fn earliest<'a>(dates: impl Iterator<Item = &'a Value>) -> Option<u64> {
    dates.filter_map(|date| calendar::days(date.as_str()?)).min()
}

fn npm(name: &str, body: &[u8]) -> Option<Found> {
    let fields: Fields = serde_json::from_slice(body).ok()?;
    let is_it = field(&fields, "name")?.as_str()?.eq_ignore_ascii_case(name);
    let versions = fields.get("versions")?;
    let time = field(&fields, "time").filter(|_| is_it)?;
    let since = earliest([&time["created"]].into_iter())?;
    let latest = field(&fields, "dist-tags").unwrap_or_default();
    let latest = latest["latest"].as_str().unwrap_or_default();
    let versions: Fields = serde_json::from_str(versions.get()).unwrap_or_default();
    let latest = (latest, field(&versions, latest).unwrap_or_default());
    Some(Found::Since(since, mark(name, latest)))
}

fn mark(name: &str, (version, latest): (&str, Value)) -> Option<Mark> {
    let is_held = version.starts_with("0.0.") && version.contains("-security");
    if is_held && latest["repository"].to_string().contains("npm/security-holder") {
        return Some(Mark::Withdrawn);
    }
    let near = super::similar::near(NPM, name)?;
    let notice = latest["deprecated"].as_str()?.to_lowercase();
    let is_word = |c: char| c.is_ascii_alphanumeric() || "-_@/".contains(c);
    let mut words = notice.split(|c| !is_word(c));
    if notice.contains("typosquat") {
        Some(Mark::Withdrawn)
    } else {
        words.any(|word| word == near).then_some(Mark::PointsToNear)
    }
}

fn python(name: &str, body: &[u8]) -> Option<u64> {
    let fields: Fields = serde_json::from_slice(body).ok()?;
    let is_it = crate::dependencies::same_name(PYPI, field(&fields, "name")?.as_str()?, name);
    let files = field(&fields, "files").filter(|_| is_it)?;
    earliest(files.as_array()?.iter().map(|file| &file["upload-time"]))
}

fn crates(name: &str, body: &[u8]) -> Option<u64> {
    let lines = str::from_utf8(body).ok()?.lines().filter(|line| !line.trim().is_empty());
    let mut dates = Vec::new();
    for line in lines {
        let fields: Fields = serde_json::from_str(line).ok()?;
        let is_it = field(&fields, "name")?.as_str()?.eq_ignore_ascii_case(name);
        dates.push(field(&fields, "pubtime").filter(|_| is_it)?);
    }
    earliest(dates.iter())
}

fn packagist(name: &str, body: &[u8]) -> Option<Found> {
    let fields: Fields = serde_json::from_slice(body).ok()?;
    let packages = field(&fields, "packages")?;
    let versions = packages[name].as_array()?;
    if versions.is_empty() {
        return Some(Found::Undated);
    }
    let since = earliest(versions.iter().map(|one| &one["published-time"]))?;
    Some(Found::Since(since, None))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_usual_name_makes_an_address() {
        let of = |ecosystem, name: &str| page(&(ecosystem, name.to_string()));
        assert_eq!(of(NPM, "@types/node"), "@types%2Fnode");
        assert_eq!(of(PYPI, "flask-cors"), "simple/flask-cors/");
        assert_eq!(of(PACKAGIST, "psr/log"), "p2/psr/log.json");
        for (name, page) in
            [("a", "1/a"), ("ab", "2/ab"), ("Abc", "3/a/abc"), ("serde_json", "se/rd/serde_json")]
        {
            assert_eq!(of(CRATES, name), page);
        }
        let names =
            [(NPM, "a"), (NPM, "@s/a.b"), (PYPI, "a-b"), (CRATES, "a_b"), (PACKAGIST, "a/b")];
        assert!(names.iter().all(|(ecosystem, name)| is_name(ecosystem, name)));
        let long = "a".repeat(LONGEST_NAME + 1);
        for odd in ["", "..", "../a", "a/b", "a b", "a?b", "a#b", "a%2f", "@s/../a", "aé", &long] {
            assert!(!is_name(NPM, odd), "{odd}");
        }
        assert!(!is_name(PACKAGIST, "../b") && !is_name(PACKAGIST, "a/b/c"));
        assert!(!is_name(PYPI, "@s/a") && !is_name(CRATES, "a.b"));
    }

    #[test]
    fn an_answer_counts_only_if_it_is_about_the_package() {
        let of = |ecosystem, name: &str, body: &str| {
            read(&(ecosystem, name.to_string()), body.as_bytes())
        };
        let odd = Found::Unknown(Trouble::Odd);
        let npm = r#"{"name": "a", "readme": "\"time\":{}", "versions": {"1.0.0": {"time":
            {"created": "2001-01-01"}}}, "time": {"created": "1970-01-11T00:00:00.000Z"}}"#;
        assert_eq!(of(NPM, "a", npm), Found::Since(10, None));
        assert_eq!(of(NPM, "b", npm), odd);
        let gone = r#"{"name": "a", "time": {"created": "1970-01-11", "unpublished": {}}}"#;
        assert_eq!(of(NPM, "a", gone), odd);
        let python = r#"{"name": "A.b", "files": [{"upload-time": "1970-02-01T00:00:00Z"},
            {"upload-time": "1970-01-02T00:00:00Z"}]}"#;
        assert_eq!(of(PYPI, "a-b", python), Found::Since(1, None));
        assert_eq!(of(PYPI, "a-b", r#"{"name": "a-b", "files": []}"#), odd);
        let crates = "{\"name\":\"a\",\"pubtime\":\"1970-01-03T00:00:00Z\"}\n\
            {\"name\":\"a\",\"pubtime\":\"1970-01-02T00:00:00Z\"}\n";
        assert_eq!(of(CRATES, "a", crates), Found::Since(1, None));
        assert_eq!(of(CRATES, "a", "{\"name\":\"a\"}\n"), odd);
        let packagist = r#"{"packages": {"a/b": [{"published-time": "1970-01-02T00:00:00+00:00",
            "time": "1970-01-01"}, {}]}}"#;
        assert_eq!(of(PACKAGIST, "a/b", packagist), Found::Since(1, None));
        assert_eq!(of(PACKAGIST, "a/c", packagist), odd);
        assert_eq!(of(PACKAGIST, "a/b", r#"{"packages": {"a/b": []}}"#), Found::Undated);
        assert_eq!(of(PACKAGIST, "a/b", r#"{"packages": []}"#), odd);
        for body in ["", "<html>", "null", "[]", "{}"] {
            for ecosystem in [NPM, PYPI, CRATES, PACKAGIST] {
                assert_eq!(of(ecosystem, "a", body), odd, "{ecosystem} {body}");
            }
        }
    }

    #[test]
    fn npm_tells_which_packages_it_withdrew() {
        let of = |name: &str, version: &str, latest: Value| {
            let body = serde_json::json!({"name": name, "dist-tags": {"latest": version},
                "versions": {version: latest}, "time": {"created": "1970-01-11"}});
            match read(&(NPM, name.to_string()), body.to_string().as_bytes()) {
                Found::Since(10, mark) => mark,
                other => panic!("{other:?}"),
            }
        };
        let held = serde_json::json!({"repository": {"url": "git+https://github.com/npm/security-holder.git"}});
        let says = |text: &str| serde_json::json!({"deprecated": text});
        assert_eq!(of("crossenv", "0.0.2-security", held.clone()), Some(Mark::Withdrawn));
        assert_eq!(of("crossenv", "7.0.0", held), None);
        assert_eq!(of("crossenv", "0.0.2-security", Value::Null), None);
        let text = "This is a typosquat on the popular Lodash package.";
        assert_eq!(of("loadsh", "0.0.4", says(text)), Some(Mark::Withdrawn));
        assert_eq!(of("loadsh", "1.0.0", says("Use 'lodash' instead")), Some(Mark::PointsToNear));
        for text in ["No longer supported", "Use lodash-es", ""] {
            assert_eq!(of("loadsh", "1.0.0", says(text)), None, "{text}");
        }
        assert_eq!(of("some-thing", "1.0.0", says("typosquat")), None);
        assert_eq!(of("loadsh", "1.0.0", serde_json::json!({"deprecated": false})), None);
    }
}
