use std::collections::{BTreeMap, HashMap, HashSet};
use std::ops::Range;

use crate::weakened::{Language, Pattern, Text};

const HEAD: usize = 600;
const BODY: usize = 1500;
const MOST_UNITS: usize = 20_000;

static WRITTEN: [(Language, Pattern); 5] = [
    (Language::Python, Pattern::new(r"^[ \t]*@([A-Za-z_][\w.]*)")),
    (Language::Script, Pattern::new(r"@([A-Za-z_][\w.]*)")),
    (Language::Jvm, Pattern::new(r"@([A-Za-z_][\w.]*)")),
    (Language::CSharp, Pattern::new(r"^[ \t]*\[(?:\w+:\s*)?([A-Za-z_][\w.]*)")),
    (Language::Php, Pattern::new(r"#\[\\?([A-Za-z_][\w\\]*)")),
];
static CLASS: Pattern = Pattern::new(
    r"^[ \t]*(?:(?:export|default|public|private|protected|internal|abstract|final|open|sealed|static|partial|data|readonly)\s+)*(?:class|interface|object|record|trait|module|struct)\s+([A-Za-z_][\w:]*)",
);
static PYTHON: Pattern = Pattern::new(r"^([ \t]*)(?:async[ \t]+)?(def|class)[ \t]+(\w+)");
static METHOD: Pattern = Pattern::new(
    r"\b(?:public|protected|private|internal|suspend|fun|function|async|override)\b[^;={}()@\n]{0,160}?\b(\w+)\s*(?:<[^<>()]{0,60}>)?\(",
);
static NAMED: Pattern =
    Pattern::new(r"^[^(){};=]{0,300}?([A-Za-z_$][\w$]*)\s*(?:<[^<>()]{0,60}>)?\(");
static KIND: Pattern = Pattern::new(
    r"^\s*(?:\w+\s+){0,5}?(?:class|interface|object|record|struct|trait)\s+([A-Za-z_]\w*)",
);
static NEEDS: Pattern = Pattern::new(r"\b(?:Depends|Security)\(\s*([\w.]+)");
static MIXIN: Pattern = Pattern::new(r"\b(\w+(?:Mixin|Required))\b");
static CLASSES: Pattern = Pattern::new(
    r"^[ \t]+(permission_classes|authentication_classes)\s*=\s*[\[(]([^\])]{0,300})[\])]",
);
static OPEN: Pattern = Pattern::new(
    r"\b(AllowAny|PermitAll|permitAll|AllowAnonymous|isAnonymous|IS_AUTHENTICATED_ANONYMOUSLY|PUBLIC_ACCESS)\b",
);
static ROUTE: Pattern = Pattern::new(
    r"([\w$]+)(?:\(\s*\))?\s*(?:\.|->|::)\s*(?i:(get|post|put|patch|delete|all|any|options|head|handle|handlefunc|mapget|mappost|mapput|mapdelete|mappatch|mapmethods))\s*\(\s*['\x22`]([^'\x22`\n]{0,200})['\x22`]\s*,",
);
static BEFORE_ROUTE: Pattern = Pattern::new(
    r"\b(?:With|middleware|Use)\(([^()\n]{0,200}(?:\([^()\n]{0,100}\))?[^()\n]{0,100})\)",
);
static AFTER_ROUTE: Pattern = Pattern::new(
    r"(?:->|\.)\s*(middleware|RequireAuthorization|AllowAnonymous|can)\(([^()\n]{0,300})\)",
);
static MATCHER: Pattern = Pattern::new(
    r"\.\s*(requestMatchers|antMatchers|mvcMatchers|regexMatchers|pathMatchers|anyRequest|anyExchange)\(([^()]{0,400}(?:\([^()]{0,200}\)[^()]{0,200}){0,4})\)\s*\.\s*(\w+)",
);
static PROCEDURE: Pattern = Pattern::new(r"\b(\w+)\s*:\s*(?:\w+\.)?(\w*[pP]rocedure)\b");
static IDENTIFIER: Pattern = Pattern::new(r"[A-Za-z_$][\w$]*(?:\.[A-Za-z_$][\w$]*)*");
static GROUP: Pattern = Pattern::new(r"^[ \t]*\}\s*,\s*([^\n{}]{1,200})\)[ \t]*$");
static CALL: Pattern = Pattern::new(r"\b([A-Za-z_]\w*[!?]?)\s*\(");
static USED: Pattern = Pattern::new(
    r"\.(?:use|Use|register)\(\s*(?:['\x22`][^'\x22`\n]{0,120}['\x22`]\s*,\s*)?([^;\n]{1,200})",
);
static FILTER: Pattern = Pattern::new(
    r"^[ \t]*(?:prepend_)?before_(?:action|filter)\s*\(?\s*:(\w+[!?]?)|^[ \t]*(load_and_authorize_resource|authorize_resource)\b",
);
static PHP_BROAD: Pattern = Pattern::new(
    r"(?:\$this->middleware|Route::middleware)\(\s*\[?\s*['\x22]([\w:.,-]+)['\x22]|['\x22]middleware['\x22]\s*=>\s*\[?\s*['\x22]([\w:.,-]+)['\x22]",
);
static MIDDLEWARE: Pattern = Pattern::new(
    r"['\x22][\w.]*\.(\w*(?:Csrf|Security|Authentication|LoginRequired|XFrameOptions)\w*Middleware)['\x22]|\badd_middleware\(\s*(\w+)|\bAPIRouter\([^()]{0,300}\b(?:Depends|Security)\(\s*([\w.]+)",
);
static USES: Pattern = Pattern::new(
    r"\bapp\.(UseAuthorization|UseAuthentication|UseAntiforgery|UseHsts)\(|\.\s*(RequireAuthorization)\(",
);

#[derive(Clone, Debug)]
pub struct Unit {
    pub key: String,
    pub shown: String,
    pub guards: Vec<String>,
    pub open: bool,
    pub inside: Option<String>,
    pub range: Range<usize>,
    calls: usize,
}

#[derive(Clone, Debug)]
pub struct Broad {
    pub name: String,
    pub access: bool,
    pub range: Range<usize>,
}

#[derive(Default)]
pub struct View {
    pub units: Vec<Unit>,
    pub broad: Vec<Broad>,
    exists: bool,
}

pub struct Loss {
    pub file: usize,
    pub in_before: bool,
    pub what: Lost,
    pub range: Range<usize>,
    pub softer: bool,
}

pub enum Lost {
    Unit { shown: String, guard: String, open: bool },
    Broad { name: String, access: bool },
}

fn words(name: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut last_lower = false;
    for character in name.chars() {
        if !character.is_ascii_alphanumeric() {
            last_lower = false;
            words.push(String::new());
            continue;
        }
        if words.is_empty() || (character.is_ascii_uppercase() && last_lower) {
            words.push(String::new());
        }
        last_lower = !character.is_ascii_uppercase();
        if let Some(word) = words.last_mut() {
            word.push(character.to_ascii_lowercase());
        }
    }
    words.retain(|word| !word.is_empty());
    words
}

pub fn is_guard(name: &str) -> bool {
    let words = words(name.rsplit(['.', '\\']).next().unwrap_or(name));
    let has = |list: &[&str]| words.iter().any(|word| list.contains(&&word[..]));
    if has(&[
        "optional",
        "skip",
        "no",
        "not",
        "without",
        "public",
        "mock",
        "anonymous",
        "any",
        "logout",
        "provider",
        "service",
        "controller",
        "handler",
        "router",
        "routes",
        "route",
        "context",
        "config",
        "options",
        "get",
        "list",
        "create",
        "update",
        "delete",
        "set",
        "test",
        "bearer",
        "log",
        "schema",
        "url",
        "path",
        "page",
        "header",
        "headers",
        "principal",
        "assign",
        "grant",
        "refresh",
        "callback",
        "redirect",
        "register",
        "type",
        "resource",
        "entity",
        "model",
        "column",
        "relation",
        "inject",
        "client",
        "limiter",
        "event",
        "form",
        "forms",
        "dto",
        "input",
        "payload",
        "params",
    ]) {
        return false;
    }
    has(&[
        "login",
        "auth",
        "authn",
        "authz",
        "authed",
        "authenticate",
        "authenticated",
        "authentication",
        "authorize",
        "authorized",
        "authorise",
        "authorised",
        "authorization",
        "permission",
        "permissions",
        "role",
        "roles",
        "jwt",
        "admin",
        "staff",
        "superuser",
        "secured",
        "guard",
        "guards",
        "acl",
        "rbac",
        "oauth",
        "privilege",
        "privileges",
        "loggedin",
        "requireauth",
        "adminonly",
        "granted",
    ]) || (has(&[
        "req",
        "require",
        "requires",
        "required",
        "check",
        "verify",
        "ensure",
        "validate",
        "must",
        "only",
        "protected",
        "is",
        "current",
    ]) && has(&[
        "token",
        "user",
        "session",
        "scope",
        "scopes",
        "owner",
        "member",
        "tenant",
        "logged",
        "signed",
        "signin",
        "sign",
        "signature",
        "access",
        "credentials",
        "abilities",
        "ability",
    ]))
}

fn is_checked(name: &str) -> bool {
    let Some((object, last)) = name.rsplit_once('.') else { return is_guard(name) };
    let checks = ["required", "require", "check", "verify", "protect", "restrict", "handle"];
    is_guard(last) || (is_guard(object) && checks.contains(&last))
}

fn is_protection(name: &str) -> bool {
    let words = words(name);
    let has = |list: &[&str]| words.iter().any(|word| list.contains(&&word[..]));
    has(&["helmet", "csurf", "csrf", "hsts", "antiforgery", "hpp", "security"])
        || words.windows(2).any(|pair| pair[0] == "rate" && pair[1].starts_with("limit"))
}

fn is_php_guard(name: &str) -> bool {
    let first = name.split([':', '.']).next().unwrap_or(name);
    matches!(first, "auth" | "can" | "verified" | "role" | "permission" | "admin" | "signed")
        || (first != "guest" && is_guard(first))
}

fn string(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes).into_owned()
}

fn line(text: &Text, at: usize) -> Range<usize> {
    let end = memchr::memchr(b'\n', &text.bytes[at..]).map_or(text.bytes.len(), |n| at + n);
    let end = end.min(at + 300);
    let line = &text.bytes[at..end];
    at..at + line.trim_ascii_end().len().max(1).min(text.bytes.len() - at)
}

fn arguments(text: &Text, open: usize) -> Vec<Range<usize>> {
    let Some(close) = text.close(open) else { return Vec::new() };
    let mut parts = Vec::new();
    let (mut start, mut at) = (open + 1, open + 1);
    while at < close - 1 {
        match text.bytes[at] {
            b'(' | b'[' | b'{' => match text.close(at) {
                Some(end) => {
                    at = end;
                    continue;
                }
                None => return parts,
            },
            quote @ (b'"' | b'\'' | b'`') => {
                let rest = &text.bytes[at + 1..close];
                at += rest.iter().position(|byte| *byte == quote).unwrap_or(0) + 1;
            }
            b',' => {
                parts.push(start..at);
                start = at + 1;
            }
            _ => {}
        }
        at += 1;
    }
    if !text.bytes[start..(close - 1).max(start)].trim_ascii().is_empty() {
        parts.push(start..close - 1);
    }
    parts
}

fn guards_in(text: &[u8]) -> Vec<String> {
    if text.len() > 400 {
        return Vec::new();
    }
    let names = IDENTIFIER.all(text).map(|range| string(&text[range]));
    names.filter(|name| is_checked(name)).collect()
}

pub fn read(text: &Text, language: Language) -> View {
    let mut view = View { exists: true, ..View::default() };
    let bytes = &text.bytes[..];
    let classes: Vec<_> = CLASS
        .parts(bytes)
        .filter_map(|found| Some((found.get(0)?.start(), string(&found[1]))))
        .collect();
    let class = |at: usize| {
        let next = classes.partition_point(|(start, _)| *start < at);
        next.checked_sub(1).map(|index| classes[index].1.clone())
    };
    let mut seen = HashMap::new();
    let calls = CALL.parts(bytes).filter(|found| is_guard(&string(&found[1])));
    let checks: Vec<_> = calls.filter_map(|found| Some(found.get(0)?.start())).collect();
    if let Some((_, pattern)) = WRITTEN.iter().find(|(one, _)| *one == language) {
        decorated(text, language, pattern, &checks, &mut view, &mut seen);
    }
    declared(text, language, &checks, &mut view, &mut seen);
    let mut own = HashSet::new();
    if matches!(language, Language::Script | Language::Go | Language::Php | Language::CSharp) {
        own = routes(text, &mut view);
    }
    for unit in &mut view.units {
        if unit.inside.is_none() {
            unit.inside = class(unit.range.start).filter(|name| *name != unit.key);
        }
        if let Some(inside) = &unit.inside {
            unit.key = format!("{inside}.{}", unit.key);
        }
    }
    match language {
        Language::Jvm => {
            for found in MATCHER.parts(bytes) {
                let what = found[3].to_ascii_lowercase();
                let what = str::from_utf8(&what).unwrap_or_default();
                let guard = what.starts_with("has")
                    || ["authenticated", "fullyauthenticated", "access", "denyall"].contains(&what);
                let place = words_of(&found[2]);
                let shown = format!("{}({place})", string(&found[1]));
                let range = found.get(0).map_or(0..0, |all| all.range());
                view.units.push(Unit {
                    key: shown.clone(),
                    shown,
                    guards: if guard { vec![string(&found[3])] } else { Vec::new() },
                    open: what == "permitall",
                    inside: None,
                    range,
                    calls: 0,
                });
            }
        }
        Language::Script => {
            for found in PROCEDURE.parts(bytes) {
                let kind = string(&found[2]);
                let lower = kind.to_ascii_lowercase();
                let open = matches!(&lower[..], "publicprocedure" | "procedure" | "baseprocedure");
                let range = found.get(0).map_or(0..0, |all| all.range());
                if text.is_quoted(&range) {
                    continue;
                }
                view.units.push(Unit {
                    key: format!("procedure {}", string(&found[1])),
                    shown: string(&found[1]),
                    guards: if open { Vec::new() } else { vec![kind] },
                    open,
                    inside: None,
                    range,
                    calls: 0,
                });
            }
        }
        _ => {}
    }
    broad(text, language, &own, &mut view);
    view.units.truncate(MOST_UNITS);
    view
}

fn words_of(text: &[u8]) -> String {
    let text = string(text);
    text.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(80).collect()
}

fn decorated(
    text: &Text,
    language: Language,
    pattern: &Pattern,
    checks: &[usize],
    view: &mut View,
    seen: &mut HashMap<usize, usize>,
) {
    let bytes = &text.bytes[..];
    let mut done = 0;
    for first in pattern.parts(bytes) {
        let Some(name) = first.get(1) else { continue };
        if name.start() < done || text.is_quoted(&name.range()) {
            continue;
        }
        let (mut guards, mut open, mut at) =
            (Vec::new(), false, first.get(0).map_or(0, |m| m.start()));
        for _ in 0..40 {
            while bytes.get(at).is_some_and(u8::is_ascii_whitespace) {
                at += 1;
            }
            let window = &bytes[at..bytes.len().min(at + 200)];
            let Some(found) = pattern.parts(window).next() else { break };
            let (Some(all), Some(name)) = (found.get(0), found.get(1)) else { break };
            if all.start() != 0 {
                break;
            }
            let name_text = string(name.as_bytes());
            let start = at;
            if language == Language::CSharp || language == Language::Php {
                let bracket = at + memchr::memchr(b'[', window).unwrap_or(0);
                let Some(end) = text.close(bracket) else { break };
                at = end;
            } else {
                at += name.end();
                if bytes.get(at) == Some(&b'(') {
                    let Some(end) = text.close(at) else { break };
                    at = end;
                }
            }
            let whole = &bytes[start..at];
            let last = name_text.rsplit(['.', '\\']).next().unwrap_or_default();
            if OPEN.is_in(whole) || (last == "Public" && language == Language::Script) {
                open = true;
            } else if is_guard(&name_text) && !last.starts_with("Api") {
                guards.push(name_text.clone());
            } else if language == Language::CSharp && whole.windows(9).any(|w| w == b"Authorize") {
                guards.push("Authorize".into());
            }
            if language == Language::Python {
                guards.extend(depends(whole));
            }
        }
        done = at;
        let head = &bytes[at.min(bytes.len())..bytes.len().min(at + HEAD)];
        let name = match language {
            Language::Python => PYTHON
                .parts(head)
                .next()
                .filter(|m| m.get(0).is_some_and(|m| m.start() == 0))
                .and_then(|m| m.get(3)),
            _ => {
                KIND.parts(head).next().or_else(|| NAMED.parts(head).next()).and_then(|m| m.get(1))
            }
        };
        let Some(name) = name else { continue };
        let place = at + name.start();
        let next = view.units.len();
        if *seen.entry(place).or_insert(next) != next {
            continue;
        }
        if language == Language::Python
            && let Some(open) = signature(text, place)
        {
            guards.extend(depends(&bytes[open]));
        }
        view.units.push(unit(text, checks, string(name.as_bytes()), guards, open, at, place));
    }
}

fn depends(text: &[u8]) -> Vec<String> {
    let names = NEEDS.parts(text).map(|found| string(&found[1]));
    names
        .filter(|name| {
            let words = words(name.rsplit('.').next().unwrap_or(name));
            let user = words.iter().any(|word| word == "user") && words.len() > 1;
            is_guard(name) || (user && !words.iter().any(|word| word == "optional"))
        })
        .collect()
}

fn signature(text: &Text, name: usize) -> Option<Range<usize>> {
    let rest = &text.bytes[name..text.bytes.len().min(name + 200)];
    let open = name + rest.iter().position(|byte| *byte == b'(')?;
    text.close(open).map(|close| open..close)
}

fn unit(
    text: &Text,
    checks: &[usize],
    name: String,
    guards: Vec<String>,
    open: bool,
    at: usize,
    place: usize,
) -> Unit {
    let before = |end: usize| checks.partition_point(|at| *at < end);
    let calls = before(place + BODY) - before(place + 1);
    Unit {
        key: name.clone(),
        shown: name,
        guards,
        open,
        inside: None,
        range: line(text, at),
        calls,
    }
}

fn declared(
    text: &Text,
    language: Language,
    checks: &[usize],
    view: &mut View,
    seen: &mut HashMap<usize, usize>,
) {
    let bytes = &text.bytes[..];
    if language == Language::Python {
        for found in PYTHON.parts(bytes) {
            let (Some(kind), Some(name)) = (found.get(2), found.get(3)) else { continue };
            let is_class = kind.as_bytes() == b"class";
            let mut guards = Vec::new();
            let mut open = false;
            if let Some(signature) = signature(text, name.start())
                && bytes[name.end()..signature.start].is_empty()
            {
                guards.extend(depends(&bytes[signature.clone()]));
                if is_class {
                    let bases = MIXIN.parts(&bytes[signature]).map(|found| string(&found[1]));
                    guards.extend(
                        bases
                            .filter(|base| {
                                is_guard(base)
                                    || base == "UserPassesTestMixin"
                                    || base == "AccessMixin"
                            })
                            .collect::<Vec<_>>(),
                    );
                }
            }
            if is_class {
                let rest = &bytes[name.end()..bytes.len().min(name.end() + 4 * BODY)];
                let end = rest.windows(7).position(|w| w == b"\nclass ").unwrap_or(rest.len());
                for found in CLASSES.parts(&rest[..end]) {
                    let list = found[2].trim_ascii();
                    match list.is_empty() || OPEN.is_in(list) {
                        true => open |= &found[1] == b"permission_classes",
                        false => guards.push(string(&found[1])),
                    }
                }
            }
            let start = kind.start();
            let known = seen.get(&name.start()).copied();
            if let Some(known) = known.and_then(|index| view.units.get_mut(index)) {
                if is_class {
                    known.guards.extend(guards);
                    known.open |= open;
                }
                continue;
            }
            let mut unit =
                unit(text, checks, string(name.as_bytes()), guards, open, start, name.start());
            if is_class {
                unit.inside = Some("class".into());
            }
            view.units.push(unit);
        }
        return;
    }
    if !matches!(language, Language::Jvm | Language::CSharp | Language::Php) {
        return;
    }
    for pattern in [&METHOD, &CLASS] {
        for found in pattern.parts(bytes) {
            let (Some(all), Some(name)) = (found.get(0), found.get(1)) else { continue };
            if text.is_quoted(&name.range()) || seen.contains_key(&name.start()) {
                continue;
            }
            let own = string(name.as_bytes());
            let at =
                all.start() + all.as_bytes().iter().take_while(|b| b.is_ascii_whitespace()).count();
            view.units.push(unit(text, checks, own, Vec::new(), false, at, name.start()));
        }
    }
}

fn routes(text: &Text, view: &mut View) -> HashSet<usize> {
    let bytes = &text.bytes[..];
    let mut own = HashSet::new();
    for found in ROUTE.parts(bytes) {
        let (Some(all), Some(path)) = (found.get(0), found.get(3)) else { continue };
        let object = string(&found[1]);
        let lower = object.to_ascii_lowercase();
        if [
            "axios", "http", "client", "request", "fetch", "api", "agent", "$http", "cache",
            "config",
        ]
        .iter()
        .any(|one| lower.ends_with(one))
            || text.is_quoted(&(all.start()..all.start() + object.len()))
        {
            continue;
        }
        let head = &bytes[all.range()];
        let Some(open) = head.iter().rposition(|byte| *byte == b'(').map(|at| at + all.start())
        else {
            continue;
        };
        let parts = arguments(text, open);
        if parts.len() < 2 {
            continue;
        }
        let mut guards = Vec::new();
        let mut opened = false;
        for part in &parts[1..parts.len() - 1] {
            guards.extend(guards_in(&bytes[part.clone()]));
        }
        let handler = bytes[parts[parts.len() - 1].clone()].trim_ascii();
        if let Some(call) =
            CALL.parts(handler).next().filter(|m| m.get(0).is_some_and(|m| m.start() == 0))
        {
            guards.extend(Some(string(&call[1])).filter(|name| is_guard(name)));
        }
        let far = all.start().saturating_sub(300);
        let ends = |byte: &u8| matches!(byte, b';' | b'{' | b'}');
        let start = bytes[far..all.start()].iter().rposition(ends).map_or(far, |at| far + at + 1);
        let is_php = head.contains(&b':') || head.windows(2).any(|w| w == b"->");
        let named = |list: &[u8]| -> Vec<String> {
            match is_php {
                true => string(list)
                    .split(['\'', '"', '[', ']', ',', ' '])
                    .filter(|name| is_php_guard(name) && !name.is_empty())
                    .map(str::to_string)
                    .collect(),
                false => guards_in(list),
            }
        };
        for found in BEFORE_ROUTE.parts(&bytes[start..all.start()]) {
            guards.extend(named(&found[1]));
        }
        let end = text.close(open).unwrap_or(open);
        let rest = &bytes[end..bytes.len().min(end + 500)];
        let rest = &rest[..rest.iter().position(|byte| *byte == b';').unwrap_or(0)];
        for found in AFTER_ROUTE.parts(rest) {
            match &found[1] {
                b"middleware" => guards.extend(named(&found[2])),
                b"can" if is_php => guards.push("can".into()),
                b"RequireAuthorization" => {
                    own.extend(found.get(1).map(|name| end + name.start()));
                    guards.push("RequireAuthorization".into());
                }
                b"AllowAnonymous" => opened = true,
                _ => {}
            }
        }
        let method = string(&found[2]).to_ascii_lowercase();
        let method = method.trim_start_matches("map").to_string();
        let shown: String = format!("{} {}", method.to_uppercase(), string(path.as_bytes()));
        view.units.push(Unit {
            key: format!("{object} {shown}"),
            shown,
            guards,
            open: opened,
            inside: Some("route".into()),
            range: line(text, all.start()),
            calls: 0,
        });
    }
    own
}

fn broad(text: &Text, language: Language, own: &HashSet<usize>, view: &mut View) {
    let bytes = &text.bytes[..];
    let mut add = |name: String, access: bool, range: Range<usize>| {
        view.broad.push(Broad { name, access, range });
    };
    match language {
        Language::Script | Language::Go => {
            for found in USED.parts(bytes) {
                let (Some(all), Some(list)) = (found.get(0), found.get(1)) else { continue };
                let names = IDENTIFIER.all(list.as_bytes()).take(8);
                for name in names.map(|range| string(&list.as_bytes()[range])) {
                    let access = is_checked(&name);
                    if access || is_protection(&name) {
                        add(name, access, line(text, all.start() + 1));
                        break;
                    }
                }
            }
            for found in GROUP.parts(bytes).filter(|_| language == Language::Go) {
                let Some(list) = found.get(1) else { continue };
                for name in guards_in(list.as_bytes()) {
                    add(name, true, line(text, list.start()));
                }
            }
        }
        Language::Ruby => {
            for found in FILTER.parts(bytes) {
                let Some(name) = found.get(1).or(found.get(2)) else { continue };
                let text_name = string(name.as_bytes());
                if is_guard(&text_name) || text_name.contains("authorize") {
                    add(text_name, true, line(text, name.start()));
                }
            }
        }
        Language::Php => {
            for found in PHP_BROAD.parts(bytes) {
                let Some(name) = found.get(1).or(found.get(2)) else { continue };
                let text_name = string(name.as_bytes());
                if is_php_guard(&text_name) {
                    add(text_name, true, line(text, found.get(0).map_or(0, |all| all.start())));
                }
            }
        }
        Language::Python => {
            for found in MIDDLEWARE.parts(bytes) {
                let Some(name) = (1..4).find_map(|group| found.get(group)) else { continue };
                let text_name = string(name.as_bytes());
                let access = is_guard(&text_name);
                if access || is_protection(&text_name) || text_name.starts_with("XFrame") {
                    add(text_name, access, line(text, found.get(0).map_or(0, |all| all.start())));
                }
            }
        }
        Language::CSharp => {
            for found in USES.parts(bytes) {
                let Some(name) = found.get(1).or(found.get(2)) else { continue };
                if own.contains(&name.start()) {
                    continue;
                }
                let text_name = string(name.as_bytes());
                add(
                    text_name.clone(),
                    text_name.starts_with("Require"),
                    line(text, found.get(0).map_or(0, |all| all.start())),
                );
            }
        }
        Language::Jvm | Language::Rust => {}
    }
}

fn by_key(units: &[Unit]) -> BTreeMap<&str, Vec<&Unit>> {
    let mut keys: BTreeMap<&str, Vec<&Unit>> = BTreeMap::new();
    for unit in units {
        keys.entry(&unit.key).or_default().push(unit);
    }
    keys
}

fn only_marks(before: &Unit, after: &Unit) -> bool {
    let guarded = |unit: &Unit| unit.guards.iter().any(|name| name == "UseGuards");
    guarded(before)
        && !guarded(after)
        && after.guards.iter().all(|name| before.guards.contains(name))
}

pub fn compare(views: &[(View, View)]) -> Vec<Loss> {
    let mut losses = Vec::new();
    let count = |pick: fn(&(View, View)) -> &View| {
        let mut names: HashMap<&str, usize> = HashMap::new();
        for one in views.iter().flat_map(|pair| &pick(pair).broad).filter(|one| one.access) {
            *names.entry(&one.name).or_default() += 1;
        }
        names
    };
    let (had, has) = (count(|pair| &pair.0), count(|pair| &pair.1));
    let anywhere = has.iter().any(|(name, count)| *count > had.get(name).copied().unwrap_or(0));
    let mut fresh: HashMap<&str, Vec<(usize, &Unit)>> = HashMap::new();
    for (index, (before, after)) in views.iter().enumerate() {
        let known: HashSet<_> = before.units.iter().map(|unit| &unit.key[..]).collect();
        for unit in after.units.iter().filter(|unit| !known.contains(&unit.key[..])) {
            fresh.entry(&unit.key).or_default().push((index, unit));
        }
    }
    for (index, (before, after)) in views.iter().enumerate() {
        let gained_here = {
            let count = |view: &View| view.broad.iter().filter(|one| one.access).count();
            count(after) > count(before)
        };
        let new = by_key(&after.units);
        for (key, old) in by_key(&before.units) {
            let Some(guarded) = old.iter().find(|unit| !unit.guards.is_empty()) else { continue };
            let here: Vec<(usize, &Unit)> = match new.get(key) {
                Some(units) => units.iter().map(|unit| (index, *unit)).collect(),
                None => fresh.get(key).cloned().unwrap_or_default(),
            };
            let is_bare = |unit: &Unit| unit.guards.is_empty() || only_marks(guarded, unit);
            let bare_before = old.iter().filter(|unit| is_bare(unit)).count();
            let calls = old.iter().map(|unit| unit.calls).max().unwrap_or(0);
            let guarded_before = old.len() - bare_before;
            let guarded_after = here.iter().filter(|(_, unit)| !is_bare(unit)).count();
            let mut bare: Vec<_> = here
                .into_iter()
                .filter(|(_, unit)| is_bare(unit) && (unit.open || unit.calls <= calls))
                .collect();
            if bare.len() <= bare_before || guarded_after >= guarded_before || gained_here {
                continue;
            }
            for (file, unit) in bare.split_off(bare_before) {
                let class = |view: &View| {
                    let inside = unit.inside.as_deref().unwrap_or_default();
                    let is_it = |one: &&Unit| one.shown == inside && !one.guards.is_empty();
                    view.units.iter().find(is_it).map(|one| one.guards.len()).unwrap_or(0)
                };
                let (class_before, class_after) = (class(before), class(&views[file].1));
                if class_after > class_before && !unit.open {
                    continue;
                }
                losses.push(Loss {
                    file,
                    in_before: false,
                    what: Lost::Unit {
                        shown: unit.shown.clone(),
                        guard: guarded.guards[0].clone(),
                        open: unit.open,
                    },
                    range: unit.range.clone(),
                    softer: anywhere || (class_after > 0 && !unit.open),
                });
            }
        }
        if !after.exists {
            continue;
        }
        for access in [true, false] {
            let names = |view: &View| {
                let mut names: BTreeMap<String, Vec<Range<usize>>> = BTreeMap::new();
                for one in view.broad.iter().filter(|one| one.access == access) {
                    names.entry(one.name.clone()).or_default().push(one.range.clone());
                }
                names
            };
            let (old, new) = (names(before), names(after));
            let total = |names: &BTreeMap<String, Vec<Range<usize>>>| {
                names.values().map(Vec::len).sum::<usize>()
            };
            if total(&new) >= total(&old) {
                continue;
            }
            let extra = |name: &str| {
                let count = |pick: fn(&(View, View)) -> &View| {
                    let all = views.iter().flat_map(|pair| &pick(pair).broad);
                    all.filter(|one| one.name == name).count()
                };
                count(|pair| &pair.1) >= count(|pair| &pair.0)
            };
            for (name, places) in old {
                let left = new.get(&name).map_or(0, Vec::len);
                let written = |view: &View| {
                    let guards = view.units.iter().flat_map(|unit| &unit.guards);
                    guards.filter(|guard| **guard == name).count()
                };
                if left >= places.len() || extra(&name) || written(after) > written(before) {
                    continue;
                }
                losses.push(Loss {
                    file: index,
                    in_before: true,
                    what: Lost::Broad { name, access },
                    range: places[left].clone(),
                    softer: anywhere,
                });
            }
        }
    }
    losses
}

#[cfg(test)]
mod tests {
    use super::is_guard;

    #[test]
    fn a_guard_is_known_by_its_words() {
        for name in [
            "login_required",
            "requireAuth",
            "requireSignIn",
            "reqOwner",
            "PreAuthorize",
            "authenticate_user!",
            "UseGuards",
            "verifyToken",
            "require_admin",
            "IsGranted",
            "RolesAllowed",
            "ensureLoggedIn",
            "auth.login_required",
            "get_current_user",
        ] {
            let expected = name != "get_current_user";
            assert_eq!(is_guard(name), expected, "{name}");
        }
        for name in [
            "TwoFactorAuthForm",
            "optionalAuth",
            "authController",
            "listUsers",
            "loginHandler",
            "createRole",
        ] {
            assert!(!is_guard(name), "{name}");
        }
    }
}
