mod support;

use std::fs;

use stardome::Limits;
use support::{Project, outside, secrets, unreviewed};

fn new(path: &str, line: u64) -> (String, String, u64) {
    ("new".into(), path.into(), line)
}

fn known(path: &str, line: u64) -> (String, String, u64) {
    ("unchanged".into(), path.into(), line)
}

#[test]
fn every_kind_of_pending_work_counts() {
    let project = Project::with(&[("old.txt", "SECRET\n"), ("both.txt", "a\n")]);
    project.write("committed.txt", "SECRET\n");
    project.commit("work");
    project.write("staged.txt", "SECRET\n");
    project.git(&["add", "staged.txt"]);
    project.write("both.txt", "a\nSECRET\n");
    project.write("sub/new.txt", "SECRET\n");
    project.write(".gitignore", "ignored.txt\n");
    project.write("ignored.txt", "SECRET\n");
    let expected =
        [new("both.txt", 2), new("committed.txt", 1), new("staged.txt", 1), new("sub/new.txt", 1)];
    assert_eq!(project.found(&["--changes"], &secrets()), expected);
    let everything = project.found(&[], &secrets());
    assert_eq!(everything.len(), 5);
    assert!(everything.iter().all(|(state, ..)| state == "-"));
}

#[test]
fn it_works_from_any_folder_of_the_project() {
    let project = Project::with(&[("a/b/x.txt", "\n")]);
    project.write("new.txt", "SECRET\n");
    let inside = project.at(project.root.join("a/b"));
    assert_eq!(inside.found(&["--changes"], &secrets()), [new("new.txt", 1)]);
}

#[test]
fn what_is_staged_counts_even_if_the_file_no_longer_has_it() {
    let project = Project::with(&[("a.txt", "a\n"), ("b.txt", "b\n")]);
    project.write("a.txt", "a\nSECRET\n");
    project.write("b.txt", "b\nSECRET\n");
    project.git(&["add", "--all"]);
    project.write("a.txt", "a\n");
    assert_eq!(project.found(&["--changes"], &secrets()), [new("a.txt", 2), new("b.txt", 2)]);
    let answer = project.check(&["--changes"], &secrets());
    assert_eq!(answer.out.matches("lo preparado para el commit").count(), 1, "{}", answer.out);
    assert_eq!(project.found(&[], &secrets()).len(), 2);
}

#[test]
fn the_base_is_where_the_branches_split() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("mine.txt", "SECRET\n");
    project.commit("mine");
    project.git(&["checkout", "--quiet", "main"]);
    project.write("theirs.txt", "SECRET\n");
    project.commit("theirs");
    project.git(&["checkout", "--quiet", "work"]);
    assert_eq!(project.found(&["--changes"], &secrets()), [new("mine.txt", 1)]);
}

#[test]
fn the_base_is_guessed_with_a_clear_order() {
    let project = Project::with(&[("a.txt", "a\n")]);
    let name = |project: &Project| {
        let log = project.sarif(&["--changes"], &secrets());
        log["runs"][0]["properties"]["base"]["name"].as_str().unwrap().to_string()
    };
    assert_eq!(name(&project), "main");
    let clone = project.home.path().join("clone");
    project.git(&["clone", "--quiet", ".", clone.to_str().unwrap()]);
    let clone = project.at(clone);
    assert_eq!(name(&clone), "origin/work");
    clone.git(&["remote", "set-head", "origin", "--delete"]);
    assert_eq!(name(&clone), "origin/main");
}

#[test]
fn without_a_clear_base_it_asks_for_one() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.git(&["branch", "master"]);
    let answer = project.check(&["--changes"], &secrets());
    assert_eq!((answer.code, answer.out.as_str()), (2, ""));
    assert!(answer.err.contains("main, master") && answer.err.contains("--base"));
    project.git(&["branch", "-D", "main", "master"]);
    let answer = project.check(&["--changes"], &secrets());
    assert_eq!(answer.code, 2);
    assert!(answer.err.contains("--base"));
    assert_eq!(project.check(&["--changes", "--base", "HEAD"], &secrets()).code, 0);
    for wrong in ["nothing", "--output=x", "HEAD:a.txt"] {
        let base = format!("--base={wrong}");
        assert_eq!(project.check(&["--changes", &base], &secrets()).code, 2, "{wrong}");
    }
}

#[test]
fn a_repository_without_commits_is_all_new() {
    let project = Project::empty();
    assert_eq!(project.check(&["--changes"], &secrets()).code, 0);
    project.write("a.txt", "SECRET\n");
    project.git(&["add", "a.txt"]);
    project.write("b.txt", "SECRET\n");
    assert_eq!(project.found(&["--changes"], &secrets()), [new("a.txt", 1), new("b.txt", 1)]);
}

#[test]
fn a_loose_head_works_and_a_broken_one_is_told() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("b.txt", "SECRET\n");
    project.commit("b");
    project.git(&["checkout", "--quiet", "--detach"]);
    assert_eq!(project.found(&["--changes"], &secrets()), [new("b.txt", 1)]);
    project.write(".git/HEAD", format!("{}\n", "1".repeat(40)));
    assert_eq!(project.check(&["--changes"], &secrets()).code, 2);
}

#[test]
fn a_shallow_clone_without_the_split_says_so() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("b.txt", "SECRET\n");
    project.commit("b");
    let url = format!("file://{}", project.root.display());
    let clone = project.home.path().join("clone");
    let clone_path = clone.to_str().unwrap();
    project.git(&["clone", "--quiet", "--depth=1", "--no-single-branch", &url, clone_path]);
    let clone = project.at(clone);
    clone.git(&["remote", "set-head", "origin", "main"]);
    let answer = clone.check(&["--changes"], &secrets());
    assert_eq!(answer.code, 2);
    assert!(answer.err.contains("--unshallow"), "{}", answer.err);
    assert_eq!(clone.found(&[], &secrets()).len(), 1);
}

#[test]
fn a_worktree_is_reviewed_on_its_own() {
    let project = Project::with(&[("a.txt", "a\n")]);
    let other = project.home.path().join("other");
    project.git(&["worktree", "add", "--quiet", "-b", "other", other.to_str().unwrap(), "main"]);
    let other = project.at(other);
    other.write("b.txt", "SECRET\n");
    assert_eq!(other.found(&["--changes"], &secrets()), [new("b.txt", 1)]);
    assert!(project.found(&["--changes"], &secrets()).is_empty());
    let inner = project.root.join("trees/inner");
    project.git(&["worktree", "add", "--quiet", "-b", "inner", inner.to_str().unwrap(), "main"]);
    assert_eq!(project.check(&["--changes"], &secrets()).code, 0);
}

#[test]
fn a_submodule_is_told_only_when_it_has_changed() {
    let library = Project::with(&[("lib.txt", "a\n")]);
    let project = Project::with(&[("a.txt", "a\n")]);
    project.git(&["checkout", "--quiet", "main"]);
    project.git(&["submodule", "--quiet", "add", library.root.to_str().unwrap(), "lib"]);
    project.commit("lib");
    project.git(&["checkout", "--quiet", "-B", "work"]);
    let missing = |args: &[&str]| unreviewed(&project.sarif(args, &secrets()));
    assert!(missing(&["--changes"]).is_empty());
    assert_eq!(missing(&[]), ["lib"]);
    project.write("lib/new.txt", "SECRET\n");
    assert_eq!(missing(&["--changes"]), ["lib"]);
    assert_eq!(project.check(&["--changes"], &secrets()).code, 3);
    let inner = project.at(project.root.join("lib"));
    inner.commit("new");
    assert_eq!(missing(&["--changes"]), ["lib"]);
    project.commit("lib moves");
    assert_eq!(missing(&["--changes"]), ["lib"]);
}

#[test]
fn another_repository_inside_is_told() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("inner/x.txt", "SECRET\n");
    let inner = project.at(project.root.join("inner"));
    inner.git(&["init", "--quiet"]);
    inner.commit("x");
    assert_eq!(unreviewed(&project.sarif(&["--changes"], &secrets())), ["inner"]);
}

#[test]
fn renames_moves_and_copies() {
    let body = "one\ntwo\nthree\nfour\nSECRET\n";
    let project = Project::with(&[("a.txt", body), ("c.txt", "x\ny\nSECRET\n")]);
    project.git(&["mv", "a.txt", "b.txt"]);
    project.write("b.txt", format!("zero\n{body}"));
    assert_eq!(project.found(&["--changes"], &secrets()), [known("b.txt", 6)]);
    project.write("c.txt", "x\ny\n");
    project.write("d.txt", "other\n  SECRET\n");
    assert_eq!(project.found(&["--changes"], &secrets()), [known("b.txt", 6), known("d.txt", 2)]);
    project.write("e.txt", "SECRET\n");
    let states = project.found(&["--changes"], &secrets());
    assert_eq!(states.iter().filter(|(state, ..)| state == "new").count(), 1);
}

#[test]
fn a_deleted_file_has_nothing_to_say() {
    let project = Project::with(&[("a.txt", "SECRET\n")]);
    project.remove("a.txt");
    assert!(project.found(&["--changes"], &secrets()).is_empty());
    assert_eq!(project.check(&["--changes"], &secrets()).code, 0);
}

#[test]
fn line_endings_alone_are_not_a_change() {
    let project = Project::with(&[("a.txt", "one\nSECRET\n"), ("b.txt", "one\r\nSECRET\r\n")]);
    project.write("a.txt", "one\r\nSECRET\r\n");
    project.write("b.txt", "one\nSECRET\n");
    assert!(project.found(&["--changes"], &secrets()).is_empty());
    project.write("a.txt", "one\r\nSECRET\r\nSECRET 2\r\n");
    assert_eq!(project.found(&["--changes"], &secrets()), [known("a.txt", 2), new("a.txt", 3)]);
}

#[test]
fn a_null_byte_hides_nothing() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.txt", b"a\0\nSECRET\n");
    assert_eq!(project.found(&["--changes"], &secrets()), [new("a.txt", 2)]);
    assert!(project.check(&["--changes"], &secrets()).out.contains("1 archivo (1 binario)"));
}

#[test]
fn what_is_too_large_is_told_and_only_if_it_changed() {
    let limits = || Limits { file: 100, total: 1000, ..Limits::default() };
    let large = "x".repeat(500);
    let project = Project::with(&[("same.txt", &large), ("grows.txt", "a\n")]);
    project.write("grows.txt", &large);
    let log = project.sarif_with(&["--changes"], &secrets(), &limits());
    assert_eq!(unreviewed(&log), ["grows.txt"]);
    assert_eq!(log["runs"][0]["properties"]["verdict"], "incomplete");
    for number in 0..20 {
        project.write(&format!("many/{number:02}.txt"), "y".repeat(90));
    }
    let log = project.sarif_with(&["--changes"], &secrets(), &limits());
    assert_eq!(unreviewed(&log).len(), 11);
}

#[test]
fn a_large_previous_version_does_not_hide_the_current_one() {
    let project = Project::with(&[("a.txt", &"x".repeat(500))]);
    project.write("a.txt", "SECRET\n");
    let limits = Limits { file: 100, ..Limits::default() };
    let log = project.sarif_with(&["--changes"], &secrets(), &limits);
    assert_eq!(support::results(&log), [new("a.txt", 1)]);
    assert_eq!(unreviewed(&log), ["a.txt"]);
}

#[test]
fn files_kept_apart_by_git_lfs_are_not_a_change() {
    let pointer = "version https://git-lfs.github.com/spec/v1\noid sha256:\
        2d711642b726b04401627ca9fbac32f5c8530fb1903cc4db02258717921a4881\nsize 1\n";
    let project = Project::with(&[("a.bin", pointer)]);
    project.write("a.bin", "x");
    assert_eq!(project.sarif(&["--changes"], &secrets())["runs"][0]["properties"]["files"], 0);
    project.write("a.bin", "SECRET");
    assert_eq!(project.found(&["--changes"], &secrets()), [new("a.bin", 1)]);
}

#[test]
fn a_sparse_checkout_has_not_deleted_anything() {
    let project = Project::with(&[("in/a.txt", "a\n"), ("out/b.txt", "b\n")]);
    project.git(&["sparse-checkout", "set", "--sparse-index", "in"]);
    assert!(!project.root.join("out/b.txt").exists());
    let log = project.sarif(&["--changes"], &secrets());
    assert_eq!(log["runs"][0]["properties"]["files"], 0);
}

#[test]
fn a_conflict_is_reviewed_as_it_is_on_disk() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.txt", "mine SECRET\n");
    project.commit("mine");
    project.git(&["checkout", "--quiet", "main"]);
    project.write("a.txt", "theirs\n");
    project.commit("theirs");
    project.git(&["checkout", "--quiet", "work"]);
    assert!(!project.command(&["merge", "main"]).output().unwrap().status.success());
    assert_eq!(project.found(&["--changes"], &secrets()), [new("a.txt", 2)]);
}

#[test]
fn sha256_repositories_work() {
    let mut project = Project::empty();
    project.root = project.home.path().join("other");
    fs::create_dir(&project.root).unwrap();
    project.git(&["init", "--quiet", "--object-format=sha256"]);
    project.write("same.txt", "SECRET\n");
    project.commit("start");
    project.write("new.txt", "SECRET\n");
    assert_eq!(project.found(&["--changes"], &secrets()), [new("new.txt", 1)]);
}

#[test]
fn outside_a_repository_it_does_not_start() {
    let project = Project::empty();
    outside(project.home.path(), "a.txt", "SECRET\n");
    let answer = project.at(project.home.path().to_path_buf()).check(&[], &secrets());
    assert_eq!((answer.code, answer.out.as_str()), (2, ""));
    assert!(answer.err.contains("repositorio de Git"));
}

#[cfg(target_os = "linux")]
#[test]
fn names_that_are_not_text_work() {
    use std::os::unix::ffi::OsStrExt;
    let project = Project::with(&[("a.txt", "a\n")]);
    let name = std::ffi::OsStr::from_bytes(b"\xff\xfe.txt");
    fs::write(project.root.join(name), "SECRET\n").unwrap();
    assert_eq!(project.found(&["--changes"], &secrets()), [new("%FF%FE.txt", 1)]);
    assert!(project.check(&["--changes"], &secrets()).out.contains("\"\\xff\\xfe.txt\":1:1"));
}

#[cfg(unix)]
#[test]
fn a_link_is_what_it_says_and_not_what_it_points_to() {
    use std::os::unix::fs::symlink;
    let project = Project::with(&[("a.txt", "a\n"), ("dir/b.txt", "b\n")]);
    let secret = outside(project.home.path(), "outside.txt", "SECRET\n");
    fs::create_dir(project.home.path().join("away")).unwrap();
    outside(&project.home.path().join("away"), "b.txt", "SECRET\n");
    project.remove("a.txt");
    symlink(&secret, project.root.join("a.txt")).unwrap();
    fs::remove_dir_all(project.root.join("dir")).unwrap();
    symlink(project.home.path().join("away"), project.root.join("dir")).unwrap();
    symlink("SECRET", project.root.join("loose")).unwrap();
    assert_eq!(project.found(&["--changes"], &secrets()), [new("loose", 1)]);
    assert_eq!(project.found(&[], &secrets()).len(), 1);
}

#[cfg(unix)]
#[test]
fn what_cannot_be_read_is_told() {
    use std::os::unix::fs::PermissionsExt;
    let project = Project::with(&[("a.txt", "a\n"), ("pipe", "a\n")]);
    project.write("closed.txt", "SECRET\n");
    project.write("dir/new.txt", "SECRET\n");
    let set = |path: &str, mode| {
        fs::set_permissions(project.root.join(path), fs::Permissions::from_mode(mode)).unwrap()
    };
    set("closed.txt", 0);
    set("dir", 0);
    if fs::read(project.root.join("closed.txt")).is_ok() {
        return;
    }
    project.remove("pipe");
    let made = std::process::Command::new("mkfifo").arg(project.root.join("pipe")).status();
    assert!(made.unwrap().success());
    let log = project.sarif(&["--changes"], &secrets());
    set("dir", 0o755);
    assert_eq!(unreviewed(&log), ["closed.txt", "pipe"]);
    assert!(log.to_string().contains("could not open directory"), "{log:#}");
}
