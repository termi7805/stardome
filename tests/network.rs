#![cfg(windows)]

mod support;

use std::fmt::Write as _;
use std::fs::{self, File};
use std::io::Write as _;
use std::net::TcpListener;
use std::os::windows::fs::symlink_file;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::{env, thread};

use stardome::Limits;
use stardome::texts::Lang;
use support::Project;

struct Server {
    address: String,
    is_reached: Option<Arc<AtomicBool>>,
}

impl Server {
    fn new(group: usize, number: usize) -> Self {
        let network = env::var("STARDOME_TEST_NETWORK").unwrap_or_else(|_| "127.0".into());
        let address = format!("{network}.{group}.{number}");
        let listener = TcpListener::bind(format!("{address}:445")).ok();
        let is_reached = listener.map(|listener| {
            let mark = Arc::new(AtomicBool::new(false));
            let shared = mark.clone();
            thread::spawn(move || {
                listener.incoming().for_each(|_| shared.store(true, Ordering::SeqCst));
            });
            mark
        });
        Self { address, is_reached }
    }

    fn path(&self) -> String {
        format!("//{}/share/x", self.address)
    }

    fn is_reached(&self) -> bool {
        if let Some(mark) = &self.is_reached {
            return mark.load(Ordering::SeqCst);
        }
        let output = Command::new("netstat").args(["-n", "-p", "TCP"]).output().unwrap();
        assert!(output.status.success());
        String::from_utf8_lossy(&output.stdout).contains(&format!("{}:445 ", self.address))
    }
}

type Set = fn(&Project, &str);

const CASES: [(&str, Set); 13] = [
    ("include.path", |project, target| configure(project, "[include] path", target)),
    ("includeIf", |project, target| {
        configure(project, "[includeIf \"gitdir/i:**\"] path", target);
    }),
    ("core.hooksPath", |project, target| configure(project, "[core] hooksPath", target)),
    ("core.attributesFile", |project, target| configure(project, "[core] attributesFile", target)),
    ("core.excludesFile", |project, target| configure(project, "[core] excludesFile", target)),
    ("core.worktree", |project, target| configure(project, "[core] worktree", target)),
    ("core.fsmonitor", |project, target| configure(project, "[core] fsmonitor", target)),
    ("config.worktree", |project, target| {
        configure(project, "[extensions] worktreeConfig", "true");
        project.write(".git/config.worktree", format!("[include] path = {target}\n"));
    }),
    ("alternates", |project, target| {
        project.write(".git/objects/info/alternates", format!("{target}\n"));
    }),
    ("commondir", |project, target| project.write(".git/commondir", format!("{target}\n"))),
    (".git file", |project, target| {
        fs::rename(project.root.join(".git"), project.home.path().join("old")).unwrap();
        project.write(".git", format!("gitdir: {target}\n"));
    }),
    (".git file inside", |project, target| {
        project.write("sub/.git", format!("gitdir: {target}\n"));
    }),
    ("link", |project, target| {
        let place = project.root.join(".git/info/exclude");
        let _ = fs::remove_file(&place);
        fs::create_dir_all(place.parent().unwrap()).unwrap();
        symlink_file(target.replace('/', "\\"), place).unwrap();
    }),
];

const AS_STARDOME: [&str; 6] = [
    "--git-dir=.git",
    "--work-tree=.",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "core.hooksPath=/dev/null",
];

fn configure(project: &Project, setting: &str, target: &str) {
    let mut file = File::options().append(true).open(project.root.join(".git/config")).unwrap();
    writeln!(file, "{setting} = {target}").unwrap();
}

fn attacked(set: Set, server: &Server) -> Project {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.txt", "b\n");
    set(&project, &server.path());
    project
}

#[test]
fn git_reaches_the_network_and_stardome_does_not() {
    let mut table = String::from("| Setting | Git | Git as Stardome runs it |\n|---|---|---|\n");
    let mut reached = Vec::new();
    for (number, (name, set)) in (1..).zip(CASES) {
        let servers = [1, 2, 3].map(|group| Server::new(group, number));
        let project = attacked(set, &servers[0]);
        for args in [&["status"][..], &["commit", "--allow-empty", "-m", "x"]] {
            let _ = project.command(args).output().unwrap();
        }
        let project = attacked(set, &servers[1]);
        for args in [
            &["ls-files", "--others", "--exclude-standard"][..],
            &["worktree", "list", "--porcelain"],
            &["cat-file", "-e", "0000000000000000000000000000000000000001"],
        ] {
            let _ = project.command(&[&AS_STARDOME, args].concat()).output().unwrap();
        }
        let project = attacked(set, &servers[2]);
        for args in [&["--changes"][..], &["--format", "sarif"], &["--format", "summary"]] {
            let answer = project.check_with(args, &[], &Limits::default(), Lang::En);
            assert_eq!((answer.code, &answer.out[..]), (2, ""), "{name}: {}", answer.err);
            assert!(answer.err.contains("on another computer"), "{name}: {}", answer.err);
        }
        let [plain, same, own] = servers.map(|server| server.is_reached());
        assert!(!own, "{name}: Stardome connected");
        writeln!(table, "| `{name}` | {plain} | {same} |").unwrap();
        reached.extend((plain || same).then_some(name));
    }
    println!("{table}");
    if let Some(place) = env::var_os("GITHUB_STEP_SUMMARY") {
        let mut file = File::options().create(true).append(true).open(place).unwrap();
        writeln!(file, "Does it connect to another computer?\n\n{table}").unwrap();
    }
    assert!(reached.contains(&"include.path"), "the test does not see the connections:\n{table}");
}

#[test]
fn a_project_in_a_chosen_network_folder_is_reviewed() {
    let project = Project::with(&[("a.txt", "a\n")]);
    project.write("a.txt", "b\n");
    let local = project.root.to_str().unwrap().replacen(':', "$", 1);
    let shared = project.at(PathBuf::from(format!(r"\\localhost\{local}")));
    if let Err(error) = fs::read_dir(&shared.root) {
        assert!(env::var_os("GITHUB_ACTIONS").is_none(), "{}: {error}", shared.root.display());
        println!("skipped: the disk is not shared: {error}");
        return;
    }
    let near = project.check_with(&["--changes"], &[], &Limits::default(), Lang::En);
    let answer = shared.check_with(&["--changes"], &[], &Limits::default(), Lang::En);
    assert_ne!(answer.code, 2, "{}", answer.err);
    assert_eq!((answer.code, answer.out), (near.code, near.out), "{}", answer.err);
    configure(&shared, "[core] excludesFile", "//127.0.4.1/share/x");
    let other = project.at(PathBuf::from(format!(r"\\127.0.0.1\{local}")));
    let answer = other.check_with(&["--changes"], &[], &Limits::default(), Lang::En);
    assert!(answer.code == 2 && answer.err.contains("127.0.4.1"), "{}", answer.err);
}

#[test]
fn junctions_inside_the_computer_do_not_stop_the_review() {
    let project = Project::with(&[("a.txt", "a\n"), ("store/a/b.txt", "b\n")]);
    fs::create_dir(project.root.join("modules")).unwrap();
    let made = Command::new("cmd")
        .args(["/c", "mklink", "/J", "modules\\a", "store\\a"])
        .current_dir(&project.root)
        .output()
        .unwrap();
    assert!(made.status.success());
    let answer = project.check_with(&["--changes"], &[], &Limits::default(), Lang::En);
    assert_ne!(answer.code, 2, "{}", answer.err);
}
