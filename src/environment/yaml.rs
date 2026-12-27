use std::ops::Range;
use std::rc::Rc;

const DEEPEST: usize = 64;
const MOST: usize = 200_000;

pub struct Entry {
    pub document: usize,
    pub path: Vec<Rc<str>>,
    pub value: String,
    pub range: Range<usize>,
    pub lines: Vec<Range<usize>>,
}

impl Entry {
    pub fn key(&self) -> &str {
        self.path.iter().rev().find(|part| !part.starts_with('#')).map_or("", |part| part)
    }

    pub fn plain(&self) -> &str {
        self.value.trim_matches(['"', '\''])
    }

    pub fn names(&self) -> Vec<&str> {
        self.path.iter().map(|part| &**part).filter(|part| !part.starts_with('#')).collect()
    }

    pub fn items(&self) -> impl Iterator<Item = &str> {
        let inside = self.value.trim_start_matches(['[', '{']).trim_end_matches([']', '}']);
        inside
            .split(',')
            .map(|item| item.trim().trim_matches(['"', '\'']))
            .filter(|i| !i.is_empty())
    }
}

struct Level {
    indent: usize,
    name: Rc<str>,
    items: usize,
}

pub fn read(text: &str) -> Option<Vec<Entry>> {
    let mut entries: Vec<Entry> = Vec::new();
    let mut levels: Vec<Level> = Vec::new();
    let (mut document, mut start) = (0, 0);
    let mut block: Option<(usize, usize)> = None;
    for whole in text.split_inclusive('\n') {
        let from = start;
        start += whole.len();
        let body = whole.trim_start_matches(' ');
        let mut indent = whole.len() - body.len();
        let mut body = body.trim_end();
        if body.is_empty() {
            continue;
        }
        if let Some((parent, entry)) = block {
            if indent > parent {
                if let Some(entry) = entries.get_mut(entry)
                    && !body.starts_with('#')
                {
                    entry.lines.push(from + indent..from + indent + body.len());
                }
                continue;
            }
            block = None;
        }
        if body.starts_with('#') || body.starts_with('%') || body.starts_with("{{") {
            continue;
        }
        if indent == 0 && (body == "---" || body.starts_with("--- ")) {
            document += 1;
            levels.clear();
            continue;
        }
        let line_start = from + indent;
        let line_end = from + indent + body.len();
        let mut parent = indent;
        while let Some(rest) = body.strip_prefix("- ").or((body == "-").then_some("")) {
            levels.retain(|level| {
                level.indent < indent || (level.indent == indent && !level.name.starts_with('#'))
            });
            let number = match levels.last_mut() {
                Some(level) => {
                    level.items += 1;
                    level.items
                }
                None => entries.len(),
            };
            levels.push(Level { indent, name: format!("#{number}").into(), items: 0 });
            let trimmed = rest.trim_start_matches(' ');
            parent = indent;
            indent += body.len() - trimmed.len();
            body = trimmed;
            if levels.len() > DEEPEST {
                return None;
            }
        }
        let (name, value) = split(body);
        if let Some(name) = name {
            levels.retain(|level| level.indent < indent);
            levels.push(Level { indent, name: name.into(), items: 0 });
            parent = indent;
        }
        if levels.len() > DEEPEST || entries.len() > MOST {
            return None;
        }
        let value = without_comment(value);
        let is_block = value.starts_with(['|', '>'])
            && value[1..].chars().all(|c| matches!(c, '+' | '-' | '0'..='9'));
        if is_block {
            block = Some((parent, entries.len()));
        }
        entries.push(Entry {
            document,
            path: levels.iter().map(|level| level.name.clone()).collect(),
            value: if is_block { String::new() } else { value.to_string() },
            range: line_start..line_end,
            lines: Vec::new(),
        });
    }
    Some(entries)
}

fn split(body: &str) -> (Option<&str>, &str) {
    if let Some(quote) = body.chars().next().filter(|c| matches!(c, '"' | '\'')) {
        let Some(end) = body[1..].find(quote).map(|end| end + 1) else { return (None, body) };
        let rest = body[end + 1..].trim_start();
        return match rest.strip_prefix(':') {
            Some(value) if value.is_empty() || value.starts_with(' ') => {
                (Some(&body[1..end]), value.trim())
            }
            _ => (None, body),
        };
    }
    if body.starts_with(['[', '{']) {
        return (None, body);
    }
    if let Some((name, value)) = body.split_once(": ") {
        return (Some(name.trim()), value.trim());
    }
    match body.strip_suffix(':') {
        Some(name) => (Some(name.trim()), ""),
        None => (None, body),
    }
}

fn without_comment(value: &str) -> &str {
    let mut quoted = None;
    let bytes = value.as_bytes();
    for (at, byte) in bytes.iter().enumerate() {
        match (quoted, byte) {
            (Some(open), byte) if open == *byte => quoted = None,
            (None, b'"' | b'\'') if at == 0 || !bytes[at - 1].is_ascii_alphanumeric() => {
                quoted = Some(*byte);
            }
            (None, b'#') if at == 0 || bytes[at - 1] == b' ' => return value[..at].trim_end(),
            _ => {}
        }
    }
    value
}

#[cfg(test)]
mod tests {
    use super::read;

    #[test]
    fn keys_lists_and_blocks_are_read() {
        let text = "on: push # no\njobs:\n  a:\n    steps:\n    - uses: x@v1\n    - name: 'b: c'\n      run: |\n        one: 1\n\n        two\n    needs: [x, y]\n---\nkind: Pod\n";
        let entries = read(text).unwrap();
        let shown: Vec<_> = entries
            .iter()
            .map(|entry| {
                let lines: Vec<_> = entry.lines.iter().map(|range| &text[range.clone()]).collect();
                format!(
                    "{} {}={}{}",
                    entry.document,
                    entry.path.join("/"),
                    entry.value,
                    lines.join("|")
                )
            })
            .collect();
        assert_eq!(
            shown,
            [
                "0 on=push",
                "0 jobs=",
                "0 jobs/a=",
                "0 jobs/a/steps=",
                "0 jobs/a/steps/#1/uses=x@v1",
                "0 jobs/a/steps/#2/name='b: c'",
                "0 jobs/a/steps/#2/run=one: 1|two",
                "0 jobs/a/needs=[x, y]",
                "1 kind=Pod",
            ]
        );
        assert_eq!(entries[7].items().collect::<Vec<_>>(), ["x", "y"]);
    }

    #[test]
    fn endless_depth_is_refused() {
        let deep: String = (0..200).map(|n| format!("{}a:\n", " ".repeat(n))).collect();
        assert!(read(&deep).is_none() && read(&"- ".repeat(5000)).is_none());
    }
}
