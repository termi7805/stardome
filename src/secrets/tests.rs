use std::sync::Arc;

use super::*;
use crate::content::{Content, File, RepoPath};

fn version(path: &str, text: &[u8]) -> Arc<Version> {
    let content = Arc::new(Content::new(text.to_vec()));
    Arc::new(Version { path: RepoPath::new(path), symlink: false, content })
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
        value: Vec::new(),
        same: String::new(),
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
        let (value, same) = (Vec::new(), String::new());
        let hit = Hit { severity, lines, kind, sure: true, decoded: false, worth, value, same };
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
    assert!(secrets.review(&change, Instant::now()).unwrap_err().contains("tiempo"));
}

fn told(path: &str, text: &str) -> Vec<(usize, String, Severity)> {
    let secrets = Secrets::new(Lang::En);
    let change = Change::new(vec![File::new(None, Some(version(path, text.as_bytes())))]);
    let soon = Instant::now() + std::time::Duration::from_secs(60);
    let report = secrets.review(&change, soon).unwrap();
    assert!(report.unreviewed.is_empty());
    let kept = |finding: Finding| {
        let range = finding.location.range.unwrap();
        let line = text[..range.start].matches('\n').count() + 1;
        (line, finding.detail.split(' ').next().unwrap().to_string(), finding.severity)
    };
    report.findings.into_iter().map(kept).collect()
}

fn kinds(path: &str, text: &str) -> Vec<(usize, String)> {
    told(path, text).into_iter().map(|(line, kind, _)| (line, kind)).collect()
}

fn made(length: usize, seed: u64) -> String {
    let letters = b"ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnpqrstuvwxyz23456789+/";
    let mut seed = seed * 7919 + 0x5eed;
    let next = |_| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        char::from(letters[(seed >> 20) as usize % letters.len()])
    };
    (0..length).map(next).collect()
}

fn plain(length: usize, seed: u64) -> String {
    made(length, seed).replace(['+', '/'], "x")
}

fn marks(kind: &str) -> [String; 2] {
    ["BEGIN", "END"].map(|word| format!("-----{word} {kind}{} KEY-----", "PRIVATE"))
}

#[test]
fn a_private_key_needs_a_body() {
    let [begin, end] = marks("");
    let text = "the service reads this file when it starts, and stops if version 2 is missing";
    let fine = [
        format!("a = \"{begin}\"\n# {text}\nb = \"{begin}\"\n"),
        format!("key = \"{begin}\\nstub\\n{end}\"\n# {text}\n# {text}\nx = \"{end}\"\n"),
        format!("{begin}\n{text}\n{text}\n{end}\n"),
        format!("if text.startswith(\"{begin}\"):\n    {text}\n    check(\"{end}\")\n"),
        format!("{begin}\n{}\n{end}\n", "x".repeat(200)),
    ];
    for text in fine {
        assert_eq!(kinds("src/a.py", &text), [], "{text}");
    }
}

#[test]
fn a_real_private_key_is_found_however_it_is_written() {
    let lines: Vec<_> = (1..5).map(|seed| made(64, seed)).collect();
    let key = |line| vec![(line, "private-key".to_string())];
    for kind in ["", "RSA ", "EC ", "OPENSSH ", "ENCRYPTED "] {
        let [begin, end] = marks(kind);
        let whole = format!("{begin}\n{}\n{end}\n", lines.join("\n"));
        assert_eq!(kinds("src/a", &whole), key(1), "{kind}");
        let escaped = whole.replace('\n', "\\n");
        assert_eq!(kinds("src/a.json", &format!("{{\"k\": \"{escaped}\"}}\n")), key(1), "{kind}");
        let joined: String = whole.lines().map(|line| format!("  \"{line}\\n\" +\n")).collect();
        assert_eq!(kinds("src/a.js", &format!("const k =\n{joined}\"\"\n")), key(2), "{kind}");
        let short = format!("{begin}\n{}\n{end}\n", lines[0]);
        assert_eq!(kinds("src/a", &short), key(1), "{kind}");
        let after = format!("is(\"{begin}\")\n# a line that says what comes next\n\n{whole}");
        assert_eq!(kinds("src/a", &after), key(4), "{kind}");
        let unfinished = format!("{begin}\n{}\n{begin}\n", lines.join("\n"));
        assert_eq!(kinds("src/a", &unfinished), key(1), "{kind}");
        assert_eq!(kinds("src/a", &format!("{whole}{whole}")).len(), 2, "{kind}");
    }
}

#[test]
fn a_private_key_without_its_last_line_is_found() {
    let body: Vec<_> = (1..5).map(|seed| made(64, seed)).collect();
    let body = body.join("\n");
    let [begin, end] = marks("RSA ");
    let key = [(1, "private-key".to_string())];
    let other = end.replace("RSA", "OLD").replace("KEY", "K");
    let fields = "Proc-Type: 4,ENCRYPTED\nDEK-Info: AES-256-CBC,0A1B2C3D4E5F6071\n\n";
    for text in [
        format!("{begin}\n{body}\n"),
        format!("{begin}\n{body}"),
        format!("{begin}\n{fields}{body}\n"),
        format!("{begin}\n{body}\n{other}\n"),
        format!("{begin}\n{body}\nthe rest of the file\n"),
        format!("{begin}\n{body}\n-----END CERTIFICATE-----\n"),
    ] {
        assert_eq!(kinds("src/a", &text), key, "{text}");
        let line = format!("k = \"{}\"\n", text.trim_end().replace('\n', "\\n"));
        assert_eq!(kinds("src/a.py", &line), key, "{line}");
        let pieces = text.trim_end().replace('\n', "\\n\" +\n  \"");
        assert_eq!(kinds("src/a.js", &format!("k = \"{pieces}\"\n")), key, "{pieces}");
    }
    let far = format!("starts(\"{begin}\")\nlet name = 1\nlet data = \"{}\"\n", made(64, 7));
    for text in [far.clone(), format!("{far}starts(\"{begin}\")\n"), format!("{begin}\n")] {
        assert_eq!(kinds("src/a.js", &text), [], "{text}");
    }
}

#[test]
fn the_hashes_of_a_lock_file_are_not_keys() {
    let hash = |seed| format!("{}=", made(43, seed));
    let long = format!("{}==", made(86, 5));
    let hex: String = (0..64).map(|at| char::from(b"0123456789abcdef"[at * 7 % 16])).collect();
    let sum = |version: &str| format!("example.com/go/auth/api-key {version} h1:{}\n", hash(3));
    for text in [sum("v0.5.1"), sum("v0.5.12"), sum("v0.5.1/go.mod")] {
        assert_eq!(kinds("go.sum", &text), [], "{text}");
        assert_eq!(kinds("tools/go.work.sum", &text), [], "{text}");
    }
    let locks = [
        ("package-lock.json", format!("\"auth-token\": \"sha512-{long}\"\n")),
        ("yarn.lock", format!("api-token integrity sha512-{long}\n")),
        ("Cargo.lock", format!("name = \"secret-key\"\nchecksum = \"{hex}\"\n")),
        ("pnpm-lock.yaml", "  acme-htpasswd: 13.0.0-next.7(colors@10.0.0)\n".to_string()),
    ];
    for (path, text) in &locks {
        assert_eq!(kinds(path, text), [], "{path}");
    }
    let key = plain(40, 9);
    for path in ["go.sum", "package-lock.json", "yarn.lock", "Cargo.lock", "pnpm-lock.yaml"] {
        assert_eq!(kinds(path, &format!("api_key = \"{key}\"\n")).len(), 1, "{path}");
    }
    let password = "  acme-htpasswd: 13.0.0-Vx7kQ2mZ9tLw\n";
    assert_eq!(kinds("pnpm-lock.yaml", password).len(), 1);
}

#[test]
fn a_reference_to_a_secret_is_not_a_secret() {
    let (open, close) = ("${{", "}}");
    let path = ".github/workflows/a.yml";
    let call = |user: &str| format!("run: curl -u \"{user}\" https://a.example\n");
    for user in ["robot", "${{ github.actor }}", "$CI_USER"] {
        for value in ["secrets.DEPLOY_TOKEN", " secrets.DEPLOY_TOKEN ", "env.DEPLOY_TOKEN"] {
            let text = call(&format!("{user}:{open}{value}{close}"));
            assert_eq!(kinds(path, &text), [], "{text}");
        }
    }
    let literal = "k4tz9Qe2Vx7m";
    for text in [
        call(&format!("robot:{literal}")),
        call(&format!("{open} github.actor {close}:{literal}")),
        call(&format!("robot:{open} secrets.A || '{literal}' {close}")),
        call(&format!("robot:{open} secrets.A {close}{literal}")),
    ] {
        assert!(!kinds(path, &text).is_empty(), "{text}");
    }
}

#[test]
fn what_is_in_tests_and_examples_does_not_block() {
    let [begin, end] = marks("RSA ");
    let key = format!("{begin}\n{}\n{}\n{end}\n", made(64, 1), made(64, 2));
    let pay = |kind: &str| format!("key = \"sk_{kind}_{}\"\n", plain(24, 4));
    let chat = format!(
        "key = \"xoxb-{}-{}-{}\"\n",
        "482915637204", "7391048265173", "qkd7wvbn4mxtphsLcrzfgjy2"
    );
    let cloud = format!("key = \"AKIA{}\"\n", "WQZKTMRBXHVNJ4FD");
    let letters = format!("key = \"sk_{}_{}\"\n", "live", "qkWvRbNHxtpsLcZfgjYdMTwK");
    let kube = format!("kind: Secret\ndata:\n  tls: {}\n", made(40, 6));
    let random = format!("API_TOKEN = \"{}\"\n", plain(40, 8));
    let severity = |path: &str, text: &str| {
        let found = told(path, text);
        assert_eq!(found.len(), 1, "{path} {text}");
        found[0].2
    };
    let cases = [("a.key", key), ("a.py", pay("test")), ("a.yaml", kube), ("b.py", random)];
    for folder in ["tests", "pkg/fixtures/tls", "internal/testdata", "examples/a", "docs"] {
        for (name, text) in &cases {
            assert_eq!(severity(&format!("{folder}/{name}"), text), Severity::Medium, "{folder}");
            assert_eq!(severity(&format!("src/{name}"), text), Severity::High, "{name}");
        }
        for text in [&pay("live"), &chat, &cloud, &letters] {
            assert_eq!(severity(&format!("{folder}/a.py"), text), Severity::High, "{folder}");
        }
        for text in ["exampleKeyForTheseCases1", "abcdefghijklmnop12345678"] {
            let text = format!("key = \"sk_{}_{text}\"\n", "live");
            let found = told(&format!("{folder}/a.py"), &text);
            assert!(found.iter().all(|hit| hit.2 < Severity::High), "{folder} {text}");
        }
    }
}
