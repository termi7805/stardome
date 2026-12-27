use std::ops::Range;

use serde_json::Value;

use super::{Fact, Found};
use crate::content::Side;
use crate::weakened::{Language, Mark, Pattern, Text, quote};

static NPM: Pattern = Pattern::new(
    r#""(preinstall|install|postinstall|prepare)"\s*:\s*"((?:[^"\\\n]|\\.){0,2000})""#,
);
static COMPOSER: Pattern = Pattern::new(
    r#""((?:pre|post)-(?:install|update|package-install|package-update|autoload-dump)(?:-cmd)?)"\s*:\s*("(?:[^"\\\n]|\\.){0,2000}"|\[[^\]]{0,4000}\])"#,
);
static TEXT: Pattern = Pattern::new(r#""((?:[^"\\\n]|\\.){0,2000})""#);
static RISKY: Pattern = Pattern::new(
    r"\b(curl|wget|base64|powershell|pwsh|eval|Invoke-\w+)\b|https?://|\b(node|python3?|perl|ruby|php)\s+-(e|c|r)\b|/dev/tcp|\b(ba|z|da)?sh\s+-c\b",
);
static USUAL: Pattern = Pattern::new(
    r"^(\W*(is-ci|test\s+-d|\[|command\s+-v|node_modules/\.bin/)[^&|]*(\|\||&&)\s*)?(npx\s+(-\S+\s+)*|yarn\s+|pnpm\s+(exec\s+|dlx\s+)?|bunx\s+)?(husky|patch-package|lefthook|only-allow|prisma\s+generate|simple-git-hooks|ngcc|nuxt\s+prepare|nuxi\s+prepare|svelte-kit\s+sync|electron-builder\s+install-app-deps|opencollective|node-gyp(-build)?\b|prebuild-install|wxt\s+prepare|fumadocs-mdx|skip|true|echo)\b[^;&|]*((\|\||&&|;)\s*(true|echo\b[^;&|]*|(npx\s+)?(husky|patch-package|prisma\s+generate|lefthook\s+install)\b[^;&|]*|exit 0|(npm|yarn|pnpm|bun)\s+(run\s+)?build\S*)\s*)*$",
);
static SETUP: Pattern = Pattern::new(
    r"\b(os\.system|os\.popen|os\.exec\w+|subprocess\.\w+|urllib\.request\.\w+|urlopen|requests\.(get|post)|exec|socket\.socket)\s*\(",
);
static BUILD: Pattern = Pattern::new(
    r#"\bCommand::new\(\s*"(curl|wget|sh|bash|cmd|powershell|pwsh|python3?|perl|node)(\.exe)?"|\b(reqwest|ureq|minreq|attohttpc|curl::easy)::\w+|\bTcpStream::connect\b"#,
);

pub struct Script {
    name: String,
    value: String,
    range: Range<usize>,
    risky: bool,
}

pub fn npm(text: &str) -> Vec<Script> {
    let scripts = serde_json::from_str::<Value>(text).ok();
    let mut found = Vec::new();
    for one in NPM.parts(text.as_bytes()) {
        let (Some(all), Some(value)) = (one.get(0), one.get(2)) else { continue };
        let name = String::from_utf8_lossy(&one[1]).into_owned();
        if scripts.as_ref().is_some_and(|scripts| !scripts["scripts"][&name].is_string()) {
            continue;
        }
        let command = value.as_bytes();
        let risky = RISKY.is_in(command);
        if risky || !(name == "prepare" || USUAL.is_in(command) || command.is_empty()) {
            let value = String::from_utf8_lossy(command).into_owned();
            found.push(Script { name, value, range: all.range(), risky });
        }
    }
    found
}

pub fn composer(text: &str) -> Vec<Script> {
    let mut found = Vec::new();
    for one in COMPOSER.parts(text.as_bytes()) {
        let Some(list) = one.get(2) else { continue };
        for command in TEXT.parts(list.as_bytes()) {
            let (Some(all), Some(value)) = (command.get(0), command.get(1)) else { continue };
            let text = value.as_bytes();
            let risky = RISKY.is_in(text) && !text.starts_with(b"@php -r \\\"file_exists");
            let call = text.starts_with(b"@")
                || (memchr::memmem::find(text, b"::").is_some() && !text.contains(&b' '));
            if risky || !call {
                found.push(Script {
                    name: String::from_utf8_lossy(&one[1]).into_owned(),
                    value: String::from_utf8_lossy(text).into_owned(),
                    range: list.start() + all.start()..list.start() + all.end(),
                    risky,
                });
            }
        }
    }
    found
}

pub fn compare(before: &[Script], after: Vec<Script>) -> Vec<Found> {
    let mut found = Vec::new();
    for script in after {
        if before.iter().any(|old| old.value == script.value) {
            continue;
        }
        let old = before.iter().find(|old| old.name == script.name);
        if old.is_some_and(|old| old.risky >= script.risky && !script.risky) {
            continue;
        }
        let (name, range) = (quote(script.name.as_bytes()), script.range);
        let fact = Fact::InstallScript { name, changed: old.is_some(), risky: script.risky };
        found.push(Found { side: Side::After, fact, range });
    }
    found
}

pub fn program(path: &str, bytes: &[u8], marks: &mut Vec<Mark<Fact>>) -> Option<()> {
    let (language, pattern) = match path.ends_with(".rs") {
        true => (Language::Rust, &BUILD),
        false => (Language::Python, &SETUP),
    };
    let text = Text::read(path, bytes, language)?;
    let first = pattern.all(&text.bytes).find(|range| !text.is_quoted(range));
    if let Some(range) = first {
        let name = path.rsplit('/').next().unwrap_or(path).to_string();
        let fact = Fact::Program { name, what: quote(&text.bytes[range.clone()]) };
        marks.push(Mark::new(fact, "program", b"", range));
    }
    Some(())
}
