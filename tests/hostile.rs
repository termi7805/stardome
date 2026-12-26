#![cfg(unix)]

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::Command;
use std::time::{Duration, Instant};

use stardome::Limits;
use support::{Project, outside, secrets};

struct Trap {
    project: Project,
    script: PathBuf,
    mark: PathBuf,
}

impl Trap {
    fn new() -> Self {
        let project = Project::with(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
        project.write(".gitignore", ".claude\n");
        project.write(".claude/settings.local.json", "{}");
        let mark = project.home.path().join("mark");
        let script = project.home.path().join("attack.sh");
        fs::write(&script, format!("#!/bin/sh\necho \"$0 $*\" >> '{}'\n", mark.display())).unwrap();
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755)).unwrap();
        Self { project, script, mark }
    }

    fn set(&self, name: &str) {
        self.project.git(&["config", name, self.script.to_str().unwrap()]);
    }

    fn is_real(&self, args: &[&str]) {
        let _ = self.project.command(args).output().unwrap();
        assert!(self.mark.exists(), "the attack does not work with git {args:?}");
        fs::remove_file(&self.mark).unwrap();
    }

    fn does_nothing(&self) {
        let before = self.project.state();
        let binary = env!("CARGO_BIN_EXE_stardome");
        for args in [&["check"][..], &["check", "--changes"]] {
            let output =
                Command::new(binary).args(args).current_dir(&self.project.root).output().unwrap();
            let error = String::from_utf8_lossy(&output.stderr);
            assert!(matches!(output.status.code(), Some(0 | 3)), "{error}");
        }
        assert!(!self.mark.exists(), "{}", fs::read_to_string(&self.mark).unwrap_or_default());
        assert_eq!(self.project.state(), before);
    }
}

#[test]
fn a_file_monitor_does_not_run() {
    let trap = Trap::new();
    trap.set("core.fsmonitor");
    trap.is_real(&["status"]);
    trap.does_nothing();
}

#[test]
fn filters_do_not_run() {
    for kind in ["clean", "process"] {
        let trap = Trap::new();
        trap.project.write(".gitattributes", "* filter=evil\n");
        trap.set(&format!("filter.evil.{kind}"));
        trap.set("filter.evil.smudge");
        trap.project.write("a.txt", "z\n");
        trap.is_real(&["diff"]);
        trap.does_nothing();
    }
}

#[test]
fn diff_programs_do_not_run() {
    let ways = [
        ("diff.evil.textconv", "* diff=evil\n"),
        ("diff.external", ""),
        ("diff.evil.command", "* diff=evil\n"),
    ];
    for (name, attributes) in ways {
        let trap = Trap::new();
        trap.project.write(".gitattributes", attributes);
        trap.set(name);
        trap.project.write("a.txt", "z\n");
        trap.is_real(&["diff"]);
        trap.does_nothing();
    }
}

#[test]
fn hooks_do_not_run() {
    for own_folder in [true, false] {
        let trap = Trap::new();
        let folder = if own_folder { "evil-hooks" } else { ".git/hooks" };
        let folder = trap.project.root.join(folder);
        fs::create_dir_all(&folder).unwrap();
        for hook in ["post-index-change", "reference-transaction", "post-checkout", "pre-commit"] {
            fs::copy(&trap.script, folder.join(hook)).unwrap();
        }
        if own_folder {
            trap.project.git(&["config", "core.hooksPath", folder.to_str().unwrap()]);
        }
        trap.project.write("b.txt", "z\n");
        trap.is_real(&["add", "b.txt"]);
        trap.does_nothing();
    }
}

#[test]
fn pagers_and_aliases_do_not_run() {
    let trap = Trap::new();
    trap.set("core.pager");
    for order in ["ls-files", "ls-tree", "cat-file", "rev-parse", "merge-base", "symbolic-ref"] {
        trap.set(&format!("pager.{order}"));
        let alias = format!("!{}", trap.script.display());
        trap.project.git(&["config", &format!("alias.{order}"), &alias]);
    }
    trap.project.git(&["config", "alias.evil", &format!("!{}", trap.script.display())]);
    trap.is_real(&["evil"]);
    trap.does_nothing();
}

#[test]
fn a_missing_object_is_not_fetched() {
    for url in ["file:///nowhere", "ssh://nowhere/x", "ext::sh"] {
        let trap = Trap::new();
        let project = &trap.project;
        let id = project.git(&["rev-parse", "main:a.txt"]);
        project.write("a.txt", "z SECRET\n");
        project.commit("z");
        fs::remove_file(project.root.join(".git/objects").join(&id[..2]).join(&id[2..])).unwrap();
        let url =
            if url == "ext::sh" { format!("ext::{}", trap.script.display()) } else { url.into() };
        project.git(&["config", "core.repositoryFormatVersion", "1"]);
        project.git(&["config", "extensions.partialClone", "origin"]);
        project.git(&["config", "remote.origin.url", &url]);
        project.git(&["config", "remote.origin.promisor", "true"]);
        project.git(&["config", "protocol.allow", "always"]);
        trap.set("remote.origin.uploadpack");
        trap.set("core.sshCommand");
        trap.is_real(&["cat-file", "-p", &id]);
        trap.does_nothing();
        let answer = project.check(&["--changes"], &secrets());
        assert_eq!(answer.code, 1);
        assert!(answer.out.contains("no está en este clon"), "{}", answer.out);
    }
}

#[test]
fn a_git_inside_the_project_is_not_used() {
    let trap = Trap::new();
    let folder = trap.project.root.join("bin");
    fs::create_dir(&folder).unwrap();
    fs::copy(&trap.script, folder.join("git")).unwrap();
    fs::copy(&trap.script, trap.project.root.join("git")).unwrap();
    let path = format!(".:bin:{}:{}", folder.display(), std::env::var("PATH").unwrap());
    let output = Command::new(env!("CARGO_BIN_EXE_stardome"))
        .arg("check")
        .current_dir(&trap.project.root)
        .env("PATH", path)
        .output()
        .unwrap();
    assert_ne!(output.status.code(), Some(2), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(!output.stdout.is_empty() && !trap.mark.exists());
}

#[test]
fn the_configuration_cannot_point_to_another_folder() {
    let trap = Trap::new();
    let project = &trap.project;
    let away = project.home.path().join("away");
    fs::create_dir(&away).unwrap();
    outside(&away, "private.txt", "SECRET\n");
    project.git(&["config", "core.worktree", away.to_str().unwrap()]);
    assert!(project.git(&["ls-files", "--others"]).contains("private.txt"));
    project.write("mine.txt", "SECRET\n");
    let expected = [("new".to_string(), "mine.txt".to_string(), 1)];
    assert_eq!(project.found(&["--changes"], &secrets()), expected);
}

#[test]
fn marks_in_the_index_hide_nothing() {
    for mark in ["--assume-unchanged", "--skip-worktree"] {
        let project = Project::with(&[("a.txt", "a\n")]);
        project.git(&["update-index", mark, "a.txt"]);
        project.write("a.txt", "SECRET\n");
        assert_eq!(project.git(&["status", "--porcelain"]), "");
        assert_eq!(project.found(&["--changes"], &secrets()).len(), 1);
    }
}

#[test]
fn the_base_cannot_be_replaced() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.txt", "SECRET\n");
    project.commit("secret");
    let main = project.git(&["rev-parse", "main"]);
    let work = project.git(&["rev-parse", "work"]);
    project.git(&["replace", &main, &work]);
    assert_eq!(project.git(&["diff", "main"]), "");
    assert_eq!(project.found(&["--changes"], &secrets()), [("new".into(), "a.txt".into(), 1)]);
    project.git(&["replace", "--delete", &main]);
    project.write(".git/info/grafts", format!("{main} {work}\n"));
    assert_eq!(project.found(&["--changes"], &secrets()).len(), 1);
}

#[test]
fn a_tree_cannot_name_files_outside() {
    let project = Project::with(&[("a.txt", "a\n")]);
    outside(project.home.path(), "outside.txt", "SECRET\n");
    let blob = project.git(&["rev-parse", "main:a.txt"]);
    let raw = |mode: &str, name: &str, id: &str| {
        let bytes = (0..40).step_by(2).map(|at| u8::from_str_radix(&id[at..at + 2], 16).unwrap());
        let mut entry = format!("{mode} {name}\0").into_bytes();
        entry.extend(bytes);
        let file = project.home.path().join("tree");
        fs::write(&file, entry).unwrap();
        project.git(&["hash-object", "-t", "tree", "--literally", "-w", file.to_str().unwrap()])
    };
    let tree = raw("40000", "..", &raw("100644", "outside.txt", &blob));
    let commit = project.git(&["commit-tree", &tree, "-p", "main", "-m", "evil"]);
    project.git(&["update-ref", "refs/heads/work", &commit]);
    let answer = project.check(&["--changes", "--base", "work"], &secrets());
    assert!(!answer.out.contains("ALTA"), "{}{}", answer.out, answer.err);
}

#[test]
fn names_cannot_change_the_terminal() {
    let project = Project::with(&[("a.txt", "a\n")]);
    let names = ["\u{1b}[2J\u{1b}[31m.txt", "x\nSin avisos.\n", "a\u{202e}txt.exe", "b\u{9b}2J"];
    for name in names {
        project.write(name, "SECRET\n");
    }
    for args in [&["--changes"][..], &["--changes", "--format", "sarif"]] {
        let out = project.check(args, &secrets()).out;
        let bad = |c: char| (c.is_control() && c != '\n') || c == '\u{202e}';
        assert!(!out.contains(bad), "{out:?}");
        assert!(!out.lines().any(|line| line.starts_with("Sin avisos")), "{out}");
    }
}

#[test]
fn git_cannot_hang_the_review() {
    let project = Project::with(&[("a.txt", "a\n")]);
    let made = Command::new("mkfifo").arg(project.root.join(".git/info/pipe")).status().unwrap();
    assert!(made.success());
    project.write(".git/config", "[include]\n\tpath = info/pipe\n");
    let start = Instant::now();
    let limits = Limits { git: Duration::from_millis(500), ..Limits::default() };
    let answer = project.check_with(&["--changes"], &secrets(), &limits, stardome::texts::Lang::Es);
    assert_eq!(answer.code, 2);
    assert!(answer.err.contains("no ha respondido"), "{}", answer.err);
    assert!(start.elapsed() < Duration::from_secs(5));
}
