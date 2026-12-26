use serde_json::json;

use super::*;
use crate::content::{Content, File, RepoPath};

fn version(path: &str, text: &[u8]) -> Arc<Version> {
    let content = Arc::new(Content::new(text.to_vec()));
    Arc::new(Version { path: RepoPath::new(path), symlink: false, content })
}

fn found(path: &str, line: usize) -> Value {
    json!({"finding": {
        "rule_id": "github-pat",
        "confidence": "high",
        "match": {"value": "x"},
        "location": {
            "path": path, "start_line": line, "start_column": 1, "end_line": line, "end_column": 2,
        },
    }})
}

fn scan(bytes: usize, count: usize) -> Value {
    json!({"scan": {
        "state": "complete",
        "betterleaks_version": VERSION,
        "bytes_scanned": bytes,
        "num_findings": count,
    }})
}

fn lines(records: &[Value]) -> Vec<u8> {
    records.iter().flat_map(|record| format!("{record}\n").into_bytes()).collect()
}

#[test]
fn the_whole_file_is_sent_whatever_it_has() {
    let sent = |text: &[u8]| {
        let mut output = Vec::new();
        send(&mut output, 7, &version("a b\n\"/ñ.JS", text)).unwrap();
        String::from_utf8(output).unwrap()
    };
    let head = "diff --git a/7/file.js b/7/file.js\nnew file mode 100644\n--- /dev/null\n\
        +++ b/7/file.js\n";
    assert_eq!(sent(b"a\r\n@@ -1 +1 @@\n"), format!("{head}@@ -0,0 +1,2 @@\n+a\r\n+@@ -1 +1 @@\n"));
    let open = "@@ -0,0 +1,2 @@\n+\n+diff --git a/x b/x\n\\ No newline at end of file\n";
    assert_eq!(sent(b"\ndiff --git a/x b/x"), format!("{head}{open}"));
}

#[test]
fn no_name_makes_a_file_be_skipped() {
    let names = [
        ("node_modules/a.js", "file.js"),
        ("gitleaks.toml", "file.toml"),
        ("package-lock.json", "file.json"),
        ("jquery.min.js", "file.js"),
        ("go.sum", "file.sum"),
        ("logo.SVG", "file"),
        (".env", "file.env"),
        ("Makefile", "file"),
        ("a.b c", "file"),
        ("x/.coveralls.yml", ".coveralls.yml"),
        ("NuGet.Config", "nuget.config"),
        ("store.p12", "file.p12"),
    ];
    for (path, name) in names {
        assert_eq!(neutral_name(path.as_bytes()), name, "{path}");
    }
}

#[test]
fn an_answer_that_does_not_fit_is_not_trusted() {
    let versions = [version("a", b"abc\n"), version("b", b"de\n")];
    let good = lines(&[found("1/file", 1), scan(7, 1)]);
    let hits = read(&good, &versions).unwrap();
    assert_eq!(hits.iter().map(Vec::len).collect::<Vec<_>>(), [0, 1]);
    let mut stopped = scan(7, 1);
    stopped["scan"]["state"] = "incomplete".into();
    let mut other = scan(7, 1);
    other["scan"]["betterleaks_version"] = "2.0.4".into();
    let mut strange = found("1/file", 1);
    strange["finding"]["rule_id"] = "\u{1b}[2J".into();
    let bad = [
        Vec::new(),
        b"no soy json\n".to_vec(),
        b"{}\n".to_vec(),
        good[..good.len() - 5].to_vec(),
        lines(&[found("1/file", 1)]),
        lines(&[scan(7, 1)]),
        lines(&[found("1/file", 1), scan(4, 1)]),
        lines(&[found("2/file", 1), scan(7, 1)]),
        lines(&[found("../file", 1), scan(7, 1)]),
        lines(&[found("1/file", 1), stopped]),
        lines(&[found("1/file", 1), other]),
        lines(&[strange, scan(7, 1)]),
        lines(&[scan(7, 1), found("1/file", 1)]),
    ];
    for output in bad {
        assert!(read(&output, &versions).is_none(), "{}", String::from_utf8_lossy(&output));
    }
}

#[test]
fn a_place_left_out_does_not_hide_the_other_findings() {
    let versions = [version("a", b"abc\nde\n"), version("b", b"fgh\n")];
    let secrets = Secrets::new(Lang::En);
    for (left_out, lines, shown) in [
        (&["end_column"][..], Some([1, 1, 2, 0]), Some(0..4)),
        (&["start_column"], Some([1, 0, 2, 2]), Some(0..6)),
        (&["start_column", "end_column"], Some([1, 0, 2, 0]), Some(0..4)),
        (&["end_line"], Some([1, 1, 1, 2]), Some(0..2)),
        (&["start_line", "start_column", "end_line", "end_column"], None, None),
    ] {
        let mut odd = found("0/file", 1);
        let place = &mut odd["finding"]["location"];
        place["end_line"] = 2.into();
        for name in left_out {
            place.as_object_mut().unwrap().remove(*name);
        }
        let mut hits = read(&self::lines(&[odd, found("1/file", 1), scan(11, 2)]), &versions)
            .unwrap_or_else(|| panic!("{left_out:?}"));
        assert_eq!((hits[0].len(), hits[1].len()), (1, 1), "{left_out:?}");
        assert_eq!(hits[0][0].lines, lines, "{left_out:?}");
        let mut hit = hits[0].remove(0);
        grade(&mut hit, &versions[0]);
        assert_eq!(secrets.finding(&versions[0], hit).location.range, shown, "{left_out:?}");
    }
}

#[test]
fn a_fallback_value_is_sent_as_an_assignment() {
    let sent = |line: &str| {
        let version = version("a.js", format!("x\n{line}\n").as_bytes());
        fallback::rewritten(&version).map(|(text, places)| {
            let shown = |place: &fallback::Lines| {
                assert_eq!((place[0], place[2]), (2, 2));
                line[place[1] - 1..place[3]].to_string()
            };
            let text = String::from_utf8(text.bytes().to_vec()).unwrap();
            (text, places.iter().map(shown).collect::<Vec<_>>())
        })
    };
    let cases = [
        ("const API_KEY = process.env.MY_KEY || \"abcd1234\";", &["API_KEY", "MY_KEY"][..]),
        ("f(process.env.MY_KEY ?? 'abcd1234')", &["MY_KEY"]),
        ("let k = store.get('my-key') || `abcd1234`", &["k", "key"]),
        ("config.key ||= 'abcd1234'", &["key"]),
        ("KEY = os.getenv(\"KEY\") or \"abcd1234\"", &["KEY"]),
        ("ñ -e KEY=\"${MY_KEY:-abcd1234}\"", &["MY_KEY"]),
        (": ${MY_KEY:='abcd1234'}", &["MY_KEY"]),
    ];
    for (line, names) in cases {
        let (text, places) = sent(line).unwrap_or_else(|| panic!("{line}"));
        let expected: String = names.iter().map(|n| format!("{n} = \"abcd1234\"\n")).collect();
        assert_eq!(text, expected, "{line}");
        assert!(places.iter().all(|place| place == "abcd1234"), "{line} {places:?}");
    }
    for line in [
        "a || b",
        "a || \"short\"",
        "a || \"two words\"",
        "a || \"never closed",
        "x := \"abcd1234\"",
        "${A:-$HOME_OTHER",
        "|| \"abcd1234\"",
    ] {
        assert!(sent(line).is_none(), "{line}");
    }
}

#[test]
fn keys_that_betterleaks_misses_are_found() {
    let kinds = |line: &str| -> Vec<String> {
        let hits = shapes::find(&version("a", format!("x\n{line}\n").as_bytes()));
        assert!(hits.iter().all(|hit| hit.lines.is_some_and(|lines| lines[0] == 2)));
        hits.into_iter().map(|hit| hit.kind).collect()
    };
    let hex = "e8ae17c05b3d9f2a".repeat(2);
    let bot = format!("{}:AA{}", 155_812_345, "Gc4_xR7-pQ2mZ8vB1nK5tW9yL3sD6fH0j");
    let long: String = "AQXd7-kLmN0pQrStUvWxYz123456_".repeat(6);
    let found = [
        (format!("const API_KEY = process.env.API_KEY || \"{hex}\";"), "hex-key"),
        (format!("let apiKey = \"{hex}\""), "hex-key"),
        (format!("JWT_KEY=0x{hex}"), "hex-key"),
        (format!("MUSIC_KEY=${{MUSIC_KEY:-{hex}}}"), "hex-key"),
        (format!("const token = '{bot}';"), "telegram-bot-token"),
        (format!("https://api.telegram.org/bot{bot}/getMe"), "telegram-bot-token"),
        (format!("f(1, token='{long}')"), "long-token"),
        ("\"Host=db;Username=a;Password=k4tz-9Qe2\"".to_string(), "connection-password"),
    ];
    for (line, kind) in &found {
        assert_eq!(kinds(line), [*kind], "{line}");
    }
    let fine = [
        format!("\"private_key_id\": \"{hex}\""),
        format!("commit = \"{hex}\""),
        format!("key: \"{hex}\""),
        format!("TOKEN_ADDRESS=0x{hex}"),
        format!("cacheKey = '{hex}'"),
        format!("if token == \"{hex}\""),
        format!("API_KEY = \"{}\"", "0".repeat(32)),
        format!("apiKey: f(\"{hex}\")"),
        format!("data = \"{long}\""),
        "\"Host=db;Password=your_password\"".to_string(),
        "\"Host=db;Password=${DB_PASSWORD}\"".to_string(),
        "a;password=k4tz-9Qe2".to_string(),
    ];
    for line in &fine {
        assert!(kinds(line).is_empty(), "{line}");
    }
}

#[test]
fn a_random_value_with_a_telling_name_is_found() {
    let kinds = |line: &str| -> Vec<String> {
        shapes::find(&version("a", line.as_bytes())).into_iter().map(|hit| hit.kind).collect()
    };
    for line in [
        "PROXY_PASS = 'qk3m9ZtL2xV7bN4w'",
        "SECRET_KEY = 'd8^av1w=8c%4bZ2#nesf6=_1k7r#r'",
        "      APP_KEY: base64:6qEq8Zr2T/7bN+w4Lk9sX1cV5mH3dY2Q==",
        "SECRET_KEY = 'django-insecure-(av1w=8c%4bZ2#nesf6=_1k7r#r'",
        "SECRET_KEY = '(t_@2%*#-r)ia2&v-owr@5z9dg_7t4'",
        "SECRET_KEY = '(t_@2%*#-r)4&v-9z#7*kqzvbnmxwrt-1%c$8!a_3'",
        "PUSHER_KEY=25e2f7a90b1c8d3e4f56 # the key",
    ] {
        assert_eq!(kinds(line), ["random-key"], "{line}");
    }
    for line in [
        "password = load(\"qk3m9ZtL2xV7bN4w\")",
        "name = 'qk3m9ZtL2xV7bN4w'",
        "key = 'qk3m9ZtL2xV7bN4w'",
        "TOKEN_URL='https://a.b/9ZtL2xV7bN4wqk3m'",
        "PASSWORD=${qk3m9ZtL2xV7bN4w}",
        "password: ENC[AES256_GCM,data:qk3m9ZtL2xV7bN4w==,iv:6qEq8Zr2T7bN=,type:str]",
        "API_KEY = 'sb_publishable_qk3m9ZtL2xV7bN4w_1kR7'",
        "SECRET_NAME = 'my-secret-for-2024-and-2025'",
        "token = qk3m9ZtL2xV7bN4w + other",
        "api_key: \"api_key_for_the_client_1_2\"",
    ] {
        assert!(kinds(line).is_empty(), "{line}");
    }
}

#[test]
fn a_key_with_two_shapes_is_told_once() {
    let line = b"ApiKey = \"&units=metric&appid=60a1f7c93be24d08a5e6172bd94c3f80\"";
    assert_eq!(shapes::find(&version("a.cs", line)).len(), 1);
}

#[test]
fn a_guess_is_graded_by_its_value_and_place() {
    let grade = |path: &str, line: &str, value: &str| {
        let start = line.find(value).unwrap() + 1;
        worth::worth(&version(path, line.as_bytes()), [1, start, 1, start + value.len() - 1])
    };
    let key = "60a1f7c93be24d08a5e6172bd94c3f80";
    let line = format!("X_AUTH_TOKEN = \"{key}\"");
    assert_eq!(grade("src/a.py", &line, key), Worth::Random);
    assert_eq!(grade("src/a.py", &line, &line), Worth::Random);
    for path in ["tests/a.py", ".env.example", "README.md"] {
        assert_eq!(grade(path, &line, key), Worth::Unknown, "{path}");
    }
    for name in ["SENTRY_KEY", "VITE_MAP_KEY", "tokenAddress", "PUBLIC_KEY"] {
        let line = format!("{name} = \"{key}\"");
        assert_eq!(grade("src/a.py", &line, key), Worth::Unknown, "{name}");
    }
    for value in ["changeme", "postgres", "123456", "your_app_password", "admin1", "zk_local_dev"] {
        assert_eq!(grade("a.yml", &format!("PASSWORD: {value}"), value), Worth::Example, "{value}");
    }
    let long = "change-me-to-a-secure-32-char-secret!";
    assert_eq!(grade("a.yml", &format!("jwt_secret: {long}"), long), Worth::Example);
    let sealed = format!("Ag{}", "qk3m9ZtL2xV7bN4w".repeat(20));
    assert_eq!(grade("a.yml", &format!("apikey: {sealed}"), &sealed), Worth::Example);
    let mine = "AdminPassword2024x";
    assert_eq!(grade("a.ts", &format!("password: '{mine}'"), mine), Worth::Unknown);
    let app = "oscwqkzjtrbnmxva";
    assert_eq!(grade("NOTES.md", &format!("SMTP_PASSWORD={app}"), app), Worth::Unknown);
    let url = "postgres://user:password@localhost:5432/a";
    assert_eq!(grade("a.yml", &format!("URL={url}"), url), Worth::Example);
    let url = "mysql://app:Vx7-kQ2_mZ@db.example.net/a";
    assert_eq!(grade("a.yml", &format!("URL={url}"), url), Worth::Unknown);
    assert_eq!(grade("a.yml", "PASSWORD: Admin@123", "Admin@123"), Worth::Example);
    assert_eq!(grade("a.yml", "PASSWORD: Orquidea#77", "Orquidea#77"), Worth::Unknown);
    assert_eq!(grade("a.test.js", "password: 'some62'", "some62"), Worth::Example);
}

#[test]
fn a_key_seen_twice_is_told_once() {
    let hit = |lines, severity| Hit {
        severity: std::cmp::Reverse(severity),
        lines: Some(lines),
        kind: "x".into(),
        sure: true,
        decoded: false,
        worth: Worth::Unknown,
    };
    let places = [[3, 5, 3, 20], [3, 5, 3, 20], [4, 1, 4, 9], [9, 1, 9, 9]];
    let extra = |line, severity| hit([line, 1, line, 30], severity);
    let mut known = vec![hit([4, 2, 4, 6], Severity::High)];
    let more = vec![
        extra(1, Severity::Medium),
        extra(2, Severity::High),
        extra(3, Severity::High),
        extra(4, Severity::Low),
    ];
    add_fallbacks(&mut known, &places, more);
    let told: Vec<_> = known.iter().map(|hit| (hit.lines.unwrap()[0], hit.severity.0)).collect();
    assert_eq!(told, [(4, Severity::High), (3, Severity::High), (9, Severity::Low)]);
}

#[test]
fn an_impossible_place_does_not_lose_the_finding() {
    let secrets = Secrets::new(Lang::Es);
    let version = version("a", "ñandú\nx\n".as_bytes());
    let range = |lines| {
        let severity = std::cmp::Reverse(Severity::High);
        let (kind, worth) = ("x".into(), Worth::Unknown);
        let hit = Hit { severity, lines, kind, sure: true, decoded: false, worth };
        secrets.finding(&version, hit).location.range
    };
    assert_eq!(range(Some([1, 3, 1, 4])), Some(2..4));
    assert_eq!(range(Some([1, 900, 1, 901])), Some(0..7));
    assert_eq!(range(Some([1, 1, 2, 900])), Some(0..9));
    assert_eq!(range(Some([9, 1, 9, 2])), None);
    assert_eq!(range(None), None);
}

#[test]
fn what_cannot_be_read_is_said() {
    let secrets = Secrets::new(Lang::Es);
    let change = Change::new(vec![File::new(None, Some(version("a", b"a\n")))]);
    assert!(secrets.review(&change, Instant::now()).unwrap_err().contains(VERSION));
}

#[cfg(unix)]
mod programs_at_work {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;
    use std::time::Duration;

    use sha2::{Digest, Sha256};
    use tempfile::TempDir;

    use super::super::tool::Release;
    use super::*;
    use crate::scope::hex;

    fn script(folder: &Path, name: &str, body: &str) -> PathBuf {
        let path = folder.join(name);
        fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    fn review(program: PathBuf, limit: Duration) -> Result<Report, String> {
        let secrets = Secrets::new(Lang::Es);
        secrets.program.set(Ok(program)).unwrap();
        let change = Change::new(vec![File::new(None, Some(version("a", b"a\n")))]);
        secrets.review(&change, Instant::now() + limit)
    }

    #[test]
    fn a_slow_program_is_stopped_in_time() {
        let home = TempDir::new().unwrap();
        let mark = home.path().join("pid");
        let body = format!("echo $$ > '{}'\nexec sleep 60", mark.display());
        let start = Instant::now();
        let answer = review(script(home.path(), "slow", &body), Duration::from_millis(500));
        assert!(answer.unwrap_err().contains("tiempo"));
        assert!(start.elapsed() < Duration::from_secs(5));
        let pid = fs::read_to_string(mark).unwrap();
        let alive = Command::new("kill").args(["-0", pid.trim()]).output().unwrap();
        assert!(!alive.status.success());
    }

    #[test]
    fn an_endless_answer_is_cut() {
        let home = TempDir::new().unwrap();
        let answer = review(script(home.path(), "endless", "exec yes"), Duration::from_secs(60));
        assert!(answer.unwrap_err().contains("demasiados"));
    }

    #[test]
    fn an_error_is_told_without_its_text() {
        let home = TempDir::new().unwrap();
        let program = script(home.path(), "broken", "cat; echo CLAVE >&2; exit 1");
        let error = review(program, Duration::from_secs(20)).unwrap_err();
        assert!(error.contains("error") && !error.contains("CLAVE"), "{error}");
    }

    struct Shop {
        home: TempDir,
        toolbox: Toolbox,
    }

    impl Shop {
        fn new() -> Self {
            let home = TempDir::new().unwrap();
            let place = |name: &str| home.path().join(name);
            for name in ["bin", "root", "pack"] {
                fs::create_dir(place(name)).unwrap();
            }
            let program = script(&place("pack"), "betterleaks", &format!("echo {VERSION}"));
            let mut tar = Command::new("tar");
            tar.current_dir(place("pack"));
            assert!(tar.args(["-czf", "../archive", "betterleaks"]).status().unwrap().success());
            script(&place("bin"), "curl", &format!("cat '{}'", place("archive").display()));
            let sum = |path: &Path| {
                let bytes = fs::read(path).unwrap();
                (bytes.len(), &*hex(&Sha256::digest(bytes)).leak())
            };
            let (size, sum_of_archive) = sum(&place("archive"));
            let (program_size, program_sum) = sum(&program);
            let release =
                Release { archive: "x", size, sum: sum_of_archive, program_size, program_sum };
            let toolbox = Toolbox {
                release: Some(release),
                folder: Some(place("data")),
                path: format!("{}:/usr/bin:/bin", place("bin").display()).into(),
                root: place("root"),
            };
            Self { home, toolbox }
        }

        fn ask(&self, answer: Option<&str>) -> (Result<PathBuf, Missing>, String) {
            let (secrets, mut console) = (Secrets::new(Lang::Es), Vec::new());
            let mut answer = answer.map(str::as_bytes);
            let answer = answer.as_mut().map(|answer| answer as &mut dyn BufRead);
            secrets.settle(&self.toolbox, &mut console, answer);
            (secrets.program.into_inner().unwrap(), String::from_utf8(console).unwrap())
        }

        fn saved(&self) -> Vec<String> {
            let Ok(folder) = fs::read_dir(self.home.path().join("data")) else { return Vec::new() };
            folder.map(|entry| entry.unwrap().file_name().into_string().unwrap()).collect()
        }
    }

    #[test]
    fn it_is_downloaded_only_with_permission() {
        let shop = Shop::new();
        let (nobody, console) = shop.ask(None);
        assert_eq!((nobody, console.as_str()), (Err(Missing::Absent), ""));
        for answer in ["", "\n", "n\n", "quizá\n"] {
            let (declined, console) = shop.ask(Some(answer));
            assert_eq!(declined, Err(Missing::Absent));
            assert!(console.contains("¿Descargarlo ahora?") && console.contains("betterleaks"));
        }
        assert!(shop.saved().is_empty());
        let program = shop.ask(Some("Sí\n")).0.unwrap();
        assert_eq!(shop.saved(), [format!("betterleaks-{VERSION}")]);
        assert_eq!(program.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        let (again, console) = shop.ask(None);
        assert_eq!((again, console.as_str()), (Ok(program), ""));
    }

    #[test]
    fn what_is_not_authentic_is_never_used_nor_saved() {
        let mut shop = Shop::new();
        let program = shop.ask(Some("s\n")).0.unwrap();
        fs::write(&program, "#!/bin/sh\necho 2.0.3\n#").unwrap();
        assert_eq!(shop.ask(None).0, Err(Missing::Altered));
        fs::remove_file(&program).unwrap();
        let archive = shop.home.path().join("archive");
        let good = fs::read(&archive).unwrap();
        for bad in [&good[..good.len() / 2], b"", &[good.clone(), b"x".to_vec()].concat()] {
            fs::write(&archive, bad).unwrap();
            assert_eq!(shop.ask(Some("s\n")).0, Err(Missing::WrongSum));
        }
        fs::write(&archive, &good).unwrap();
        let release = shop.toolbox.release.as_mut().unwrap();
        release.program_sum = "0";
        assert_eq!(shop.ask(Some("s\n")).0, Err(Missing::Unpack));
        assert!(shop.saved().is_empty());
    }

    #[test]
    fn a_failed_download_is_explained() {
        let shop = Shop::new();
        script(&shop.home.path().join("bin"), "curl", "exit 6");
        assert_eq!(shop.ask(Some("s\n")).0, Err(Missing::Download(Some(6))));
        fs::write(shop.home.path().join("data"), "").unwrap();
        let archive = shop.home.path().join("archive");
        script(&shop.home.path().join("bin"), "curl", &format!("cat '{}'", archive.display()));
        assert!(matches!(shop.ask(Some("s\n")).0, Err(Missing::Write(_))));
    }

    #[test]
    fn an_installed_one_counts_if_it_is_the_right_version_and_not_from_the_project() {
        let mut shop = Shop::new();
        shop.toolbox.release = None;
        assert_eq!(shop.ask(Some("s\n")).0, Err(Missing::NoBuild));
        let bin = shop.home.path().join("bin");
        script(&bin, "betterleaks", "echo 2.0.2");
        assert_eq!(shop.ask(None).0, Err(Missing::OtherVersion("2.0.2".into())));
        script(&bin, "betterleaks", "exit 1");
        assert_eq!(shop.ask(None).0, Err(Missing::Broken));
        let installed = script(&bin, "betterleaks", &format!("echo {VERSION}"));
        assert_eq!(shop.ask(None).0, Ok(installed));
        shop.toolbox.root = bin;
        assert_eq!(shop.ask(None).0, Err(Missing::NoBuild));
    }
}
