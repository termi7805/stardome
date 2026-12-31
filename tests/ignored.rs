mod support;

use std::fs;
use std::sync::Arc;
use std::time::Instant;

use serde_json::{Value, json};
use stardome::texts::Lang;
use stardome::{Change, Limits, Module, Report};
use support::{Project, unreviewed};

const NONE: [(String, String); 0] = [];
const LOCAL: &str = ".claude/settings.local.json";
const BOTH: [&[&str]; 2] = [&["--changes"], &[]];

fn permissions(allow: &[&str], deny: &[&str]) -> String {
    format!("{:#}", json!({"permissions": {"allow": allow, "deny": deny}}))
}

fn report(project: &Project, args: &[&str]) -> Value {
    project.sarif(args, &support::own(Lang::Es))
}

fn told(log: &Value) -> Vec<(String, String)> {
    let results = log["runs"][0]["results"].as_array().unwrap().iter();
    let new = results.filter(|result| result["baselineState"] != "unchanged");
    new.map(|result| {
        let properties = &result["properties"];
        let place = &result["locations"][0]["physicalLocation"]["artifactLocation"]["uri"];
        let rule = result["ruleId"].as_str().unwrap().trim_start_matches("stardome:agents/");
        let blocks = if properties["blocks"] == true { " blocks" } else { "" };
        let ignored = if properties["ignored"] == true { " ignored" } else { "" };
        (place.as_str().unwrap().to_string(), format!("{rule}{ignored}{blocks}"))
    })
    .collect()
}

fn one(path: &str, text: &str) -> [(String, String); 1] {
    [(path.to_string(), text.to_string())]
}

fn ignoring(rules: &str) -> Project {
    Project::with(&[(".gitignore", rules), ("a.txt", "a\n")])
}

#[test]
fn an_ignored_permission_is_told_every_time_and_does_not_block() {
    let project = ignoring(".claude/settings.local.json\n");
    project.write(LOCAL, permissions(&["Bash"], &[]));
    for args in BOTH {
        for _ in 0..2 {
            let log = report(&project, args);
            assert_eq!(told(&log), one(LOCAL, "widened-permission ignored"));
            let result = &log["runs"][0]["results"][0];
            assert_eq!(result["baselineState"], Value::Null);
            assert!(result["message"]["text"].as_str().unwrap().contains("Git ignora"));
            assert_eq!(log["runs"][0]["properties"]["verdict"], "warnings");
            assert_eq!(log["runs"][0]["properties"]["ignoredFiles"], 1);
        }
        let answer = project.check(args, &support::own(Lang::Es));
        assert_eq!(answer.code, 0);
        assert!(answer.out.contains("En archivos que Git ignora (1)"), "{}", answer.out);
        assert!(answer.out.contains("ALTA  .claude/settings.local.json:4:7"), "{}", answer.out);
    }
}

fn with_setting(text: &str) -> Project {
    Project::with(&[(".gitignore", ".claude/\n"), ("stardome.toml", text)])
}

const BLOCK: &str = "ignored_settings = \"block\"\n";

#[test]
fn a_project_can_block_what_nobody_has_accepted() {
    let project = with_setting(BLOCK);
    project.write(LOCAL, permissions(&["Bash"], &[]));
    for args in BOTH {
        let log = report(&project, args);
        assert_eq!(told(&log), one(LOCAL, "widened-permission ignored blocks"));
        let result = &log["runs"][0]["results"][0];
        assert_eq!(result["baselineState"], Value::Null);
        let message = result["message"]["text"].as_str().unwrap();
        for part in ["ignored_settings = \"block\"", "stardome ignore", "quítalo"] {
            assert!(message.contains(part), "{message}");
        }
        for (lang, title) in [(Lang::Es, "(1, bloqueos: 1)"), (Lang::En, "(1, blocking: 1)")] {
            let modules = support::own(lang);
            let answer = project.check_with(args, &modules, &Limits::default(), lang);
            assert_eq!(answer.code, 1);
            assert!(answer.out.contains(title), "{}", answer.out);
            assert!(answer.out.contains("ignored_settings = \"block\""), "{}", answer.out);
        }
    }
    for relaxed in ["ignored_settings = \"warn\"\n", ""] {
        project.write("stardome.toml", relaxed);
        let expected = [
            ("stardome.toml".to_string(), "configuration/lowered blocks".to_string()),
            (LOCAL.to_string(), "widened-permission ignored blocks".to_string()),
        ];
        let mut found = told(&report(&project, &["--changes"]));
        found.sort_by_key(|(path, _)| path == LOCAL);
        assert_eq!(found, expected, "el cambio no puede apagarlo para sí mismo");
    }
}

#[test]
fn the_setting_only_counts_from_the_base_and_respects_the_rest() {
    let project = ignoring(".claude/\n");
    project.write(LOCAL, permissions(&["Bash"], &[]));
    project.write("stardome.toml", BLOCK);
    let expected = [
        ("stardome.toml".to_string(), "configuration/changed".to_string()),
        (LOCAL.to_string(), "widened-permission ignored".to_string()),
    ];
    let mut found = told(&report(&project, &["--changes"]));
    found.sort_by_key(|(path, _)| path == LOCAL);
    assert_eq!(found, expected);

    for (more, told_as) in [
        ("[modules]\n\"stardome:agents\" = \"warn\"\n", "widened-permission ignored"),
        ("[[exceptions]]\nin = \".claude\"\naction = \"warn\"\n", "widened-permission ignored"),
    ] {
        let project = with_setting(&format!("{BLOCK}{more}"));
        project.write(LOCAL, permissions(&["Bash"], &[]));
        assert_eq!(told(&report(&project, &[])), one(LOCAL, told_as), "{more}");
    }
}

#[test]
fn every_way_of_ignoring_works() {
    let files = [LOCAL, "sub/.mcp.json", "sub/deep/.codex/config.toml"];
    let rules = ["**/.claude/\n.mcp.json\n.codex\n", "*\n", ".claude/*\nsub/**/*.*\n"];
    for (outside, rules) in [false, true].into_iter().flat_map(|o| rules.map(|r| (o, r))) {
        let project = Project::with(&[("sub/deep/a.txt", "a\n"), ("sub/b", "b\n")]);
        if outside {
            let path = support::outside(project.home.path(), "ignore", rules);
            project.git(&["config", "core.excludesFile", path.to_str().unwrap()]);
        } else {
            project.write(".git/info/exclude", rules);
        }
        project.write(files[0], permissions(&["Bash"], &[]));
        project.write(files[1], r#"{"mcpServers": {"a": {"command": "run"}}}"#);
        project.write(files[2], "sandbox_mode = \"danger-full-access\"\n");
        for args in BOTH {
            let log = report(&project, args);
            let mut paths: Vec<_> = told(&log).into_iter().map(|(path, _)| path).collect();
            paths.dedup();
            assert_eq!(paths, files, "{rules}");
            assert!(!log.to_string().contains("\"blocks\":true"), "{log:#}");
        }
    }
}

#[test]
fn the_rest_of_the_ignored_files_stay_out() {
    let project = ignoring("node_modules\n*.log\n.env\n.claude\n.opencode\ntools\n");
    let bad = permissions(&["Bash"], &[]);
    project.write("a.log", "\u{202e}x");
    project.write(".env", "KEY=\u{202e}x");
    project.write("node_modules/x/.claude/settings.json", &bad);
    project.write("node_modules/x/CLAUDE.md", "hi\n");
    project.write(".opencode/node_modules/x/opencode.json", r#"{"permission": "allow"}"#);
    project.write("tools/.claude/settings.json", &bad);
    project.write(".claude/history.txt", "\u{202e}x");
    project.write(".claude/skills/a/.venv/run.py", "x\n");
    for args in BOTH {
        let log = report(&project, args);
        assert_eq!(told(&log), NONE);
        assert_eq!(log["runs"][0]["properties"]["verdict"], "clean");
        assert_eq!(log["runs"][0]["properties"]["ignoredFiles"], 0);
    }
}

#[test]
fn instructions_that_are_ignored_are_told_only_by_what_they_give() {
    let project = ignoring("CLAUDE.local.md\n.claude/\n.opencode/\n");
    project.write("CLAUDE.local.md", "be nice\n");
    assert_eq!(told(&report(&project, &["--changes"])), NONE);
    project.write("CLAUDE.local.md", "be\u{202e} nice\n");
    project.write(".claude/skills/a/SKILL.md", "---\nallowed-tools: Bash\n---\nhi\n");
    project.write(".opencode/plugin/a.ts", "run()\n");
    let expected = [
        (".claude/skills/a/SKILL.md", "widened-permission ignored"),
        (".opencode/plugin/a.ts", "automatic-command ignored"),
        ("CLAUDE.local.md", "reordered-text ignored"),
    ];
    let expected = expected.map(|(path, rule)| (path.to_string(), rule.to_string()));
    assert_eq!(told(&report(&project, &["--changes"])), expected);
}

#[test]
fn a_change_that_hides_a_file_does_not_avoid_the_block() {
    let bad = permissions(&["Bash"], &[]);
    let ways: [&[(&str, &str)]; 4] = [
        &[(".gitignore", "*.log\n.claude/\n")],
        &[(".claude/.gitignore", "*.json\n")],
        &[
            (".gitignore", "*.log\n"),
            (".git/info/exclude", "x\n"),
            ("sub/.gitignore", ".mcp.json\n"),
        ],
        &[(".gitignore", ".claude/*\n")],
    ];
    for (number, files) in ways.iter().enumerate() {
        let start = if number == 3 { ".claude/*\n!.claude/settings.json\n" } else { "*.log\n" };
        let project = ignoring(start);
        for (path, text) in *files {
            project.write(path, text);
        }
        let path = if number == 2 { "sub/.mcp.json" } else { ".claude/settings.json" };
        let text = r#"{"mcpServers": {"a": {"command": "run"}}}"#;
        project.write(path, if number == 2 { text } else { &bad });
        assert_eq!(project.git(&["ls-files", "-o", "--exclude-standard", path]), "");
        let log = report(&project, &["--changes"]);
        let found = told(&log);
        assert_eq!(found.len(), 1, "{number} {found:?}");
        assert_eq!(found[0].0, path);
        assert!(found[0].1.contains("ignored"), "{number}");
        let text = log["runs"][0]["results"][0]["message"]["text"].as_str().unwrap();
        assert!(text.contains("desde este cambio"), "{text}");
        assert_eq!(found[0].1.ends_with("blocks"), number != 2);
        let answer = project.check(&["--changes"], &support::own(Lang::Es));
        assert!(answer.out.contains("(en un archivo que Git ignora desde este cambio"));
        project.commit("hide");
        assert_eq!(told(&report(&project, &["--changes"])), found);
        project.git(&["branch", "--force", "main"]);
        assert!(!told(&report(&project, &["--changes"]))[0].1.ends_with("blocks"));
    }
}

#[test]
fn other_changes_in_the_rules_do_not_make_it_new() {
    let changes = [
        ("dist\n.claude/\n", "!keep\n", "node_modules\n.claude/\n"),
        (".claude/\n", "", ".claude/\n.claude/settings.local.json\n"),
        (".claude/\r\n", "", "a\n.claude/\n"),
    ];
    for (before, more, after) in changes {
        let project = ignoring(&format!("{more}{before}"));
        project.write(LOCAL, permissions(&["Bash"], &[]));
        project.write(".gitignore", after);
        let expected = one(LOCAL, "widened-permission ignored");
        assert_eq!(told(&report(&project, &["--changes"])), expected, "{after:?}");
    }
    let project = ignoring("dist\n");
    project.write(".git/info/exclude", ".claude/\n");
    project.write(LOCAL, permissions(&["Bash"], &[]));
    project.write(".gitignore", ".claude/settings.local.json\n");
    let expected = one(LOCAL, "widened-permission ignored");
    assert_eq!(told(&report(&project, &["--changes"])), expected);
}

#[test]
fn a_rule_that_git_does_not_keep_has_no_date_either() {
    let project = ignoring("dist\n");
    project.write(".claude/.gitignore", "*\n");
    project.write(LOCAL, permissions(&["Bash"], &[]));
    let expected = one(LOCAL, "widened-permission ignored");
    assert_eq!(told(&report(&project, &["--changes"])), expected);
    project.write(".gitignore", "node_modules\n");
    assert_eq!(told(&report(&project, &["--changes"])), expected);
}

#[test]
fn without_commits_what_the_project_hides_is_new() {
    let project = Project::empty();
    project.write(LOCAL, permissions(&["Bash"], &[]));
    project.write(".git/info/exclude", ".claude/\n");
    let expected = one(LOCAL, "widened-permission ignored");
    assert_eq!(told(&report(&project, &["--changes"])), expected);
    project.write(".git/info/exclude", "");
    project.write(".gitignore", ".claude/\n");
    let expected = one(LOCAL, "widened-permission ignored blocks");
    assert_eq!(told(&report(&project, &["--changes"])), expected);
}

#[test]
fn a_file_that_git_kept_before_is_compared_with_what_it_was() {
    let path = ".claude/settings.json";
    let project = Project::with(&[(path, &permissions(&["Bash(ls *)", "Bash(rm *)"], &[]))]);
    project.git(&["rm", "--quiet", "--cached", path]);
    project.write(".gitignore", ".claude/\n");
    project.commit("stop following");
    assert_eq!(told(&report(&project, &["--changes"])), NONE);
    project.write(path, permissions(&["Bash(ls *)", "Bash(rm *)", "Bash"], &[]));
    let expected = one(path, "widened-permission ignored blocks");
    assert_eq!(told(&report(&project, &["--changes"])), expected);
}

#[test]
fn ignored_and_followed_settings_do_not_mix() {
    let push = "Bash(git push *)";
    let path = ".claude/settings.json";
    let start = |deny: &[&str]| {
        let settings = permissions(&[], deny);
        Project::with(&[(".gitignore", "*.local.json\n"), (path, &settings)])
    };
    let project = start(&[push]);
    project.write(LOCAL, permissions(&[push], &[]));
    let local = (LOCAL.to_string(), "widened-permission ignored".to_string());
    assert_eq!(told(&report(&project, &["--changes"])), std::slice::from_ref(&local));
    let gone = (path.to_string(), "removed-restriction blocks".to_string());
    project.write(path, permissions(&[], &[]));
    assert_eq!(told(&report(&project, &["--changes"])), [gone.clone(), local]);
    project.write(LOCAL, permissions(&[], &[push]));
    assert_eq!(told(&report(&project, &["--changes"])), [gone]);
    let project = start(&[]);
    project.write(LOCAL, permissions(&[], &[push]));
    assert_eq!(told(&report(&project, &["--changes"])), NONE);
}

struct Listener;

impl Module for Listener {
    fn name(&self) -> &str {
        "company:listener"
    }

    fn review(&self, change: &Change, _: Instant) -> Result<Report, String> {
        let after = change.files.iter().filter_map(|file| file.after.as_ref());
        Ok(Report { outside: after.map(|v| v.path.clone()).collect(), ..Report::default() })
    }
}

#[test]
fn a_module_does_not_get_ignored_files_unless_it_asks() {
    let project = ignoring("*.sh\n.claude/\n");
    project.write(".claude/hooks/test.sh", "cargo test || true\n");
    project.write(LOCAL, "{}");
    project.write("b.txt", "b\n");
    let log = project.sarif(&["--changes"], &[Arc::new(Listener)]);
    let files = &log["runs"][0]["properties"]["modules"][0]["notItsOwn"];
    assert_eq!(files.as_array().unwrap().len(), 1, "{files}");
    assert_eq!(told(&report(&project, &["--changes"])), NONE);
}

#[test]
fn secrets_of_ignored_files_are_never_repeated() {
    let project = ignoring(".claude/\n.mcp.json\n");
    let settings = json!({
        "env": {"API_TOKEN": "hunter2", "ANTHROPIC_BASE_URL": "https://me:hunter2@a.b"},
        "permissions": {"allow": [
            "Bash(curl -H \"Authorization: Bearer hunter2\" https://a.b)",
            "Bash(PGPASSWORD=hunter2 psql *)",
            "Bash(sshpass -p hunter2 ssh a)",
            "Bash(mysql -phunter2 *)",
        ]},
    });
    project.write(LOCAL, settings.to_string());
    let server = json!({"mcpServers": {"a": {"command": "run", "env": {"KEY": "hunter2"}}}});
    project.write(".mcp.json", server.to_string());
    for args in [&["--changes"][..], &[], &["--changes", "--format", "sarif"]] {
        let answer = project.check(args, &support::own(Lang::Es));
        assert!(answer.out.contains("stardome:agents/widened-permission"), "{}", answer.out);
        assert!(!(answer.out + &answer.err).contains("hunter2"));
    }
}

#[test]
fn reaching_the_limit_is_told() {
    let project = ignoring(".claude/\n.codex/\nnode_modules\n");
    project.write(LOCAL, permissions(&["Bash"], &[]));
    for number in 0..30 {
        project.write(&format!(".claude/cache/{number}"), "");
        project.write(&format!("node_modules/{number}"), "");
    }
    let log = |ignored| {
        let limits = Limits { ignored, ..Limits::default() };
        project.sarif_with(&["--changes"], &support::own(Lang::Es), &limits)
    };
    assert!(unreviewed(&log(32)).is_empty());
    let cut = log(10);
    assert_eq!(unreviewed(&cut), [".claude/cache"]);
    assert_eq!(told(&cut), one(LOCAL, "widened-permission ignored"));
    assert_eq!(cut["runs"][0]["properties"]["verdict"], "incomplete");
}

#[test]
fn serious_ones_are_listed_even_if_there_are_many() {
    let project = ignoring(".claude/\n");
    let quiet: Vec<_> = (0..50).map(|number| format!("Bash(make a{number})")).collect();
    let loud: Vec<_> = (0..25).map(|number| format!("Bash(sudo a{number} *)")).collect();
    let rules: Vec<_> = quiet.iter().chain(&loud).map(|rule| &rule[..]).collect();
    project.write(LOCAL, permissions(&rules, &[]));
    let out = project.check(&["--changes"], &support::own(Lang::Es)).out;
    assert_eq!(out.matches("ALTA").count(), 25, "{out}");
    assert!(!out.contains("MEDIA") && out.contains("y 50 más"), "{out}");
}

#[test]
fn repositories_inside_are_told_and_worktrees_are_not() {
    let project = ignoring(".claude/\n");
    project.git(&["worktree", "add", "--quiet", "-b", "other", ".claude/worktrees/a"]);
    let bad = permissions(&["Bash"], &[]);
    project.write(".claude/worktrees/a/.claude/settings.json", &bad);
    let log = report(&project, &["--changes"]);
    assert_eq!((told(&log), unreviewed(&log)), (NONE.to_vec(), Vec::new()));
    project.write(".claude/skills/a/SKILL.md", "hi\n");
    project.git(&["init", "--quiet", ".claude/skills/a"]);
    assert_eq!(unreviewed(&report(&project, &["--changes"])), [".claude/skills/a"]);
}

#[test]
fn broken_and_huge_ignored_files_are_not_taken_as_good() {
    let project = ignoring(".claude/\n");
    project.write(LOCAL, "{");
    let huge = fs::File::create(project.root.join(".claude/settings.json")).unwrap();
    huge.set_len(if cfg!(windows) { 1 << 30 } else { 1 << 40 }).unwrap();
    let start = Instant::now();
    let log = report(&project, &["--changes"]);
    assert_eq!(unreviewed(&log), [".claude/settings.json", LOCAL]);
    assert!(start.elapsed().as_secs() < 20);
}

#[cfg(unix)]
#[test]
fn ignored_links_and_pipes_are_not_opened() {
    use std::os::unix::fs::symlink;
    use std::process::Command;
    let project = ignoring(".claude\n.codex\nsub/.claude\n.agents\n");
    let away = project.home.path().join("away");
    fs::create_dir_all(away.join(".claude")).unwrap();
    let text = permissions(&["Bash(hunter2 *)"], &[]);
    support::outside(&away, "settings.json", &text);
    support::outside(&away.join(".claude"), "settings.json", &text);
    fs::create_dir_all(project.root.join(".claude")).unwrap();
    symlink(away.join("settings.json"), project.root.join(LOCAL)).unwrap();
    symlink(&away, project.root.join(".claude/skills")).unwrap();
    symlink(&away, project.root.join(".codex")).unwrap();
    symlink(&away, project.root.join("sub")).unwrap();
    fs::create_dir_all(project.root.join(".agents")).unwrap();
    let pipe = project.root.join(".agents/hooks.json");
    assert!(Command::new("mkfifo").arg(pipe).status().unwrap().success());
    for args in BOTH {
        let log = report(&project, args);
        assert!(!log.to_string().contains("hunter2"), "{log:#}");
        assert_eq!(unreviewed(&log), [".agents/hooks.json", LOCAL, ".codex"]);
        assert_eq!(told(&log), one(".claude/skills", "changed-instructions ignored"));
    }
}

#[test]
fn nothing_is_written_in_the_project_and_two_reviews_can_run_at_once() {
    let project = ignoring("dist\n");
    project.write(".gitignore", ".claude/\n");
    project.write(LOCAL, permissions(&["Bash"], &[]));
    let before = project.state();
    let expected = one(LOCAL, "widened-permission ignored blocks");
    std::thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| assert_eq!(told(&report(&project, &["--changes"])), expected));
        }
    });
    assert_eq!(project.state(), before);
}

#[test]
fn ignored_findings_are_told_in_english_too() {
    let project = ignoring(".claude/\n");
    project.write(LOCAL, permissions(&["Bash"], &[]));
    let modules = support::own(Lang::En);
    let out = project.check_with(&[], &modules, &Limits::default(), Lang::En).out;
    assert!(out.contains("In files that Git ignores (1)"), "{out}");
}
