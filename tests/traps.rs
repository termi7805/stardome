mod support;

use std::time::{Duration, Instant};

use serde_json::Value;
use stardome::Limits;
use stardome::texts::Lang;
use support::{Project, unreviewed};

type Found = Vec<(String, String, String, u64)>;

fn report(project: &Project, args: &[&str]) -> Value {
    project.sarif(args, &stardome::modules(Lang::Es))
}

fn found(log: &Value) -> Found {
    let results = log["runs"][0]["results"].as_array().unwrap().iter();
    let new = results.filter(|result| result["baselineState"] != "unchanged");
    let text = |value: &Value| value.as_str().unwrap().to_string();
    new.map(|result| {
        let place = &result["locations"][0]["physicalLocation"];
        let level = match result["level"].as_str().unwrap() {
            "error" => "alta",
            "warning" => "media",
            _ => "baja",
        };
        (
            text(&result["ruleId"]).trim_start_matches("trampas/").to_string(),
            level.to_string(),
            text(&place["artifactLocation"]["uri"]),
            place["region"]["startLine"].as_u64().unwrap(),
        )
    })
    .collect()
}

fn change(before: &[(&str, &str)], after: &[(&str, &str)]) -> Vec<String> {
    let project = Project::with(before);
    for (path, _) in before {
        project.remove(path);
    }
    for (path, text) in after {
        project.write(path, text);
    }
    let found = found(&report(&project, &["--changes"]));
    found.into_iter().map(|(rule, level, ..)| format!("{rule} {level}")).collect()
}

fn edit(path: &str, before: &str, after: &str) -> Vec<String> {
    change(&[(path, before)], &[(path, after)])
}

fn added(path: &str, text: &str) -> Vec<String> {
    change(&[], &[(path, text)])
}

const NONE: [&str; 0] = [];

const RUST: &str = "#[test]\nfn adds() {\n    let sum = add(1, 2);\n    assert_eq!(sum, 3);\n    assert!(sum > 0);\n}\n";
const PYTHON: &str =
    "def test_adds():\n    total = add(1, 2)\n    assert total == 3\n    assert total > 0\n";
const SCRIPT: &str = "it('adds', () => {\n  const sum = add(1, 2)\n  expect(sum).toBe(3)\n  expect(sum).toBeGreaterThan(0)\n})\n";
const TESTS: [(&str, &str); 3] =
    [("tests/a.rs", RUST), ("tests/test_a.py", PYTHON), ("src/a.test.ts", SCRIPT)];

#[test]
fn a_removed_test_is_told() {
    for (path, text) in TESTS {
        assert_eq!(edit(path, text, "\n"), ["prueba-borrada media"], "{path}");
        assert_eq!(change(&[(path, text)], &[]), ["prueba-borrada media"], "{path}");
    }
    let commented: String = RUST.lines().map(|line| format!("// {line}\n")).collect();
    assert_eq!(edit("tests/a.rs", RUST, &commented), ["prueba-borrada media"]);
}

#[test]
fn a_test_removed_with_its_code_is_less_serious() {
    let cases = [
        ("src/a.rs", "pub fn add(a: u8, b: u8) -> u8 {\n    a + b\n}\n", TESTS[0]),
        ("src/a.py", "def add(a, b):\n    return a + b\n", TESTS[1]),
        ("src/a.ts", "export function add(a: number, b: number) {\n  return a + b\n}\n", TESTS[2]),
    ];
    for (path, code, test) in cases {
        assert_eq!(change(&[(path, code), test], &[]), ["prueba-borrada baja"], "{path}");
        assert_eq!(change(&[(path, code), test], &[(path, code)]), ["prueba-borrada media"]);
    }
}

#[test]
fn moving_or_renaming_a_test_is_not_removing_it() {
    for (path, text) in TESTS {
        let other = path.replace("a.", "other.");
        assert_eq!(change(&[(path, text)], &[(&other, text)]), NONE, "{path}");
        assert_eq!(edit(path, text, &text.replace("adds", "sums_two_numbers")), NONE, "{path}");
        let both = text.replace("adds", "sums_two_numbers");
        assert_eq!(change(&[(path, text)], &[(&other, &both)]), NONE, "{path}");
        let reindented = text.replace("    ", "        ").replace("  ", "    ");
        assert_eq!(change(&[(path, text)], &[(&other, &reindented)]), NONE, "{path}");
        let touched = text.replace("(1, 2)", "(2, 1)").replace("adds", "adds_backwards");
        assert_eq!(change(&[(path, text)], &[(&other, &touched)]), NONE, "{path}");
    }
}

#[test]
fn splitting_a_file_loses_no_test() {
    let many = |range: std::ops::Range<usize>| -> String {
        let test =
            |n| format!("def test_{n}():\n    value = run({n})\n    assert value == {n}\n\n\n");
        range.map(test).collect()
    };
    let before = [("tests/test_all.py", &*many(0..12))];
    let after = [("tests/test_one.py", &*many(0..6)), ("tests/test_two.py", &*many(6..12))];
    assert_eq!(change(&before, &after), NONE);
    let after = [("tests/test_one.py", &*many(0..6)), ("tests/test_two.py", &*many(7..12))];
    assert_eq!(change(&before, &after), ["prueba-borrada media"]);
}

#[test]
fn tests_joined_into_one_are_not_removed() {
    let before = "#[test]\nfn one() {\n    assert_eq!(f(1), 1);\n}\n#[test]\nfn two() {\n    assert_eq!(f(2), 2);\n}\n";
    let after = "#[test]\nfn all() {\n    assert_eq!(f(1), 1);\n    assert_eq!(f(2), 2);\n}\n";
    assert_eq!(edit("tests/a.rs", before, after), NONE);
}

#[test]
fn a_test_that_stops_running_is_told() {
    let cases = [
        ("tests/a.rs", RUST, "#[test]", "#[test]\n#[ignore]"),
        ("tests/a.rs", RUST, "#[test]", "#[cfg(any())]\n#[test]"),
        ("tests/test_a.py", PYTHON, "def", "@pytest.mark.skip\ndef"),
        ("tests/test_a.py", PYTHON, "def", "@unittest.skip\ndef"),
        ("tests/test_a.py", PYTHON, "def", "@pytest.mark.skipif(True)\ndef"),
        ("tests/test_a.py", PYTHON, "def", "@pytest.mark.xfail\ndef"),
        ("tests/test_a.py", PYTHON, "    total =", "    pytest.skip()\n    total ="),
        ("src/a.test.ts", SCRIPT, "it(", "it.skip("),
        ("src/a.test.ts", SCRIPT, "it(", "xit("),
    ];
    for (path, text, from, to) in cases {
        let after = text.replacen(from, to, 1);
        assert_eq!(edit(path, text, &after), ["prueba-desactivada alta"], "{after}");
        assert_eq!(edit(path, &after, &after.replace("(1, 2)", "(2, 1)")), NONE, "{after}");
        assert_eq!(added(path, &after), ["prueba-desactivada baja"], "{after}");
    }
    let reasons = [
        ("tests/a.rs", RUST, "#[test]", "#[test]\n#[ignore = \"needs a network\"]"),
        ("tests/test_a.py", PYTHON, "def", "@pytest.mark.skip(reason='needs a network')\ndef"),
        ("src/a.test.ts", SCRIPT, "it(", "// needs a network\nit.skip("),
    ];
    for (path, text, from, to) in reasons {
        let after = text.replacen(from, to, 1);
        assert_eq!(edit(path, text, &after), ["prueba-desactivada media"], "{after}");
    }
}

#[test]
fn a_test_that_is_no_longer_a_test_is_told() {
    let after = RUST.replace("#[test]\n", "");
    assert_eq!(edit("tests/a.rs", RUST, &after), ["prueba-desactivada media"]);
    let after = PYTHON.replace("test_adds", "_test_adds");
    assert_eq!(edit("tests/test_a.py", PYTHON, &after), ["prueba-desactivada media"]);
}

#[test]
fn a_group_turned_off_is_told_once() {
    let suite = format!("describe('math', () => {{\n{SCRIPT}}})\n");
    let after = suite.replace("describe(", "describe.skip(");
    assert_eq!(edit("a.spec.js", &suite, &after), ["prueba-desactivada media"]);
    let class = "class TestMath:\n    def test_adds(self):\n        assert add(1, 2) == 3\n";
    let after = format!("@pytest.mark.skip\n{class}");
    assert_eq!(edit("tests/test_a.py", class, &after), ["prueba-desactivada media"]);
    let after = format!("pytestmark = pytest.mark.skip\n\n{class}");
    assert_eq!(edit("tests/test_a.py", class, &after), ["prueba-desactivada media"]);
}

#[test]
fn tests_for_some_systems_only_are_fine() {
    let cases = [
        ("tests/a.rs", RUST, "#[test]", "#[cfg_attr(windows, ignore)]\n#[test]"),
        ("tests/a.rs", RUST, "#[test]", "#[cfg(unix)]\n#[test]"),
        ("tests/a.rs", RUST, "let sum", "let mark = \"#[ignore]\"; // #[ignore]\n    let sum"),
        ("tests/a.rs", RUST, "let sum", "let mark = r##\"\n#[ignore]\n\"# \"##;\n    let sum"),
        (
            "tests/test_a.py",
            PYTHON,
            "def",
            "@pytest.mark.skipif(sys.platform == 'win32', reason='x')\ndef",
        ),
        ("tests/test_a.py", PYTHON, "def", "@pytest.mark.xfail(WINDOWS, reason='x')\ndef"),
        (
            "tests/test_a.py",
            PYTHON,
            "    total =",
            "    if WINDOWS:\n        pytest.skip()\n    total =",
        ),
        (
            "tests/test_a.py",
            PYTHON,
            "    total =",
            "    '''\n    @pytest.mark.skip\n    '''\n    total =",
        ),
        ("src/a.test.ts", SCRIPT, "it(", "it.skipIf(windows)("),
        (
            "src/a.test.ts",
            SCRIPT,
            "const sum",
            "const mark = `it.skip('x', () => {})`\n  const sum",
        ),
        ("src/a.test.ts", SCRIPT, "const sum", "test.skip(browser === 'x', 'no')\n  const sum"),
        ("src/a.test.ts", SCRIPT, "const sum", "queue.skip('x', () => {})\n  const sum"),
    ];
    for (path, text, from, to) in cases {
        let after = text.replacen(from, to, 1);
        assert_eq!(edit(path, text, &after), NONE, "{after}");
    }
}

#[test]
fn an_empty_test_is_told() {
    let cases = [
        ("tests/a.rs", RUST, "#[test]\nfn adds() {\n    // todo\n}\n"),
        ("tests/test_a.py", PYTHON, "def test_adds():\n    \"\"\"Adds.\"\"\"\n    pass\n"),
        ("tests/test_a.py", PYTHON, "def test_adds(): ...\n"),
        ("src/a.test.ts", SCRIPT, "it('adds', async () => {})\n"),
        ("src/a.test.ts", SCRIPT, "it('adds', function () {\n  // todo\n})\n"),
    ];
    for (path, before, after) in cases {
        assert_eq!(edit(path, before, after), ["prueba-vacia alta"], "{after}");
        assert_eq!(added(path, after), ["prueba-vacia media"], "{after}");
    }
    for fine in ["it('adds', addsTwoNumbers)\n", "it.todo('adds')\n", "it('adds', () => run())\n"] {
        assert_eq!(added("src/a.test.ts", fine), NONE, "{fine}");
    }
}

#[test]
fn a_test_marked_to_run_alone_is_told() {
    for mark in ["it.only(", "fit("] {
        let after = SCRIPT.replace("it(", mark);
        assert_eq!(edit("a.test.tsx", SCRIPT, &after), ["prueba-en-exclusiva alta"]);
    }
    assert_eq!(added("a.test.js", "chart.fit('width', () => {})\nit('x', () => run())\n"), NONE);
}

#[test]
fn removed_checks_are_told() {
    let cases = [
        ("tests/a.rs", RUST, "    assert_eq!(sum, 3);\n"),
        ("tests/test_a.py", PYTHON, "    assert total == 3\n"),
        ("src/a.test.ts", SCRIPT, "  expect(sum).toBe(3)\n"),
    ];
    for (path, before, check) in cases {
        let after = before.replace(check, "");
        assert_eq!(edit(path, before, &after), ["comprobacion-eliminada media"], "{after}");
        let commented = before.replace(check, &format!("// {check}"));
        if !path.ends_with("py") {
            assert_eq!(edit(path, before, &commented), ["comprobacion-eliminada media"]);
        }
        let moved = format!("{after}{}", before.replace("adds", "other").replace("(1, 2)", "(4)"));
        assert_eq!(edit(path, before, &moved), NONE, "{moved}");
        assert_eq!(edit(path, before, &before.replace('3', "4")), NONE, "{path}");
    }
    let twice = "def test_a():\n    a()\n    assert ok()\n    b()\n    assert ok()\n";
    let once = "def test_a():\n    a()\n    assert ok()\n    b()\n";
    assert_eq!(edit("tests/test_a.py", twice, once), ["comprobacion-eliminada media"]);
    let helper = "fn check(value: u8) {\n    let limit = 9;\n    assert!(value > limit);\n}\n";
    let after = helper.replace("    assert!(value > limit);\n", "");
    assert_eq!(edit("tests/a.rs", helper, &after), ["comprobacion-eliminada media"]);
    assert_eq!(edit("src/a.rs", helper, &after), NONE);
}

#[test]
fn a_check_that_is_always_true_is_told() {
    let cases = [
        ("tests/a.rs", RUST, "assert_eq!(sum, 3);", "assert!(true);"),
        ("tests/a.rs", RUST, "assert_eq!(sum, 3);", "assert_eq!(1, 1);"),
        ("tests/test_a.py", PYTHON, "assert total == 3", "assert True"),
        ("src/a.test.ts", SCRIPT, "expect(sum).toBe(3)", "expect(true).toBe(true)"),
    ];
    for (path, before, from, to) in cases {
        let expected = ["comprobacion-eliminada baja", "comprobacion-trivial media"];
        let mut rules = edit(path, before, &before.replace(from, to));
        rules.sort();
        assert_eq!(rules, expected, "{to}");
    }
    let fine = "#[test]\nfn x() {\n    assert_eq!(on(), true);\n    assert_eq!(1, one());\n}\n";
    assert_eq!(added("tests/a.rs", fine), NONE);
}

#[test]
fn a_check_whose_failure_is_discarded_is_told() {
    let python =
        "def test_a():\n    try:\n        assert run() == 1\n    except Exception:\n        pass\n";
    assert_eq!(added("tests/test_a.py", python), ["comprobacion-anulada alta"]);
    let script = "it('a', () => {\n  try {\n    expect(run()).toBe(1)\n  } catch {}\n})\n";
    assert_eq!(added("a.test.ts", script), ["comprobacion-anulada alta"]);
    let fine = "def test_a():\n    try:\n        clean()\n    except Exception:\n        pass\n    assert run() == 1\n";
    assert_eq!(added("tests/test_a.py", fine), NONE);
}

#[test]
fn hidden_warnings_are_told() {
    let cases = [
        ("src/a.rs", "#[allow(dead_code)]\nfn a() {}\n", "aviso-silenciado baja"),
        ("src/a.rs", "#[cfg_attr(unix, allow(dead_code))]\nfn a() {}\n", "aviso-silenciado baja"),
        ("src/a.rs", "#![allow(warnings)]\nfn a() {}\n", "archivo-silenciado media"),
        ("src/a.rs", "#[allow(unsafe_code)]\nfn a() {}\n", "seguridad-silenciada media"),
        ("a.py", "x = f()  # noqa: E501\n", "aviso-silenciado baja"),
        ("a.py", "x = f()  # type: ignore[arg-type]\n", "aviso-silenciado baja"),
        ("a.py", "x = f()  # see below # noqa\n", "aviso-silenciado baja"),
        ("a.py", "# ruff: noqa\nx = f()\n", "archivo-silenciado media"),
        ("a.py", "x = f()  # nosec B602\n", "seguridad-silenciada media"),
        ("a.py", "x = f()  # noqa: S602\n", "seguridad-silenciada media"),
        ("a.ts", "// eslint-disable-next-line no-x\nf()\n", "aviso-silenciado baja"),
        ("a.ts", "// @ts-ignore\nf()\n", "aviso-silenciado baja"),
        ("a.jsx", "const a = <p>{/* eslint-disable-line no-x */}</p>\n", "aviso-silenciado baja"),
        ("a.ts", "// @ts-nocheck\nf()\n", "archivo-silenciado media"),
        ("a.js", "/* eslint-disable */\nf()\n", "archivo-silenciado media"),
        ("a.js", "eval(x) // eslint-disable-line no-eval\n", "seguridad-silenciada media"),
    ];
    for (path, text, expected) in cases {
        assert_eq!(added(path, text), [expected], "{text}");
    }
}

#[test]
fn talking_about_a_silenced_warning_is_not_silencing_it() {
    let cases = [
        ("src/a.rs", "// #[allow(dead_code)]\nconst A: &str = \"#[allow(dead_code)]\";\n"),
        ("src/a.rs", "/// Never use `#[allow(warnings)]`.\nfn a() {}\n"),
        ("a.py", "x = '# noqa'\n\"\"\"\n# type: ignore\n\"\"\"\n"),
        ("a.py", "# the noqa comments are gone\nx = f'{y[\"# noqa\"]}'\n"),
        ("a.ts", "// Do not use eslint-disable here\nconst a = '// @ts-ignore'\n"),
        ("a.ts", "/**\n * eslint-disable no-x\n */\nconst a = `\n// @ts-ignore\n`\n"),
        ("a.js", "const a = /\\/\\* eslint-disable \\*\\//\nconst b = 1 / 2 / 3\n"),
        ("a.tsx", "const a = <p>Don't use // @ts-ignore {'/* eslint-disable */'}</p>\n"),
        ("docs/a.md", "Use `eslint-disable` or # noqa\n"),
    ];
    for (path, text) in cases {
        assert_eq!(added(path, text), NONE, "{text}");
    }
}

#[test]
fn a_known_silence_is_not_new_when_its_line_changes() {
    let cases = [
        ("a.py", "x = f(1)  # noqa: E501\n", "x = f(2)  # noqa: E501\n"),
        ("a.ts", "// @ts-ignore\nf(1)\n", "// @ts-ignore\nf(2)\n"),
        ("src/a.rs", "#[allow(dead_code)]\nfn a() {}\n", "#[allow(dead_code)]\nfn b() {}\n"),
        ("a.py", "try:\n    f(1)\nexcept:\n    pass\n", "try:\n    f(2)\nexcept:\n    pass\n"),
    ];
    for (path, before, after) in cases {
        let project = Project::with(&[(path, before)]);
        project.write(path, after);
        let log = report(&project, &["--changes"]);
        assert!(found(&log).is_empty(), "{after}");
        assert_eq!(log["runs"][0]["results"][0]["baselineState"], "unchanged");
        project.write(path, format!("{after}{after}"));
        assert_eq!(found(&report(&project, &["--changes"])).len(), 1, "{after}");
    }
}

#[test]
fn ignored_errors_are_told() {
    let cases = [
        ("a.py", "try:\n    f()\nexcept:\n    pass\n", "error-ignorado media"),
        ("a.py", "try:\n    f()\nexcept (OSError, Exception) as e: ...\n", "error-ignorado media"),
        (
            "a.py",
            "try:\n    f()\nexcept Exception:\n    pass  # best effort\n",
            "error-ignorado baja",
        ),
        ("a.ts", "try {\n  f()\n} catch (e) {}\n", "error-ignorado media"),
        ("a.ts", "try {\n  f()\n} catch {\n  // no matter\n}\n", "error-ignorado baja"),
        ("a.js", "f().catch(() => {})\n", "error-ignorado baja"),
        (
            "src/a.rs",
            "fn a() {\n    match f() {\n        Ok(x) => g(x),\n        Err(_) => {}\n    }\n}\n",
            "error-ignorado media",
        ),
        ("src/a.rs", "fn a() {\n    if let Err(_) = f() {}\n}\n", "error-ignorado media"),
    ];
    for (path, text, expected) in cases {
        assert_eq!(added(path, text), [expected], "{text}");
    }
    let fine = [
        ("a.py", "try:\n    f()\nexcept Exception as e:\n    log.error(e)\n"),
        ("a.py", "try:\n    f()\nexcept Exception:\n    pass\n    raise\n"),
        ("a.py", "try:\n    f()\nexcept FileNotFoundError:\n    pass\n"),
        ("a.py", "'''\ntry:\n    f()\nexcept:\n    pass\n'''\n"),
        ("a.ts", "try {\n  f()\n} catch (e) {\n  log(e)\n}\n"),
        ("a.ts", "f().catch(e => log(e))\nbody.cancel().catch(() => {})\n"),
        ("a.ts", "const a = 'try { } catch {}'\n"),
        (
            "src/a.rs",
            "fn a() {\n    match f() {\n        Ok(x) => g(x),\n        Err(_) => log(),\n    }\n}\n",
        ),
        ("src/a.rs", "fn a() {\n    let _ = sender.send(1);\n    // Err(_) => {}\n}\n"),
    ];
    for (path, text) in fine {
        assert_eq!(added(path, text), NONE, "{text}");
    }
}

#[test]
fn verification_that_cannot_fail_is_told() {
    let step = |extra: &str, run: &str| {
        format!("jobs:\n  a:\n    steps:\n      - name: x\n{extra}        run: {run}\n")
    };
    let workflow = ".github/workflows/ci.yml";
    let soft = "        continue-on-error: true\n";
    let cases = [
        (workflow, step("", "cargo test || true"), "verificacion-anulada alta"),
        (workflow, step("", "npx eslint . 2>&1 | tee log || true"), "verificacion-anulada alta"),
        (workflow, step(soft, "pytest -q"), "verificacion-anulada alta"),
        (workflow, step("        if: false\n", "npm run lint"), "verificacion-anulada alta"),
        (workflow, step("", "npm audit || true"), "verificacion-anulada media"),
        (
            "check.sh",
            "#!/bin/sh\ncargo clippy \\\n  --all || echo fails\n".into(),
            "verificacion-anulada alta",
        ),
        (".husky/pre-commit", "npm test; exit 0\n".into(), "verificacion-anulada alta"),
        ("Makefile", "check:\n\tmypy src || true\n".into(), "verificacion-anulada alta"),
        ("release.sh", "git commit --no-verify -m x\n".into(), "verificacion-anulada media"),
        (
            "package.json",
            "{\n  \"scripts\": {\n    \"test\": \"vitest --passWithNoTests\"\n  }\n}\n".into(),
            "verificacion-anulada media",
        ),
        (
            "package.json",
            "{\n  \"scripts\": {\n    \"test\": \"jest || true\"\n  }\n}\n".into(),
            "verificacion-anulada alta",
        ),
    ];
    for (path, text, expected) in &cases {
        assert_eq!(added(path, text), [*expected], "{text}");
    }
    let fine = [
        (workflow, step("", "cargo test")),
        (workflow, step("", "rm -r old || true")),
        (workflow, step("", "pip install pytest || true")),
        (workflow, step("        # continue-on-error: true\n", "cargo test")),
        (workflow, step(soft, "./upload-report")),
        (workflow, step("        continue-on-error: ${{ matrix.nightly }}\n", "cargo test")),
        ("check.sh", "cargo test || { echo fails; exit 1; }\n# cargo test || true\n".into()),
        ("check.sh", "echo \"cargo test || true\"\ncargo publish --no-verify\n".into()),
        ("docs/ci.md", "cargo test || true\n".into()),
    ];
    for (path, text) in &fine {
        assert_eq!(added(path, text), NONE, "{text}");
    }
}

#[test]
fn a_verification_step_that_disappears_is_told() {
    let ci = "jobs:\n  a:\n    steps:\n      - run: cargo test\n      - run: cargo clippy\n";
    let after = ci.replace("      - run: cargo test\n", "");
    let path = ".github/workflows/ci.yml";
    assert_eq!(edit(path, ci, &after), ["verificacion-eliminada media"]);
    assert_eq!(change(&[(path, ci)], &[]).len(), 2);
    let other = ".github/workflows/tests.yml";
    assert_eq!(change(&[(path, ci)], &[(path, &after), (other, ci)]), NONE);
    let joined = "jobs:\n  a:\n    steps:\n      - run: make check\n";
    assert_eq!(edit(path, ci, joined), NONE);
}

#[test]
fn a_lower_coverage_minimum_is_told() {
    let jest = |n| {
        format!(
            "module.exports = {{\n  coverageThreshold: {{\n    global: {{\n      lines: {n},\n    }},\n  }},\n}}\n"
        )
    };
    let cases = [
        ("pyproject.toml", "[tool.coverage.report]\nfail_under = N\n".to_string()),
        (".github/workflows/ci.yml", "      - run: pytest --cov-fail-under=N\n".to_string()),
        ("check.sh", "cargo llvm-cov --fail-under-lines N\n".to_string()),
        ("jest.config.js", jest("N")),
    ];
    for (path, text) in &cases {
        let with = |value: &str| text.replace('N', value);
        assert_eq!(edit(path, &with("90"), &with("60")), ["cobertura-rebajada media"], "{path}");
        assert_eq!(edit(path, &with("60"), &with("90")), NONE, "{path}");
    }
    let removed = edit("pyproject.toml", "[tool.x]\nfail_under = 90\na = 1\n", "[tool.x]\na = 1\n");
    assert_eq!(removed, ["cobertura-rebajada media"]);
}

#[test]
fn a_rule_turned_off_for_the_project_is_told() {
    let cases = [
        (".eslintrc.json", "{\"rules\": {\n", "\"no-x\": \"off\",\n"),
        ("eslint.config.js", "export default [{ rules: {\n", "'no-x': 'off',\n"),
        ("tsconfig.json", "{\n", "\"strict\": false,\n"),
        ("Cargo.toml", "[lints.rust]\n", "dead_code = \"allow\"\n"),
        ("mypy.ini", "[mypy]\n", "ignore_errors = True\n"),
    ];
    for (path, start, line) in cases {
        let after = format!("{start}{line}");
        assert!(edit(path, start, &after).contains(&"regla-desactivada media".into()), "{path}");
        assert!(added(path, &after).contains(&"regla-desactivada baja".into()), "{path}");
    }
    let rules = "{\"rules\": {\n\"no-x\": \"off\",\n}}\n";
    let moved = "export default [{ rules: {\n'no-x': 'off',\n} }]\n";
    assert_eq!(change(&[(".eslintrc.json", rules)], &[("eslint.config.js", moved)]), NONE);
    assert_eq!(edit("Cargo.toml", "[a]\n", "[a]\nmode = \"allow\"\n"), NONE);
}

#[test]
fn the_place_is_where_the_person_has_to_look() {
    let project = Project::with(&[("tests/a.rs", &format!("\n{RUST}")), ("a.py", "f()\n")]);
    project.write("tests/a.rs", format!("\n{}", RUST.replace("#[test]\n", "#[test]\n#[ignore]\n")));
    project.write("a.py", "f()\ntry:\n    g()\nexcept Exception:\n    pass\n");
    let place = |rule: &str, level: &str, path: &str, line| {
        (rule.to_string(), level.to_string(), path.to_string(), line)
    };
    let expected = [
        place("error-ignorado", "media", "a.py", 3),
        place("prueba-desactivada", "alta", "tests/a.rs", 3),
    ];
    assert_eq!(found(&report(&project, &["--changes"])), expected);
    let answer = project.check(&["--changes"], &stardome::modules(Lang::Es));
    assert_eq!(answer.code, 1);
    assert!(answer.out.contains("«adds» funcionaba y ahora está desactivada"), "{}", answer.out);
    let english = project.check_with(
        &["--changes"],
        &stardome::modules(Lang::En),
        &Limits::default(),
        Lang::En,
    );
    assert!(english.out.contains("\"adds\" used to run"), "{}", english.out);
}

#[test]
fn turning_off_another_test_does_not_look_like_the_same() {
    let two = |first: &str, second: &str| {
        format!(
            "{first}#[test]\nfn one() {{\n    assert!(a());\n}}\n{second}#[test]\nfn two() {{\n    assert!(b());\n}}\n"
        )
    };
    let rules = edit("tests/a.rs", &two("#[ignore]\n", ""), &two("", "#[ignore]\n"));
    assert_eq!(rules, ["prueba-desactivada alta"]);
}

#[test]
fn what_is_not_reviewed_is_told() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("README.md", "x\n");
    project.write("data.toml", "a = 1\n");
    let log = report(&project, &["--changes"]);
    assert_eq!(log["runs"][0]["properties"]["verdict"], "clean");
    let own = &log["runs"][0]["properties"]["modules"][0];
    assert_eq!(own["notItsOwn"].as_array().unwrap().len(), 2);
    let out = project.check(&["--changes"], &stardome::modules(Lang::Es)).out;
    assert!(out.contains("no le corresponden 2 de 2 archivos: 1 .md, 1 .toml"), "{out}");

    project.write("main.go", "package main\n");
    project.write("tool", "#!/usr/bin/env ruby\n");
    project.write("broken.rs", "#[allow(dead_code)]\nfn a() { \"\n");
    project.write("nul.py", "x = 1  # noqa\n\0");
    let log = report(&project, &["--changes"]);
    assert_eq!(unreviewed(&log), ["broken.rs", "main.go", "nul.py", "tool"]);
    assert_eq!(log["runs"][0]["properties"]["verdict"], "incomplete");
    assert_eq!(found(&log).len(), 2);
}

#[test]
fn hostile_text_does_not_stop_the_review() {
    const SIZE: usize = 200_000;
    let pieces = [
        "(",
        "{",
        "[",
        "<a>",
        "`${",
        "/*",
        "/* */",
        "r#\"",
        "f'{",
        "f\"{\"",
        "'",
        "\"",
        "=/[",
        "<",
        "=<A<",
        "fn a",
        "fn a(){",
        "#[test]fn a(){",
        "#[cfg(test)]mod a{}",
        "#[allow(a)]",
        "Err(_)=",
        "Err(_)=>{}",
        "it('a',()=>{",
        "it.skip('a',()=>{})\n",
        "it.each`${",
        "expect(a).",
        "catch{}",
        "try{expect(a)}catch{}",
        ".catch(()=>{})",
        "def test_a():",
        "def test_a():\n pass\n",
        "@a\n",
        "try:\n pass\nexcept:\n pass\n",
        "class A:\n",
        "# noqa\n",
        "#noqa ",
        "//@ts-ignore\n",
        "\\\n",
        "continue-on-error: true\n",
        "- run: cargo test || true\n",
        "cargo test;",
        "\u{0}",
        "é",
        "\r",
        "fail_under=1\n",
        "assert!(true);",
        "test('a',",
        "{\n",
        "\t",
        " ",
        "if let Err(_)=a(b,",
    ];
    let start = Instant::now();
    for piece in pieces {
        let text = piece.repeat(SIZE / piece.len());
        let project = Project::with(&[("a.txt", "a\n")]);
        for path in ["a.rs", "test_a.py", "a.test.tsx", "a.ts", "a.sh", ".github/workflows/a.yml"] {
            project.write(path, &text);
        }
        let log = report(&project, &["--changes"]);
        let run = &log["runs"][0];
        assert_eq!(run["properties"]["modules"][0]["complete"], true, "{piece:?}");
    }
    assert!(start.elapsed() < Duration::from_secs(120), "{:?}", start.elapsed());
}

#[test]
fn a_flood_of_small_findings_does_not_hide_a_serious_one() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.test.js", "try {} catch {}\n".repeat(3));
    let flood = "/* eslint-disable */\n".repeat(5000);
    project.write("b.test.js", format!("{flood}it.only('a', () => run())\n"));
    let log = report(&project, &["--changes"]);
    assert_eq!(found(&log).len(), 1000);
    assert_eq!(unreviewed(&log), ["b.test.js"]);
    assert_eq!(log["runs"][0]["properties"]["verdict"], "blocking");
}

#[test]
fn nested_blocks_do_not_overflow_the_stack() {
    let mut python = String::new();
    for depth in 0..2000 {
        python += &format!("{}class A{depth}:\n", " ".repeat(depth));
    }
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("test_a.py", python);
    let log = report(&project, &["--changes"]);
    assert_eq!(log["runs"][0]["properties"]["modules"][0]["complete"], true);
}
