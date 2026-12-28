use std::io::{self, IsTerminal, Read};
use std::path::Path;

use serde_json::{Map, Value as Json};
use toml::de::DeTable;
use toml_edit::{Array, DocumentMut, Item, RawString, TableLike, Value, value};

use crate::config::personal::put;
use crate::config::{self, FILE, LARGEST, Layer, Mistake, Modules};
use crate::git::Repo;
use crate::own::digest;
use crate::texts::{Lang, Problem};
use crate::{Limits, scope};

const BOM: char = '\u{feff}';
const STAMP: usize = 16;

pub type Fields = Vec<(String, Value)>;

pub struct Sheet {
    repo: Repo,
    before: Option<Vec<u8>>,
    mark: &'static str,
    pub text: String,
    pub layer: Layer,
}

pub fn stamp(text: Option<&[u8]>) -> String {
    text.map_or_else(|| "none".to_string(), |text| digest([text])[..STAMP].to_string())
}

fn wrong(what: config::Wrong) -> Problem {
    Problem::Settings(vec![Mistake { line: None, what }])
}

impl Sheet {
    pub fn open(
        folder: &Path,
        expected: Option<&str>,
        modules: Modules,
        limits: &Limits,
        lang: Lang,
    ) -> Result<Self, Problem> {
        let repo = Repo::find(folder, limits.git)?;
        let before = scope::in_folder(&repo, limits, FILE, LARGEST).map_err(wrong)?;
        if expected.is_some_and(|expected| expected != stamp(before.as_deref())) {
            return Err(Problem::Stale);
        }
        let read = config::parse(before.as_deref().unwrap_or_default(), modules);
        let layer = read.map_err(Problem::Settings)?;
        let start = || lang.starting_file(modules.iter().map(|module| module.name()), false);
        let text = before.as_ref().map(|text| String::from_utf8_lossy(text).into_owned());
        let text = text.unwrap_or_else(start);
        let (mark, text) = match text.strip_prefix(BOM) {
            Some(rest) => ("\u{feff}", rest.to_string()),
            None => ("", text),
        };
        Ok(Self { repo, before, mark, text, layer })
    }

    pub fn save(
        self,
        new: &str,
        same: impl Fn(&Layer) -> Layer,
        modules: Modules,
        limits: &Limits,
    ) -> Result<String, Problem> {
        let new = format!("{}{new}", self.mark);
        let layer = config::parse(new.as_bytes(), modules).map_err(Problem::WouldBreak)?;
        let odd = |detail: &str| Problem::NotEditable(detail.to_string());
        let before = match &self.before {
            Some(_) => self.layer,
            None => {
                let start = format!("{}{}", self.mark, self.text);
                config::parse(start.as_bytes(), modules).map_err(Problem::Settings)?
            }
        };
        if same(&layer) != same(&before) {
            return Err(odd(FILE));
        }
        let now = scope::in_folder(&self.repo, limits, FILE, LARGEST).map_err(wrong)?;
        if now != self.before {
            return Err(Problem::Stale);
        }
        let failed = |error: io::Error| Problem::NotChanged(FILE.to_string(), error.to_string());
        put(&self.repo.root, FILE, &new).map_err(failed)?;
        Ok(stamp(Some(new.as_bytes())))
    }
}

pub fn read(input: impl Read) -> Result<Map<String, Json>, Problem> {
    let mut text = Vec::new();
    let failed = |detail: String| Problem::Input(detail);
    input.take(LARGEST + 1).read_to_end(&mut text).map_err(|error| failed(error.to_string()))?;
    if text.len() as u64 > LARGEST {
        return Err(Problem::LargeInput(LARGEST));
    }
    serde_json::from_slice(&text).map_err(|error| failed(error.to_string()))
}

pub fn input() -> Result<Map<String, Json>, Problem> {
    let input = io::stdin();
    if input.is_terminal() {
        return Err(Problem::NoInput);
    }
    read(input.lock())
}

pub fn text_of(given: &Map<String, Json>, key: &str) -> Option<String> {
    given.get(key).and_then(Json::as_str).filter(|text| !text.is_empty()).map(str::to_string)
}

pub fn fields(given: &Map<String, Json>, known: &[&str]) -> Result<Fields, Problem> {
    let odd = |key: &str| Problem::Input(key.to_string());
    if let Some(key) = given.keys().find(|key| !known.contains(&&key[..])) {
        return Err(odd(key));
    }
    let mut fields = Fields::new();
    for key in known {
        let new = match given.get(*key) {
            None | Some(Json::Null) => continue,
            Some(Json::String(text)) => Value::from(&text[..]),
            Some(Json::Bool(is_on)) => Value::from(*is_on),
            Some(Json::Array(items)) if items.is_empty() => continue,
            Some(Json::Array(items)) => {
                let texts: Option<Vec<_>> = items.iter().map(Json::as_str).collect();
                Value::from(texts.ok_or_else(|| odd(key))?.into_iter().collect::<Array>())
            }
            Some(_) => return Err(odd(key)),
        };
        fields.push((key.to_string(), new));
    }
    Ok(fields)
}

fn texts(value: &Value) -> Option<Vec<&str>> {
    match value {
        Value::String(text) => Some(vec![text.value()]),
        Value::Array(items) => items.iter().map(Value::as_str).collect(),
        _ => None,
    }
}

fn is_same(old: &Value, new: &Value) -> bool {
    match (old, new) {
        (Value::Boolean(old), Value::Boolean(new)) => old.value() == new.value(),
        _ => texts(old).is_some_and(|old| Some(old) == texts(new)),
    }
}

fn split(decor: &str) -> (&str, &str) {
    decor.split_at(decor.find('\n').unwrap_or(0))
}

fn adjusted(old: &Array, new: &Array) -> Array {
    let decors = old.iter().map(|one| one.decor().prefix().and_then(RawString::as_str));
    let starts: Vec<_> = decors.map(Option::unwrap_or_default).collect();
    let end = old.trailing().as_str().unwrap_or_default();
    let indent = starts.iter().rev().find_map(|start| Some(&start[start.rfind('\n')?..]));
    let (mut list, mut left) = (Array::new(), "");
    for one in new.iter() {
        let known = old.iter().position(|old| old.as_str() == one.as_str());
        let above = known.map(|at| split(starts[at]).1).filter(|start| start.contains('\n'));
        let usual = indent.unwrap_or(if list.is_empty() { "" } else { " " });
        let mut one = known.and_then(|at| old.get(at)).unwrap_or(one).clone();
        one.decor_mut().set_prefix(format!("{left}{}", above.unwrap_or(usual)));
        list.push_formatted(one);
        left = known.map_or("", |at| split(starts.get(at + 1).unwrap_or(&end)).0);
    }
    list.set_trailing(format!("{left}{}", split(end).1));
    list.set_trailing_comma(old.trailing_comma() || !left.is_empty());
    list
}

pub fn fill(table: &mut dyn TableLike, editable: &[&str], fields: &Fields) {
    for key in editable {
        let new = fields.iter().find(|(name, _)| name == key).map(|(_, new)| new);
        let Some(new) = new else {
            table.remove(key);
            continue;
        };
        let Some(old) = table.get_mut(key).and_then(Item::as_value_mut) else {
            table.insert(key, value(new.clone()));
            continue;
        };
        if is_same(old, new) {
            continue;
        }
        let mut new = match (&*old, new) {
            (Value::Array(old), Value::Array(new)) => Value::Array(adjusted(old, new)),
            _ => new.clone(),
        };
        *new.decor_mut() = old.decor().clone();
        *old = new;
    }
}

pub fn document(text: &str) -> Result<DocumentMut, Problem> {
    text.parse().map_err(|error| Problem::NotEditable(format!("{error}")))
}

pub fn like(new: &str, old: &str) -> String {
    let plain = new.replace("\r\n", "\n");
    if old.contains("\r\n") { plain.replace('\n', "\r\n") } else { plain }
}

pub fn ends(table: &DeTable) -> Option<(usize, usize)> {
    let first = table.keys().map(|key| key.span().start).min()?;
    Some((first, table.values().map(|value| value.span().end).max()?))
}

pub fn without(text: &str, first: usize, last: usize) -> String {
    let start_of = |at: usize| text[..at].rfind('\n').map_or(0, |end| end + 1);
    let end_of = |at: usize| text[at..].find('\n').map_or(text.len(), |end| at + end + 1);
    let mut start = start_of(first);
    while !text[start..].trim_start().starts_with('[') && start > 0 {
        start = start_of(start - 1);
    }
    while start > 0 && text[start_of(start - 1)..start].trim_start().starts_with('#') {
        start = start_of(start - 1);
    }
    let mut end = end_of(last);
    if text[..start].is_empty() || text[start_of(start.saturating_sub(1))..start].trim().is_empty()
    {
        while end < text.len() && text[end..end_of(end)].trim().is_empty() {
            end = end_of(end);
        }
    }
    format!("{}{}", &text[..start], &text[end..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_table_goes_with_its_comments_and_nothing_else() {
        let text = "# all\n\n# mine\n[[rules]]\n# in\nid = \"a\" # b\n\n# other\n[[rules]]\nid = \"b\"\n\n# end\n";
        let at = text.find("id = \"a\"").unwrap();
        let rest = "# all\n\n# other\n[[rules]]\nid = \"b\"\n\n# end\n";
        assert_eq!(without(text, at, at + 7), rest);
        let at = rest.find("id").unwrap();
        assert_eq!(without(rest, at, at + 7), "# all\n\n# end\n");
        assert_eq!(without("[[rules]]\nid = \"b\"", 10, 18), "");
    }

    #[test]
    fn a_list_keeps_the_comments_of_what_stays() {
        let changed = |text: &str, list: &[&str]| {
            let mut table: DocumentMut = text.parse().unwrap();
            let given = serde_json::json!({"a": list});
            let fields = fields(given.as_object().unwrap(), &["a"]).unwrap();
            fill(table.as_table_mut(), &["a"], &fields);
            table.to_string()
        };
        let long = "a = [\n  \"x\", # one\n  # about y\n  \"y\", # two\n  \"z\", # three\n]\n";
        for (list, expected) in [
            (["x", "z"], "a = [\n  \"x\", # one\n  \"z\", # three\n]\n"),
            (["y", "n"], "a = [\n  # about y\n  \"y\", # two\n  \"n\",\n]\n"),
        ] {
            assert_eq!(changed(long, &list), expected);
        }
        assert_eq!(changed("a = [\"x\", \"y\"]\n", &["y"]), "a = [\"y\"]\n");
        let more = changed("a = [\"x\"]\n", &["y", "x", "z"]);
        assert_eq!(more, "a = [\"y\", \"x\", \"z\"]\n");
        let list = changed("a = \"x\" # c\n", &["y", "x"]);
        assert_eq!(list, "a = [\"y\", \"x\"] # c\n");
    }

    #[test]
    fn what_comes_in_has_a_limit() {
        assert!(matches!(read(io::repeat(b' ')), Err(Problem::LargeInput(_))));
        assert!(matches!(read(&b"[]"[..]), Err(Problem::Input(_))));
        assert!(matches!(read(&b"{"[..]), Err(Problem::Input(_))));
    }
}
