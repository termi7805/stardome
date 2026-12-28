use std::collections::{BTreeMap, BTreeSet};
use std::sync::LazyLock;

use toml::de::DeTable;

const KNOWN: &str = include_str!("../../data/known-packages.toml");
const SCOPES: &str = "npm_scopes";
const SHORTEST: usize = 5;

static NAMES: LazyLock<BTreeMap<String, BTreeSet<String>>> = LazyLock::new(|| {
    let Ok(table) = DeTable::parse(KNOWN) else { return BTreeMap::new() };
    let lists = table.get_ref().iter().filter_map(|(key, value)| {
        let names = value.get_ref().as_str()?.split_whitespace().map(str::to_string);
        Some((key.get_ref().to_string(), names.collect()))
    });
    lists.collect()
});

pub fn is_known(ecosystem: &str, name: &str) -> bool {
    NAMES.get(ecosystem).is_some_and(|names| names.contains(name))
}

pub fn is_public_scope(scope: &str) -> bool {
    is_known(SCOPES, scope)
}

pub fn near(ecosystem: &str, name: &str) -> Option<&'static str> {
    if is_known(ecosystem, name) {
        return None;
    }
    if let Some((scope, _)) = name.split_once('/').filter(|(scope, _)| scope.starts_with('@')) {
        let mut scopes = NAMES.get(SCOPES)?.iter().filter(|_| !is_public_scope(scope));
        return scopes.find(|known| is_near(known, scope)).map(String::as_str);
    }
    let vendor = |name: &str| name.split_once('/').map(|(vendor, _)| vendor.to_string());
    let others = NAMES.get(ecosystem)?.iter();
    let mut others =
        others.filter(|known| vendor(known).is_none_or(|one| vendor(name) != Some(one)));
    others.find(|known| is_near(known, name)).map(String::as_str)
}

fn is_near(known: &str, name: &str) -> bool {
    let fold = |text: &str| -> Vec<char> {
        text.to_lowercase().replace(['_', '.'], "-").chars().collect()
    };
    let bare = |text: &[char]| -> String { text.iter().filter(|c| **c != '-').collect() };
    let (known, name) = (fold(known), fold(name));
    if known.len() < SHORTEST {
        return false;
    }
    bare(&known) == bare(&name) || is_one_step(&known, &name)
}

fn is_one_step(one: &[char], other: &[char]) -> bool {
    let (short, long) = if one.len() <= other.len() { (one, other) } else { (other, one) };
    let start = short.iter().zip(long).take_while(|(a, b)| a == b).count();
    let (short, long) = (&short[start..], &long[start..]);
    match long.len() - short.len() {
        0 if short.is_empty() => true,
        0 => {
            let is_swapped = short.len() > 1
                && short[0] == long[1]
                && short[1] == long[0]
                && short[2..] == long[2..];
            short[1..] == long[1..] || is_swapped
        }
        1 => short == &long[1..],
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::super::{CRATES, NPM, PACKAGIST, PYPI, registry};
    use super::*;

    #[test]
    fn a_name_that_is_almost_a_known_one_is_seen() {
        for (ecosystem, name, known) in [
            (NPM, "crossenv", "cross-env"),
            (NPM, "loadsh", "lodash"),
            (NPM, "expres", "express"),
            (NPM, "axois", "axios"),
            (NPM, "@typess/node", "@types"),
            (PYPI, "reqeusts", "requests"),
            (PYPI, "python-dateutill", "python-dateutil"),
            (CRATES, "serde-json", "serde_json"),
            (CRATES, "rustdecimal", "rust_decimal"),
            (PACKAGIST, "guzzlehtp/guzzle", "guzzlehttp/guzzle"),
        ] {
            assert_eq!(near(ecosystem, name), Some(known), "{name}");
        }
        for (ecosystem, name) in [
            (NPM, "lodash"),
            (NPM, "preact"),
            (NPM, "vitest"),
            (NPM, "got2"),
            (NPM, "my-own-thing"),
            (NPM, "@types/nodes"),
            (NPM, "@company/react"),
            (PYPI, "flask-something"),
            (PACKAGIST, "symfony/consoles"),
            ("Go", "x"),
        ] {
            assert_eq!(near(ecosystem, name), None, "{name}");
        }
    }

    #[test]
    fn the_known_names_are_usable_and_do_not_look_like_a_mistake() {
        for ecosystem in [NPM, PYPI, CRATES, PACKAGIST] {
            assert!(NAMES[ecosystem].len() > 50, "{ecosystem}");
            for name in &NAMES[ecosystem] {
                assert!(registry::is_name(ecosystem, name), "{name}");
                assert_eq!(*name, name.to_lowercase());
            }
        }
        assert!(NAMES[SCOPES].iter().all(|scope| scope.starts_with('@') && !scope.contains('/')));
        assert!(KNOWN.starts_with("origin = "));
    }
}
