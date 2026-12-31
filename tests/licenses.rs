use std::process::Command;

const LIST: &str = include_str!("../data/licenses.txt");

fn table(text: &str) -> toml_edit::DocumentMut {
    text.parse().unwrap()
}

#[test]
fn the_licenses_are_those_of_the_versions_in_use() {
    let project = table(include_str!("../Cargo.toml"));
    let lock = table(include_str!("../Cargo.lock"));
    let packages = lock["package"].as_array_of_tables().unwrap();
    for (name, _) in project["dependencies"].as_table().unwrap() {
        let mut known = packages.iter().filter(|one| one["name"].as_str() == Some(name));
        let listed = known.any(|one| {
            let start = format!("{name} {} (", one["version"].as_str().unwrap());
            LIST.lines().any(|line| line.starts_with(&start))
        });
        assert!(
            listed,
            "{name} is not in data/licenses.txt as in Cargo.lock: run scripts/licenses"
        );
    }
}

#[test]
fn the_program_shows_every_license() {
    let output = Command::new(env!("CARGO_BIN_EXE_stardome")).arg("licenses").output().unwrap();
    let out = String::from_utf8(output.stdout).unwrap();
    assert!(output.status.success() && out.ends_with(LIST));
    for text in
        ["UNICODE, INC. LICENSE AGREEMENT", "UNICODE LICENSE V3", "Rich Felker", "imara-diff"]
    {
        assert!(LIST.contains(text), "{text}");
    }
}
