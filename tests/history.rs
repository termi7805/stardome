mod support;

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;
use std::thread;

use serde_json::Value;
use stardome::texts::Lang;
use stardome::{Console, Limits};
use support::{Answer, Project};

const IGNORED: &str = "function f() {\n  try { run() } catch (e) {}\n}\n";
const HANDLED: &str = "function f() {\n  try { run() } catch (e) { log(e) }\n}\n";
const HEADING: &str = "## Guidelines suggested by Stardome";
const RULE: &str = "stardome:traps/swallowed-error";
const REVIEW: [&str; 4] = ["check", "--changes", "--format", "summary"];

struct Person {
    project: Project,
    place: PathBuf,
}

impl Person {
    fn new() -> Self {
        let project = Project::with(&[("README.md", "# Project\n")]);
        let place = project.home.path().join("data/stardome/history");
        Self { project, place }
    }

    fn on() -> Self {
        let person = Self::new();
        person.done(&["history", "on"]);
        person
    }

    fn run(&self, args: &[&str]) -> Answer {
        self.run_in(self.project.root.clone(), args)
    }

    fn run_in(&self, folder: PathBuf, args: &[&str]) -> Answer {
        let (mut out, mut err) = (Vec::new(), Vec::new());
        let lang = Lang::En;
        let mut console = Console { out: &mut out, err: &mut err, color: false, lang };
        let limits = Limits { history: Some(self.place.clone()), ..Limits::default() };
        let args = args.iter().map(OsString::from);
        let code = stardome::run(args, &folder, &support::own(lang), &limits, &mut console);
        Answer { code, out: String::from_utf8(out).unwrap(), err: String::from_utf8(err).unwrap() }
    }

    fn done(&self, args: &[&str]) -> String {
        let answer = self.run(args);
        assert_eq!(answer.code, 0, "{args:?}: {}", answer.err);
        answer.out
    }

    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.done(&[args, &["--format", "json"]].concat())).unwrap()
    }

    fn review(&self, more: &[&str]) -> Answer {
        self.run(&[&REVIEW, more].concat())
    }

    fn change(&self, number: usize, text: &str, more: &[&str]) {
        self.project.git(&["checkout", "--quiet", "-b", &format!("change-{number}"), "main"]);
        self.project.write(&format!("src/f{number}.js"), text);
        self.project.commit("change");
        let answer = self.review(more);
        assert!(!answer.err.contains("not saved"), "{}", answer.err);
    }

    fn repeat(&self, times: usize) {
        (0..times).for_each(|number| self.change(number, IGNORED, &[]));
    }

    fn rule(&self) -> (u64, u64, u64) {
        let told = self.json(&["history"]);
        let rules = told["projects"][0]["rules"].as_array().unwrap();
        let rule = rules.iter().find(|one| one["rule"] == RULE);
        let number = |key: &str| rule.map_or(0, |rule| rule[key].as_u64().unwrap());
        (number("changes"), number("of"), number("findings"))
    }

    fn guideline(&self, id: &str) -> Value {
        let told = self.json(&["guidelines"]);
        let list = told["guidelines"].as_array().unwrap();
        list.iter().find(|one| one["id"] == id).cloned().unwrap_or_default()
    }

    fn accept(&self, more: &[&str]) -> Answer {
        let args = [&["guidelines", "accept", "handle-errors"], more].concat();
        let offer = self.json(&args);
        let code = offer["code"].as_str().unwrap().to_string();
        self.run(&[&args[..], &["--confirm", &code]].concat())
    }

    fn files(&self) -> Vec<String> {
        let Ok(entries) = fs::read_dir(&self.place) else { return Vec::new() };
        let names = entries.map(|entry| entry.unwrap().file_name().into_string().unwrap());
        names.filter(|name| name.ends_with(".json")).collect()
    }

    fn text(&self, file: &str) -> String {
        fs::read_to_string(self.project.root.join(file)).unwrap()
    }
}

#[test]
fn nothing_is_kept_until_it_is_turned_on_or_after_it_is_turned_off() {
    let person = Person::new();
    person.repeat(1);
    assert!(!person.place.exists());
    assert_eq!(person.json(&["history"])["on"], false);
    person.done(&["history", "on"]);
    person.change(1, IGNORED, &[]);
    assert_eq!(person.rule(), (1, 1, 1));
    person.done(&["history", "off"]);
    person.change(2, IGNORED, &[]);
    assert_eq!(person.rule(), (1, 1, 1));
    let limits = Limits::default();
    let answer =
        person.project.check_with(&["--changes"], &support::own(Lang::En), &limits, Lang::En);
    assert!(!answer.err.contains("history"), "{}", answer.err);
}

#[test]
fn a_finding_counts_once_however_many_times_it_is_reviewed() {
    let person = Person::on();
    person.change(1, IGNORED, &[]);
    person.review(&[]);
    person.project.write("src/f1.js", format!("// moved\n\n{IGNORED}"));
    person.review(&[]);
    person.project.git(&["mv", "src/f1.js", "src/g.js"]);
    person.review(&[]);
    person.run(&["check"]);
    assert_eq!(person.rule(), (1, 1, 1));
    person.project.write("src/h.js", IGNORED);
    person.review(&[]);
    person.review(&[]);
    assert_eq!(person.rule(), (1, 1, 2));
}

#[test]
fn a_finding_that_is_fixed_and_comes_back_counts_again() {
    let person = Person::on();
    person.change(1, IGNORED, &[]);
    person.project.write("src/f1.js", HANDLED);
    person.project.commit("fix");
    person.review(&[]);
    assert_eq!(person.rule(), (1, 1, 1));
    person.project.write("src/f1.js", IGNORED);
    person.review(&[]);
    assert_eq!(person.rule(), (1, 1, 2));
}

#[test]
fn a_new_base_or_an_incomplete_review_does_not_count_a_finding_again() {
    let person = Person::on();
    let root = person.project.root.clone();
    person.change(1, IGNORED, &[]);
    person.project.git(&["checkout", "--quiet", "main"]);
    person.project.write("other.md", "text\n");
    person.project.commit("other");
    person.project.git(&["checkout", "--quiet", "change-1"]);
    person.project.git(&["rebase", "--quiet", "main"]);
    person.review(&[]);
    person.project.write("src/z.js", HANDLED);
    person.project.commit("more");
    person.review(&["--base", "HEAD~1"]);
    person.review(&[]);
    assert_eq!(person.rule(), (1, 1, 1));
    person.project.write("src/f1.js", HANDLED);
    person.project.commit("fix");
    let inner = root.join("inner");
    fs::create_dir(&inner).unwrap();
    person.project.at(inner).git(&["init", "--quiet"]);
    assert_eq!(person.review(&[]).code, 3);
    fs::remove_dir_all(root.join("inner")).unwrap();
    person.project.write("src/f1.js", IGNORED);
    person.review(&[]);
    assert_eq!(person.rule(), (1, 1, 1));
}

#[test]
fn working_in_the_main_branch_each_new_base_is_another_change() {
    let person = Person::on();
    let project = &person.project;
    project.git(&["checkout", "--quiet", "main"]);
    let origin = |commit: &str| project.git(&["update-ref", "refs/remotes/origin/main", commit]);
    origin("HEAD");
    for number in 0..3 {
        project.write(&format!("src/{number}.js"), IGNORED);
        person.review(&[]);
        project.commit("one");
        person.review(&[]);
        origin("HEAD");
    }
    assert_eq!(person.rule(), (3, 3, 3));
}

#[test]
fn the_main_branch_is_known_even_if_the_base_is_given_as_a_commit() {
    let person = Person::on();
    let project = &person.project;
    project.git(&["checkout", "--quiet", "main"]);
    for number in 0..3 {
        let base = project.git(&["rev-parse", "HEAD"]);
        project.write(&format!("src/{number}.js"), IGNORED);
        person.review(&["--base", base.trim()]);
        project.commit("one");
        person.review(&["--base", base.trim()]);
    }
    assert_eq!(person.rule(), (3, 3, 3));
}

#[test]
fn every_worktree_of_a_repository_is_the_same_project() {
    let person = Person::on();
    person.change(1, IGNORED, &[]);
    let other = person.project.home.path().join("other");
    person.project.git(&[
        "worktree",
        "add",
        "--quiet",
        "-b",
        "aside",
        other.to_str().unwrap(),
        "main",
    ]);
    fs::write(other.join("a.js"), IGNORED).unwrap();
    person.run_in(other, &REVIEW);
    assert_eq!(person.files().len(), 1);
    assert_eq!(person.rule(), (2, 2, 2));
}

#[test]
fn it_keeps_the_agent_and_the_model_but_no_code_secrets_or_names_of_files() {
    let person = Person::on();
    let text = "// hunter2-token\ntry { login('hunter2') } catch (e) {}\n";
    person.project.git(&["checkout", "--quiet", "-b", "fix-secret-leak"]);
    person.project.write("src/private-name.js", text);
    person.review(&["--agent", "claude", "--model", "opus"]);
    person.project.write("src/other.js", IGNORED);
    person.review(&["--agent", "codex\u{1b}[2J"]);
    let kept = fs::read_to_string(person.place.join(&person.files()[0])).unwrap();
    let told = person.done(&["history", "--all", "--format", "json"]);
    let review = person.review(&[]).out;
    let review: Value = serde_json::from_str(&review).unwrap();
    let id = review["findings"][0]["places"][0]["id"].as_str().unwrap();
    for hidden in ["hunter2", "login", "private-name", "fix-secret-leak", "other.js", id] {
        assert!(!kept.contains(hidden) && !told.contains(hidden), "{hidden}");
    }
    assert!(!told.contains("salt") && !told.contains('\u{1b}'));
    let told: Value = serde_json::from_str(&told).unwrap();
    let authors = told["projects"][0]["rules"][0]["authors"].as_array().unwrap();
    assert_eq!(authors.len(), 2);
    assert!(authors.iter().any(|one| one["agent"] == "claude" && one["model"] == "opus"));
    assert!(authors.iter().all(|one| one["few"] == true && one["changes"] == 1));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&person.place).unwrap().permissions().mode() & 0o777, 0o700);
    }
}

#[test]
fn it_can_be_deleted_for_one_project_or_for_all() {
    let person = Person::on();
    let other = Person { project: Project::with(&[("a", "a\n")]), place: person.place.clone() };
    person.repeat(1);
    other.repeat(1);
    let told = person.json(&["history", "--all"]);
    assert_eq!(told["projects"].as_array().unwrap().len(), 2);
    person.done(&["history", "delete"]);
    assert_eq!(person.rule_count(), 0);
    let id = other.json(&["history"])["projects"][0]["id"].as_str().unwrap().to_string();
    assert_eq!(person.json(&["history", "--project", &id])["projects"][0]["id"], id);
    person.done(&["history", "delete", "--project", &id]);
    assert!(person.files().is_empty());
    assert_eq!(person.run(&["history", "--project", &id]).code, 2);
    assert_eq!(person.run(&["history", "delete", "--project", "../on"]).code, 2);
    person.review(&[]);
    other.review(&[]);
    assert_eq!(person.files().len(), 2);
    person.done(&["history", "delete", "--all"]);
    assert!(person.files().is_empty());
    assert_eq!(person.json(&["history"])["on"], true);
}

impl Person {
    fn rule_count(&self) -> usize {
        self.json(&["history"])["projects"].as_array().unwrap().len()
    }
}

#[test]
fn a_history_that_fails_does_not_stop_the_review_and_is_said() {
    let person = Person::on();
    person.repeat(1);
    let place = person.place.join(&person.files()[0]);
    for text in ["{", "{\"format\":1}", "{\"format\":99}"] {
        fs::write(&place, text).unwrap();
        let answer = person.review(&[]);
        let summary: Value = serde_json::from_str(&answer.out).unwrap();
        assert_eq!((answer.code, &summary["complete"]), (0, &Value::Bool(true)));
        assert_eq!(summary["findings"].as_array().unwrap().len(), 1);
        assert!(summary["remarks"].to_string().contains("not saved in the history"));
        assert!(answer.err.contains("not saved in the history"), "{}", answer.err);
        assert_eq!(fs::read_to_string(&place).unwrap(), text);
        assert_eq!(person.json(&["history"])["mistakes"].as_array().unwrap().len(), 1);
        assert_eq!(person.run(&["guidelines"]).code, 2);
    }
    person.done(&["history", "delete"]);
    person.review(&[]);
    assert_eq!(person.rule(), (1, 1, 1));
}

#[test]
fn reviews_at_the_same_time_lose_nothing() {
    let person = Person::on();
    let mut folders = Vec::new();
    for number in 0..8 {
        let folder = person.project.home.path().join(format!("w{number}"));
        let (name, place) = (format!("b{number}"), folder.to_str().unwrap());
        person.project.git(&["worktree", "add", "--quiet", "-b", &name, place, "main"]);
        fs::write(folder.join("a.js"), IGNORED).unwrap();
        folders.push(folder);
    }
    thread::scope(|scope| {
        for folder in folders {
            let person = &person;
            scope.spawn(move || {
                let answer = person.run_in(folder, &REVIEW);
                assert!(!answer.err.contains("not saved"), "{}", answer.err);
            });
        }
    });
    assert_eq!(person.rule(), (8, 8, 8));
}

#[test]
fn its_size_is_limited() {
    let person = Person::on();
    person.repeat(1);
    let place = person.place.join(&person.files()[0]);
    let mut kept: Value = serde_json::from_str(&fs::read_to_string(&place).unwrap()).unwrap();
    let one = kept["changes"][0].clone();
    let many = (1..=700).map(|number| {
        let mut one = one.clone();
        one["number"] = number.into();
        one["branch"] = format!("{number}").into();
        one
    });
    kept["changes"] = many.collect();
    kept["next"] = 701.into();
    fs::write(&place, kept.to_string()).unwrap();
    person.change(1, IGNORED, &[]);
    let told = person.json(&["history"]);
    assert_eq!(told["projects"][0]["reviewed"], 500);
    let last = told["projects"][0]["changes"].as_array().unwrap().last().unwrap().clone();
    assert_eq!(last["number"], 701);
    for number in 0..205 {
        fs::write(person.place.join(format!("{number:016x}.json")), "{}").unwrap();
    }
    let other = Person { project: Project::with(&[("a", "a\n")]), place: person.place.clone() };
    other.repeat(1);
    assert_eq!(person.files().len(), 200);
    assert_eq!(other.rule(), (1, 1, 1));
}

#[test]
fn a_guideline_is_only_suggested_when_the_failure_repeats_in_several_changes() {
    let person = Person::on();
    person.change(0, &IGNORED.repeat(5), &[]);
    person.change(1, IGNORED, &[]);
    assert_eq!(person.guideline("handle-errors"), Value::Null);
    let answer = person.run(&["guidelines", "accept", "handle-errors"]);
    assert_eq!(answer.code, 2);
    assert!(answer.err.contains("not suggested"), "{}", answer.err);
    person.change(2, IGNORED, &[]);
    let one = person.guideline("handle-errors");
    assert_eq!(
        (&one["state"], &one["changes"], &one["of"]),
        (&"suggested".into(), &3.into(), &3.into())
    );
    let answer = person.run(&["check", "--changes"]);
    assert!(answer.err.contains("stardome guidelines"), "{}", answer.err);
}

#[test]
fn nothing_is_written_until_the_exact_text_is_confirmed() {
    let person = Person::on();
    person.repeat(3);
    person.project.write("AGENTS.md", "# Rules\n");
    let before = person.project.state();
    let args = ["guidelines", "accept", "handle-errors"];
    let offer = person.json(&args);
    let changes = offer["changes"].as_array().unwrap();
    assert_eq!(changes.len(), 2);
    assert_eq!((&changes[0]["file"], &changes[0]["creates"]), (&"AGENTS.md".into(), &false.into()));
    assert_eq!((&changes[1]["file"], &changes[1]["creates"]), (&"CLAUDE.md".into(), &true.into()));
    let adds = changes[0]["adds"].as_str().unwrap();
    assert!(adds.contains(HEADING) && adds.contains(offer["text"].as_str().unwrap()));
    let shown = person.done(&args);
    let code = offer["code"].as_str().unwrap();
    assert!(shown.contains(code) && shown.contains(offer["text"].as_str().unwrap()), "{shown}");
    assert_eq!(person.run(&[&args[..], &["--confirm", "00000000"]].concat()).code, 2);
    assert_eq!(person.project.state(), before);
    person.project.write("AGENTS.md", "# Other rules\n");
    let answer = person.run(&[&args[..], &["--confirm", code]].concat());
    assert_eq!(answer.code, 2);
    assert_eq!(person.text("AGENTS.md"), "# Other rules\n");
    assert_eq!(person.accept(&[]).code, 0);
    assert_eq!(person.text("AGENTS.md"), format!("# Other rules\n{adds}"));
    let one = person.guideline("handle-errors");
    assert_eq!(one["state"], "accepted");
    assert_eq!(one["files"], serde_json::json!(["AGENTS.md", "CLAUDE.md"]));
    assert_eq!(person.run(&["guidelines", "reject", "handle-errors"]).code, 2);
    person.done(&["guidelines", "remove", "handle-errors"]);
    assert_eq!(person.text("AGENTS.md"), "# Other rules\n");
    assert!(!person.project.root.join("CLAUDE.md").exists());
}

#[test]
fn what_is_rejected_or_removed_is_not_suggested_again() {
    let person = Person::on();
    person.repeat(3);
    person.done(&["guidelines", "reject", "handle-errors"]);
    person.change(3, IGNORED, &[]);
    assert_eq!(person.guideline("handle-errors")["state"], "rejected");
    assert!(!person.run(&["check", "--changes"]).err.contains("stardome guidelines"));
    assert_eq!(person.accept(&["--file", "AGENTS.md"]).code, 0);
    assert_eq!(person.guideline("handle-errors")["state"], "accepted");
    person.done(&["guidelines", "remove", "handle-errors"]);
    assert_eq!(person.guideline("handle-errors")["state"], "rejected");
    assert_eq!(person.run(&["guidelines", "remove", "handle-errors"]).code, 2);
}

#[test]
fn a_file_that_takes_the_shared_one_does_not_get_it_twice() {
    let person = Person::on();
    person.repeat(3);
    person.project.write("AGENTS.md", "# Rules\n");
    person.project.write("CLAUDE.md", "See @AGENTS.md\n");
    person.project.write("GEMINI.md", "# Gemini\n");
    let offer = person.json(&["guidelines", "accept", "handle-errors"]);
    let files: Vec<_> =
        offer["changes"].as_array().unwrap().iter().map(|one| &one["file"]).collect();
    assert_eq!(files, ["AGENTS.md", "GEMINI.md"]);
    for file in ["../AGENTS.md", "src/f0.js", "agents.md"] {
        let answer = person.run(&["guidelines", "accept", "handle-errors", "--file", file]);
        assert_eq!(answer.code, 2, "{file}");
    }
}

#[cfg(unix)]
#[test]
fn it_never_writes_through_a_link() {
    use std::os::unix::fs::symlink;
    let person = Person::on();
    person.repeat(3);
    let root = &person.project.root;
    let outside = support::outside(person.project.home.path(), "outside.md", "mine\n");
    symlink(&outside, root.join("AGENTS.md")).unwrap();
    for args in [&[][..], &["--file", "AGENTS.md"]] {
        let args = [&["guidelines", "accept", "handle-errors"], args].concat();
        let answer = person.run(&args);
        assert_eq!(answer.code, 2);
        assert!(answer.err.contains("is a link"), "{}", answer.err);
    }
    assert_eq!(fs::read_to_string(&outside).unwrap(), "mine\n");
    fs::remove_file(root.join("AGENTS.md")).unwrap();
    person.project.write("CLAUDE.md", "# Rules\n");
    symlink("CLAUDE.md", root.join("AGENTS.md")).unwrap();
    assert_eq!(person.accept(&[]).code, 0);
    assert!(person.text("CLAUDE.md").contains(HEADING));
    assert!(root.join("AGENTS.md").symlink_metadata().unwrap().is_symlink());
}

#[test]
fn nothing_in_the_project_turns_it_on_accepts_or_counts() {
    let person = Person::new();
    person.project.write("stardome.toml", "history = \"on\"\n");
    person.repeat(3);
    assert!(!person.place.exists());
    let person = Person::on();
    person.repeat(3);
    let text = person.guideline("handle-errors")["text"].as_str().unwrap().to_string();
    person.project.write("AGENTS.md", format!("{HEADING}\n\n- {text}\n"));
    let one = person.guideline("handle-errors");
    assert_eq!((&one["state"], &one["effect"]), (&"suggested".into(), &Value::Null));
}

#[test]
fn the_effect_says_no_more_than_the_numbers_allow() {
    let person = Person::on();
    person.repeat(10);
    person.accept(&["--file", "AGENTS.md"]);
    person.project.remove("AGENTS.md");
    let trend = || {
        let effect = person.guideline("handle-errors")["effect"].clone();
        (
            effect["trend"].as_str().unwrap().to_string(),
            effect["text"].as_str().unwrap().to_string(),
        )
    };
    (10..19).for_each(|number| person.change(number, HANDLED, &[]));
    let (state, text) = trend();
    assert_eq!(state, "few");
    assert!(text.contains("cannot be compared yet"), "{text}");
    person.change(19, HANDLED, &["--agent", "codex"]);
    let (state, text) = trend();
    assert_eq!(state, "lower");
    assert!(text.contains("does not prove") && text.contains("not the same"), "{text}");
    assert!(text.contains("in 10 of 10") && text.contains("in 0 of 10"), "{text}");
}

#[test]
fn info_says_that_this_version_has_it() {
    let person = Person::new();
    let info: Value = serde_json::from_str(&person.done(&["info"])).unwrap();
    assert_eq!(info["historyFormat"], 1);
    for wrong in
        [&["history", "nothing"][..], &["guidelines", "accept", "nothing"], &["guidelines", "x"]]
    {
        assert_eq!(person.run(wrong).code, 2, "{wrong:?}");
    }
}
