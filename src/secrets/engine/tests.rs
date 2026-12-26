use std::time::Duration;

use super::*;
use crate::content::{Content, RepoPath};

fn soon() -> Instant {
    Instant::now() + Duration::from_secs(60)
}

fn version(path: &str, text: &[u8]) -> Arc<Version> {
    let content = Arc::new(Content::new(text.to_vec()));
    Arc::new(Version { path: RepoPath::new(path), symlink: false, content })
}

#[test]
fn every_rule_is_understood() {
    let engine = Engine::new(RULES).unwrap();
    assert!(engine.rules.len() > 500);
    for rule in &engine.rules {
        for wide in [false, true] {
            for pattern in rule.pattern.iter().chain(&rule.path) {
                assert!(pattern.regex(wide).is_some(), "{} {pattern:?}", rule.id);
            }
        }
        if let Some(filter) = &rule.filter {
            assert!(Program::new(filter).is_some_and(|filter| filter.is_whole()), "{}", rule.id);
        }
    }
    assert!(engine.filter.is_whole());
}

#[test]
fn the_official_cases_find_what_they_must() {
    let engine = Engine::new(RULES).unwrap();
    let cases = include_str!("../../../tests/data/cases.jsonl");
    let mut wrong = Vec::new();
    for (index, case) in cases.lines().enumerate() {
        let case: Value = serde_json::from_str(case).unwrap();
        let text: String = case["text"].as_str().unwrap().chars().rev().collect();
        let version = version(case["path"].as_str().unwrap(), text.as_bytes());
        let mut found: Vec<_> =
            engine.hits(&version, soon()).into_iter().map(|hit| hit.kind).collect();
        let rules = case["rules"].as_array().unwrap().iter().filter_map(Value::as_str);
        let mut rules: Vec<_> =
            rules.map(|rule| rule.split('.').next().unwrap().to_string()).collect();
        found.sort();
        rules.sort();
        if found != rules {
            wrong.push((index + 1, rules, found));
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
    assert!(cases.lines().count() > 1500);
}

fn token(number: usize) -> String {
    let mut seed = number as u64 + 0x5eed;
    let letters = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789";
    let next = |_| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        char::from(letters[(seed >> 20) as usize % letters.len()])
    };
    let made: String = (0..56).map(next).collect();
    format!("{}{}", "gh", "p_") + &made[20..]
}

#[test]
fn many_keys_in_one_line_are_all_found() {
    let keys: Vec<_> = (0..3000).map(|number| format!("'{}'", token(number))).collect();
    let version = version("a.js", format!("k = [{}]\n", keys.join(",")).as_bytes());
    let hits = Engine::new(RULES).unwrap().hits(&version, soon());
    assert_eq!(hits.iter().filter(|hit| hit.kind == "github-pat").count(), keys.len());
}

#[test]
fn a_file_that_takes_too_long_stops_in_the_middle() {
    let text = (0..200_000).map(|number| format!("key = '{}'\n", token(number)));
    let long = version("a.js", text.collect::<String>().as_bytes());
    let start = Instant::now();
    let found = scan(&[long], start + Duration::from_millis(300));
    assert!(matches!(found, Err(Problem::Slow)));
    assert!(start.elapsed() < Duration::from_secs(20), "{:?}", start.elapsed());
}

#[test]
fn the_same_key_in_plain_and_encoded_has_its_own_place() {
    let key = token(7);
    let escaped: String = key.bytes().map(|byte| format!("\\u{byte:04x}")).collect();
    let version = version("a.js", format!("'ñ' '{key}'\n'{escaped}'\n").as_bytes());
    let hits = Engine::new(RULES).unwrap().hits(&version, soon());
    let found: Vec<_> = hits.iter().map(|hit| (hit.lines.unwrap(), hit.decoded)).collect();
    assert_eq!(found, [([1, 7, 1, 46], false), ([2, 2, 2, 241], true)]);
}

mod betterleaks {
    use std::collections::BTreeMap;
    use std::io::Write;
    use std::path::Path;
    use std::process::{Command, Stdio};
    use std::{env, fs, thread};

    use super::*;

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

    type Found = BTreeMap<(String, Option<[usize; 4]>, bool, bool), usize>;

    fn without(one: &Found, other: &Found) -> Found {
        let left = |key| one[key].saturating_sub(other.get(key).copied().unwrap_or(0));
        one.keys().map(|key| (key.clone(), left(key))).filter(|(_, count)| *count > 0).collect()
    }

    fn send(output: &mut Vec<u8>, index: usize, version: &Version) {
        let path = format!("{index}/{}", neutral_name(version.path.as_bytes()));
        let (bytes, lines) = (version.bytes(), version.line_count());
        writeln!(output, "diff --git a/{path} b/{path}\nnew file mode 100644").unwrap();
        writeln!(output, "--- /dev/null\n+++ b/{path}\n@@ -0,0 +1,{lines} @@").unwrap();
        for line in bytes.split_inclusive(|byte| *byte == b'\n') {
            output.push(b'+');
            output.extend(line);
        }
        if !bytes.ends_with(b"\n") {
            output.extend(b"\n\\ No newline at end of file\n");
        }
    }

    fn ask(program: &str, versions: &[Arc<Version>]) -> Option<Vec<Found>> {
        let mut sent = Vec::new();
        versions.iter().enumerate().for_each(|(index, one)| send(&mut sent, index, one));
        let mut command = Command::new(program);
        command.args(OPTIONS).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = command.spawn().unwrap();
        let mut input = child.stdin.take().unwrap();
        thread::spawn(move || input.write_all(&sent));
        let out = child.wait_with_output().unwrap().stdout;
        let mut found = vec![Found::new(); versions.len()];
        let mut whole = false;
        for line in out.split(|byte| *byte == b'\n').filter(|line| !line.is_empty()) {
            let record: Value = serde_json::from_slice(line).ok()?;
            whole |= record["scan"]["state"] == "complete";
            let one = &record["finding"];
            let Some(rule) = one["rule_id"].as_str() else { continue };
            let place = &one["location"];
            let number = |name: &str| place[name].as_u64().map(|number| number as usize);
            let column = |name: &str| number(name).unwrap_or(0);
            let lines = number("start_line").map(|line| {
                let last = number("end_line").unwrap_or(line);
                [line, column("start_column"), last, column("end_column")]
            });
            let index: usize = place["path"].as_str()?.split('/').next()?.parse().ok()?;
            let decoded = one.get("encodings").is_some();
            let hit = hit(rule, one["confidence"] == "high", decoded, lines);
            *found[index].entry((hit.kind, hit.lines, hit.sure, hit.decoded)).or_default() += 1;
        }
        whole.then_some(found)
    }

    fn halved(program: &str, versions: &[Arc<Version>]) -> Vec<Found> {
        ask(program, versions).unwrap_or_else(|| {
            assert!(versions.len() > 1, "Betterleaks fails with {:?}", versions[0].path);
            let (one, two) = versions.split_at(versions.len() / 2);
            [halved(program, one), halved(program, two)].concat()
        })
    }

    fn samples(place: &str) -> Vec<Arc<Version>> {
        let mut versions = Vec::new();
        if place.ends_with(".jsonl") {
            for line in fs::read_to_string(place).unwrap().lines() {
                let one: Value = serde_json::from_str(line).unwrap();
                let path = one["path"].as_str().filter(|path| !path.is_empty()).unwrap_or("file");
                versions.push(version(path, one["input"].as_str().unwrap().as_bytes()));
            }
        } else {
            let list = Command::new("git").args(["-C", place, "ls-files", "-z"]).output();
            for path in String::from_utf8(list.unwrap().stdout).unwrap().split('\0') {
                let file = Path::new(place).join(path);
                let kept = file
                    .symlink_metadata()
                    .is_ok_and(|data| data.is_file() && data.len() < 5 << 20);
                if kept {
                    versions.push(version(path, &fs::read(file).unwrap()));
                }
            }
        }
        versions.retain(|version| !version.bytes().is_empty());
        versions
    }

    #[test]
    #[ignore = "compares with the program in STARDOME_BETTERLEAKS over STARDOME_SAMPLES"]
    fn finds_nothing_that_the_engine_does_not() {
        let program = env::var("STARDOME_BETTERLEAKS").unwrap();
        let (mut lost, mut total) = (0, 0);
        for place in env::var("STARDOME_SAMPLES").unwrap().split(',') {
            let versions = samples(place);
            let theirs = halved(&program, &versions);
            let start = Instant::now();
            let ours = scan(&versions, start + Duration::from_secs(900)).unwrap();
            let time = start.elapsed();
            let (mut same, mut fewer, mut more) = (0, 0, 0);
            for ((version, theirs), ours) in versions.iter().zip(&theirs).zip(&ours) {
                let mut found = Found::new();
                for hit in ours {
                    let key = (hit.kind.clone(), hit.lines, hit.sure, hit.decoded);
                    *found.entry(key).or_default() += 1;
                }
                let (missing, extra) = (without(theirs, &found), without(&found, theirs));
                for (sign, list) in [('-', &missing), ('+', &extra)] {
                    for (kind, lines, ..) in list.keys() {
                        println!("{sign} {} {kind} {lines:?}", version.path.shown());
                    }
                }
                fewer += missing.values().sum::<usize>();
                more += extra.values().sum::<usize>();
                same += theirs.values().sum::<usize>() - missing.values().sum::<usize>();
            }
            println!("{place}: {same} the same, {fewer} lost, {more} more, {time:?}");
            lost += fewer;
            total += same;
        }
        assert!(lost == 0 && total > 0);
    }
}
