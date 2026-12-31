use std::cell::RefCell;
use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::process::Command;

use tempfile::TempDir;

use super::*;

const LONG: Duration = Duration::from_secs(60);

enum Item {
    File(Vec<u8>),
    Folder,
    Link(String),
    Broken,
}

#[derive(Default)]
struct Fake {
    items: BTreeMap<String, Item>,
    touched: RefCell<Vec<String>>,
}

impl Fake {
    fn project(root: &str) -> Self {
        let mut fake = Self::default();
        for name in ["HEAD", "config", "objects/info/packs", "refs/heads/main", "info/exclude"] {
            fake.file(&format!("{root}/.git/{name}"), "");
        }
        fake
    }

    fn put(&mut self, place: &str, item: Item) {
        let place = Place::chosen(place).unwrap();
        let mut folder = place.parent();
        while !folder.parts.is_empty() {
            self.items.entry(folder.shown().to_lowercase()).or_insert(Item::Folder);
            folder = folder.parent();
        }
        self.items.insert(place.shown().to_lowercase(), item);
    }

    fn file(&mut self, place: &str, text: &str) {
        self.put(place, Item::File(text.into()));
    }

    fn point(&mut self, place: &str, target: &str) {
        self.put(place, Item::Link(target.into()));
    }

    fn find(&self, place: &str) -> io::Result<&Item> {
        self.touched.borrow_mut().push(place.to_string());
        self.items.get(&place.to_lowercase()).ok_or(ErrorKind::NotFound.into())
    }
}

impl Disk for Fake {
    fn kind(&self, place: &str) -> io::Result<Kind> {
        Ok(match self.find(place)? {
            Item::File(_) => Kind::File,
            Item::Folder => Kind::Folder,
            Item::Link(_) => Kind::Link,
            Item::Broken => return Err(ErrorKind::PermissionDenied.into()),
        })
    }

    fn link(&self, place: &str) -> io::Result<String> {
        match self.find(place)? {
            Item::Link(target) => Ok(target.clone()),
            _ => Err(ErrorKind::InvalidInput.into()),
        }
    }

    fn read(&self, place: &str) -> io::Result<Vec<u8>> {
        match self.find(place)? {
            Item::File(bytes) => Ok(bytes.clone()),
            _ => Err(ErrorKind::PermissionDenied.into()),
        }
    }

    fn list(&self, place: &str) -> io::Result<Vec<(String, Kind)>> {
        let start = place.trim_end_matches('/').to_lowercase() + "/";
        let inside = self.items.iter().filter_map(|(place, item)| {
            let name = place.strip_prefix(&start).filter(|name| !name.contains('/'))?;
            let kind = match item {
                Item::File(_) | Item::Broken => Kind::File,
                Item::Folder => Kind::Folder,
                Item::Link(_) => Kind::Link,
            };
            Some((name.to_string(), kind))
        });
        Ok(inside.collect())
    }
}

fn look_in(fake: &Fake, roots: &[&str]) -> Result<(), Stop> {
    let roots: Vec<_> = roots.iter().map(|root| Place::chosen(root).unwrap()).collect();
    let homes = [Place::chosen(r"C:\Users\ana").unwrap()];
    let answer = examine(fake, &roots, &homes, Instant::now() + LONG);
    let shares: Vec<_> = roots.iter().filter_map(Place::share).collect();
    for place in fake.touched.borrow().iter() {
        let share = Place::chosen(place).unwrap();
        assert!(share.share().is_none_or(|one| shares.contains(&one)), "touched {place}");
    }
    answer
}

fn look(fake: &Fake) -> Result<(), Stop> {
    look_in(fake, &[r"\\?\C:\p"])
}

fn configured(text: &str) -> Result<(), Stop> {
    let mut fake = Fake::project("C:/p");
    fake.file("C:/p/.git/config", text);
    look(&fake)
}

fn network(answer: Result<(), Stop>) -> (String, String) {
    match answer {
        Err(Stop::Network { cause, target }) => (cause, target),
        other => panic!("{other:?}"),
    }
}

fn is_unclear(answer: &Result<(), Stop>) -> bool {
    matches!(answer, Err(Stop::Unclear(_)))
}

#[test]
fn an_ordinary_repository_is_reviewed() {
    let text = "[core]\n\trepositoryformatversion = 0\n\tbare = false\n\thooksPath = .husky\n\
        \texcludesFile = ~/.gitignore\n\tattributesFile = C:/Users/ana/attributes\n\
        [remote \"origin\"]\n\turl = //nas/code/p.git\n\tfetch = +refs/heads/*:refs/x/*\n\
        [remote \"web\"]\n\turl = https://example.com//p.git\n\
        [submodule \"s\"]\n\turl = \\\\\\\\nas\\\\s\n[branch \"main\"]\n\tremote = //nas/code/p.git\n\
        [diff \"x\"]\n\txfuncname = \"\\\\\\\\(x\"\n[include]\n\tpath = ../shared\n\tpath = missing\n";
    assert_eq!(configured(text), Ok(()));
}

#[test]
fn every_setting_that_opens_a_file_is_looked_at() {
    for (section, key) in [
        ("[include]", "path"),
        ("[includeIf \"gitdir:C:/other/\"]", "path"),
        ("[includeIf \"onbranch:x\"]", "path"),
        ("[core]", "hooksPath"),
        ("[core]", "attributesFile"),
        ("[core]", "excludesFile"),
        ("[core]", "worktree"),
        ("[core]", "fsmonitor"),
        ("[CORE]", "HOOKSPATH"),
        ("[some]", "newSetting"),
        ("[submodule \"x\"]", "gitdir"),
    ] {
        let answer = configured(&format!("{section}\n\t{key} = //srv/x/file\n"));
        let (cause, target) = network(answer);
        assert!(cause.to_lowercase().contains(&key.to_lowercase()), "{cause}");
        assert!(cause.contains(".git/config"), "{cause}");
        assert_eq!(target, "//srv/x/file");
    }
    network(configured("[extensions]\nrefStorage = reftable:////srv/x\n"));
}

#[test]
fn every_way_to_write_a_network_path_is_known() {
    for value in [
        "//srv/x",
        r"\\\\srv\\x",
        r"/\\srv/x",
        r"\\/srv\\x",
        r"\\\\?\\UNC\\srv\\x",
        "//?/unc/srv/x",
        r"\\\\.\\UNC\\srv\\x",
        r"\\\\.\\pipe\\x",
        r"\\\\?\\GLOBALROOT\\Device\\Mup\\srv\\x",
        r"\\??\\UNC\\srv\\x",
        "//./C:/../UNC/srv/x",
        "///srv/x",
        "//srv",
        "//localhost/c$/x",
        "//wsl.localhost/Ubuntu/x",
        "//srv@8080/x",
        "\"//srv/x\"",
        "/\"/srv\"/x",
        "\"\"//srv/x ; why",
        "/\\\n/srv/x",
        ":(optional)//srv/x",
        "%(prefix)///srv/x",
        "//C:/x",
    ] {
        for key in ["[include] path", "[core] excludesFile", "[other \"a.b\"] thing"] {
            let answer = configured(&format!("{key} = {value}\n"));
            assert!(matches!(answer, Err(Stop::Network { .. })), "{key} = {value}: {answer:?}");
        }
    }
}

#[test]
fn paths_of_this_computer_are_not_network_paths() {
    for value in [
        "C:/x",
        r"C:\\x",
        r"\\\\?\\C:\\x",
        r"\\\\.\\C:\\x",
        "/x",
        "a//b",
        "\"x //srv/x\"",
        "x # //srv/x",
        "~//srv/x",
        "C://srv/x",
        "/dev/null",
        "../../../../../srv/x",
        r"\\\\?\\Volume{0a1b2c3d-0000-0000-0000-100000000000}\\x",
    ] {
        for key in ["[include] path", "[core] excludesFile", "[other] thing"] {
            let answer = configured(&format!("{key} = {value}\n"));
            assert_eq!(answer, Ok(()), "{key} = {value}");
        }
    }
}

#[test]
fn what_is_not_understood_stops_the_review() {
    for text in [
        "[core\n",
        "[core]\n\tpath = \"x\n",
        "[core]\n\tpath = \\q\n",
        "[core]\n\tpath ? x\n",
        "[core \"x]\n",
        "?\n",
        "[include]\n\tpath = C:x\n",
        "[include]\n\tpath = ~other/x\n",
        "[include]\n\tpath = %(prefix)/x\n",
        "[include]\n\tpath = a:b\n",
        "[include]\n\tpath = COM1\n",
        "[include]\n\tpath = a/... /b\n",
        "[include]\n\tpath = config\n",
        "[include]\n\tpath = \" //srv/x\"\n",
    ] {
        let answer = configured(text);
        assert!(is_unclear(&answer), "{text}: {answer:?}");
    }
    let mut fake = Fake::project("C:/p");
    fake.put("C:/p/.git/config", Item::Broken);
    assert!(is_unclear(&look(&fake)));
}

#[test]
fn includes_are_followed_wherever_they_lead() {
    let mut fake = Fake::project("C:/p");
    fake.file("C:/p/.git/config", "[include]\npath = ../one\n[include]\npath = ~/two\n");
    assert_eq!(look(&fake), Ok(()));
    fake.file("C:/p/one", "[includeIf \"gitdir:x\"]\npath = sub/three\n");
    fake.file("C:/p/sub/three", "[core]\nexcludesFile = //srv/x\n");
    assert_eq!(network(look(&fake)).0, "core.excludesfile (sub/three)");
    fake.file("C:/p/sub/three", "");
    fake.file("C:/Users/ana/two", "[include]\npath = \\\\\\\\srv\\\\x\n");
    assert_eq!(network(look(&fake)).0, "include.path (C:/Users/ana/two)");
}

#[test]
fn links_are_read_and_never_followed_to_the_network() {
    for place in [
        "C:/p/.git",
        "C:/p/.git/config",
        "C:/p/.git/HEAD",
        "C:/p/.git/index",
        "C:/p/.git/objects",
        "C:/p/.git/objects/ab/cdef",
        "C:/p/.git/refs/heads/x",
        "C:/p/.git/info/exclude",
        "C:/p/.git/commondir",
        "C:/p/.git/worktrees",
        "C:/p/.gitignore",
        "C:/p/a/b/link",
        "C:/p/a/.git",
    ] {
        for target in [r"\\srv\x", r"\\?\UNC\srv\x", "//srv/x", "C:/hop", "../hop", "/hop"] {
            let mut fake = Fake::project("C:/p");
            fake.items.retain(|old, _| !old.starts_with(&place.to_lowercase()));
            fake.point(place, target);
            fake.point("C:/hop", "D:/far/away");
            fake.point("C:/p/hop", r"\\srv\x");
            fake.point("C:/p/a/hop", r"\\srv\x");
            fake.point("C:/p/a/b/hop", r"\\srv\x");
            for folder in ["", "/refs", "/refs/heads", "/info", "/objects", "/objects/ab"] {
                if !place.ends_with(".git") {
                    fake.point(&format!("C:/p/.git{folder}/hop"), r"\\srv\x");
                }
            }
            fake.point("D:/far", r"\\srv\far");
            let answer = look(&fake);
            assert!(matches!(answer, Err(Stop::Network { .. })), "{place} {target}: {answer:?}");
        }
    }
}

#[test]
fn a_setting_can_reach_the_network_through_a_link() {
    for key in ["[include] path", "[core] excludesFile", "[core] hooksPath", "[core] worktree"] {
        for value in ["C:/away/x", "C:/deep/er/x", "C:/away"] {
            let mut fake = Fake::project("C:/p");
            fake.file("C:/p/.git/config", &format!("{key} = {value}\n"));
            fake.point("C:/away", r"\\srv\x");
            fake.point("C:/deep/er", "../away");
            let (cause, target) = network(look(&fake));
            assert!(cause.contains(".git/config") && target == r"\\srv\x", "{cause} {target}");
        }
    }
    let mut fake = Fake::project("C:/p");
    fake.file("C:/p/.git/config", "[include] path = C:/away/../y\n");
    fake.point("C:/away", "D:/z");
    fake.file("D:/z/x", "");
    assert!(is_unclear(&look(&fake)));
}

#[test]
fn links_inside_this_computer_are_fine_and_loops_are_not() {
    let mut fake = Fake::project("C:/p");
    fake.file("C:/store/a/index.js", "");
    fake.point("C:/p/node_modules/a", r"\\?\C:\store\a");
    fake.point("C:/p/node_modules/b", "../../store/a");
    fake.point("C:/p/node_modules/gone", "../nowhere");
    assert_eq!(look(&fake), Ok(()));
    fake.point("C:/p/loop", "loop");
    assert!(is_unclear(&look(&fake)));
}

#[test]
fn a_git_file_and_its_common_folder_are_followed() {
    let mut fake = Fake::default();
    fake.file("C:/p/.git", "gitdir: C:/main/.git/worktrees/p\n");
    fake.file("C:/main/.git/worktrees/p/commondir", "../..\n");
    fake.file("C:/main/.git/worktrees/p/gitdir", "C:/p/.git\n");
    fake.file("C:/main/.git/config", "[core]\nbare = false\n");
    assert_eq!(look(&fake), Ok(()));
    fake.file("C:/main/.git/config", "[core]\nhooksPath = //srv/x\n");
    assert_eq!(network(look(&fake)).0, "core.hookspath (C:/main/.git/config)");
    fake.file("C:/main/.git/config", "");
    fake.file("C:/main/.git/worktrees/p/config.worktree", "[include]\npath = //srv/x\n");
    network(look(&fake));
    fake.file("C:/main/.git/worktrees/p/config.worktree", "");
    fake.file("C:/main/.git/worktrees/q/gitdir", "//srv/x/.git\r\n");
    assert!(network(look(&fake)).0.ends_with("worktrees/q/gitdir"));
    fake.file("C:/main/.git/worktrees/q/gitdir", "D:/q/.git\n");
    fake.file("C:/main/.git/worktrees/p/commondir", "\\\\srv\\x\n");
    assert!(network(look(&fake)).0.ends_with("worktrees/p/commondir"));
    fake.file("C:/p/.git", "gitdir: \\\\srv\\x\n");
    assert_eq!(network(look(&fake)), (".git".to_string(), r"\\srv\x".to_string()));
    fake.file("C:/p/.git", "gitdir: C:/away/x\n");
    fake.point("C:/away", r"\\srv\x");
    network(look(&fake));
    fake.file("C:/p/.git", "elsewhere");
    assert!(is_unclear(&look(&fake)));
}

#[test]
fn alternates_are_followed_one_after_another() {
    let mut fake = Fake::project("C:/p");
    let mark = "C:/p/.git/objects/info/alternates";
    fake.file(mark, "# //srv/x\n../../other/objects\n\"C:/with\\040space\"\n");
    fake.file("C:/p/other/objects/info/packs", "");
    fake.file("C:/with space/info/packs", "");
    assert_eq!(look(&fake), Ok(()));
    fake.point("C:/with space/ab", r"\\srv\x");
    network(look(&fake));
    fake.file("C:/with space/ab", "");
    fake.file("C:/p/other/objects/info/alternates", "//srv/x\n");
    assert_eq!(network(look(&fake)).0, "other/objects/info/alternates");
    for text in ["\\\\srv\\x", "\"\\\\\\\\srv\\\\x\"", "\"\\057\\057srv/x\"", "ok\n//srv/x"] {
        fake.file(mark, text);
        network(look(&fake));
    }
    fake.file(mark, "\"//srv/x");
    assert!(is_unclear(&look(&fake)));
}

#[test]
fn repositories_inside_the_project_count_too() {
    for (place, text) in [
        ("C:/p/a/b/.git", "gitdir: //srv/x"),
        ("C:/p/a/b/.GIT", "gitdir: //srv/x"),
        ("C:/p/a/b/.git/config", "[include]\npath = //srv/x\n"),
        ("C:/p/a/b/.git/commondir", "//srv/x"),
    ] {
        let mut fake = Fake::project("C:/p");
        fake.file(place, text);
        network(look(&fake));
    }
    let mut fake = Fake::project("C:/p");
    fake.file("C:/p/sub/.git", "gitdir: ../.git/modules/sub\n");
    fake.file("C:/p/.git/modules/sub/config", "[core]\nworktree = ../../../sub\n");
    assert_eq!(look(&fake), Ok(()));
    fake.file("C:/p/.git/modules/sub/config", "[core]\nworktree = //srv/x\n");
    network(look(&fake));
    let mut fake = Fake::project("C:/p");
    fake.file("C:/p/hidden./x", "");
    assert!(is_unclear(&look(&fake)));
}

#[test]
fn a_project_in_a_chosen_network_folder_is_reviewed() {
    for root in [
        r"\\nas\Code\p",
        r"\\?\UNC\nas\code\p",
        r"\\wsl.localhost\Ubuntu\home\ana\p",
        r"\\wsl$\Ubuntu\home\ana\p",
    ] {
        let place = Place::chosen(root).unwrap();
        let share = place.share().unwrap().to_string();
        let mut fake = Fake::project(root);
        let mark = format!("{root}/.git/config");
        fake.file(&mark, &format!("[core]\nhooksPath = {share}/hooks\nexcludesFile = /x\n"));
        fake.point(&format!("{root}/link"), "../other");
        assert_eq!(look_in(&fake, &[root]), Ok(()), "{root}");
        assert_eq!(look_in(&fake, &[root, root]), Ok(()), "{root}");
        for target in ["//srv/x", "//nas/other/x", "//wsl.localhost/Debian/x"] {
            fake.file(&mark, &format!("[core]\nhooksPath = {target}\n"));
            network(look_in(&fake, &[root]));
        }
    }
    let mut fake = Fake::project("//nas/code/p");
    fake.items.extend(Fake::project("Z:/p").items);
    fake.file("Z:/p/.git/config", "[core]\nhooksPath = //nas/code/hooks\n");
    assert_eq!(look_in(&fake, &[r"\\?\UNC\nas\code\p", r"Z:\p"]), Ok(()));
}

#[test]
fn a_link_does_not_hide_what_is_read_by_another_name() {
    let mut fake = Fake::project("C:/p");
    fake.point("C:/p/.git/refs/x", "../../sub/.git");
    fake.file("C:/p/sub/.git/config", "[include]\npath = //srv/x\n");
    assert_eq!(network(look(&fake)).0, "include.path (sub/.git/config)");

    let mut fake = Fake::default();
    fake.point("C:/p/.git", "D:/data/git");
    fake.file("D:/data/git/config", "[include]\npath = ../one\n");
    fake.file("C:/p/one", "");
    assert_eq!(look(&fake), Ok(()));
    fake.point("D:/data/one", r"\\srv\x");
    network(look(&fake));
    fake.file("D:/data/one", "");
    assert_eq!(look(&fake), Ok(()));
    fake.point("C:/p/one", "C:/two");
    fake.point("C:/two", r"\\srv\x");
    network(look(&fake));

    let mut fake = Fake::project("C:/p");
    fake.items.remove("c:/p/.git/objects/info/packs");
    fake.items.remove("c:/p/.git/objects/info");
    fake.point("C:/p/.git/objects", "D:/store/objects");
    fake.file("D:/store/objects/info/alternates", "../more\n");
    fake.file("D:/store/more/info/packs", "");
    assert_eq!(look(&fake), Ok(()));
    fake.file("D:/store/more/info/alternates", "//srv/x\n");
    network(look(&fake));
}

#[test]
fn a_long_search_ends() {
    let fake = Fake::project("C:/p");
    let roots = [Place::chosen("C:/p").unwrap()];
    assert_eq!(examine(&fake, &roots, &[], Instant::now()), Err(Stop::Slow));
}

#[test]
fn the_folder_of_the_person_can_be_said_in_several_ways() {
    let found = homes(|name| {
        let known = [("HOMEDRIVE", "H:"), ("HOMEPATH", r"\ana"), ("USERPROFILE", r"C:\Users\ana")];
        known.iter().find(|one| one.0 == name).map(|one| one.1.to_string())
    });
    let shown: Vec<_> = found.iter().map(Place::shown).collect();
    assert_eq!(shown, ["H:/ana", "C:/Users/ana"]);
}

fn real() -> TempDir {
    let home = TempDir::new().unwrap();
    let mut git = Command::new("git");
    git.args(["init", "--quiet", "p"]).current_dir(&home);
    assert!(git.status().unwrap().success());
    fs::write(home.path().join("p/a"), "a").unwrap();
    home
}

#[test]
fn a_real_repository_is_looked_at_on_disk() {
    let home = real();
    let root = home.path().join("p");
    check(&root, LONG).unwrap();

    let home = real();
    let root = home.path().join("p");
    let config = root.join(".git/config");
    let text = fs::read_to_string(&config).unwrap();
    fs::write(&config, format!("{text}[include]\n\tpath = //srv.invalid/x\n")).unwrap();
    let Err(Problem::NetworkPlace { cause, target }) = check(&root, LONG) else { panic!() };
    assert_eq!((&cause[..], &target[..]), ("include.path (.git/config)", "//srv.invalid/x"));
}

#[cfg(unix)]
#[test]
fn real_links_are_not_followed() {
    use std::os::unix::fs::symlink;
    for place in [".git/refs/x", ".git/hooks/x", "x"] {
        let home = real();
        let root = home.path().join("p");
        fs::create_dir_all(root.join(place).parent().unwrap()).unwrap();
        symlink("../there", root.join(place)).unwrap();
        check(&root, LONG).unwrap();
        let home = real();
        let root = home.path().join("p");
        fs::create_dir_all(root.join(place).parent().unwrap()).unwrap();
        symlink("//srv.invalid/x", root.join(place)).unwrap();
        assert!(matches!(check(&root, LONG), Err(Problem::NetworkPlace { .. })), "{place}");
    }
}
