use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reach {
    Everything,
    AnyOrder,
    AnyCode,
    Harm,
    AnyPath,
    Some,
    Look,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Rule {
    pub tool: String,
    pub what: String,
}

pub fn split(text: &str) -> Vec<&str> {
    let mut pieces = Vec::new();
    let (mut depth, mut start) = (0_usize, 0);
    for (at, character) in text.char_indices() {
        match character {
            '(' => depth += 1,
            ')' => depth = depth.saturating_sub(1),
            ',' | ' ' | '\n' | '\t' if depth == 0 => {
                pieces.push(&text[start..at]);
                start = at + 1;
            }
            _ => {}
        }
    }
    pieces.push(&text[start..]);
    pieces.retain(|piece| !piece.is_empty());
    pieces
}

impl Rule {
    pub fn new(tool: &str, what: &str) -> Self {
        let tool = match &tool.trim().to_ascii_lowercase()[..] {
            "shell" | "command" | "run_command" => "bash".to_string(),
            "write" | "patch" | "notebookedit" | "write_file" | "edit_file" => "edit".to_string(),
            "read_file" => "read".to_string(),
            "read_url" => "webfetch".to_string(),
            "task" | "subagent" => "agent".to_string(),
            tool => tool.to_string(),
        };
        let what = what.trim();
        let mut what = match what.strip_suffix(":*") {
            Some(start) if tool == "bash" || tool == "powershell" => format!("{start} *"),
            _ => what.to_string(),
        };
        if matches!(what.trim(), "*" | "**" | "**/*" | "./**" | "regex:.*" | ".*") {
            what.clear();
        }
        Self { tool, what }
    }

    pub fn read(text: &str) -> Self {
        let text = text.trim();
        match text.split_once('(') {
            Some((tool, rest)) => Self::new(tool, rest.strip_suffix(')').unwrap_or(rest)),
            None => Self::new(text, ""),
        }
    }

    pub fn covers(&self, other: &Self) -> bool {
        let tool = self.tool == "*" || self.tool == other.tool;
        let what = self.what.is_empty()
            || self.what == other.what
            || self.what.strip_suffix('*').is_some_and(|start| {
                other.what.starts_with(start) || other.what == start.trim_end()
            });
        tool && what
    }

    pub fn reach(&self) -> Reach {
        let what = self.what.trim_start_matches("regex:");
        let everywhere = ["//**", "//*", "/**", "/*", "/", "~/**", "~/*", "~", "~/", "$home/**"];
        match &self.tool[..] {
            "*" => Reach::Everything,
            "bash" | "powershell" | "unsandboxed" | "monitor" if what.is_empty() => Reach::AnyOrder,
            "bash" | "powershell" | "unsandboxed" | "monitor" => order(what),
            "edit" | "external_directory" => {
                let all = everywhere.contains(&&what.to_ascii_lowercase()[..]);
                if all { Reach::AnyPath } else { Reach::Some }
            }
            "read" if what.starts_with(['/', '~', '$']) => Reach::Some,
            "webfetch" if what.is_empty() => Reach::Some,
            "read" | "glob" | "grep" | "ls" | "list" | "webfetch" | "websearch" | "agent"
            | "skill" | "todowrite" | "todoread" | "question" | "askuserquestion" | "lsp"
            | "codesearch" | "toolsearch" | "taskoutput" | "bashoutput" | "exitplanmode"
            | "doom_loop" => Reach::Look,
            _ => Reach::Some,
        }
    }
}

fn order(what: &str) -> Reach {
    let Some(star) = what.find('*') else { return Reach::Some };
    let fixed = &what[..star];
    let mut words = fixed.split_whitespace().skip_while(|word| {
        word.split_once('=')
            .is_some_and(|(name, _)| name.bytes().all(|b| b.is_ascii_uppercase() || b == b'_'))
    });
    let Some(program) = words.next() else { return Reach::AnyOrder };
    let program = program.rsplit(['/', '\\']).next().unwrap_or(program).to_ascii_lowercase();
    let program = program.trim_end_matches(".exe");
    let open = words.all(|word| word.starts_with('-'));
    let family = program.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    match family {
        "sudo" | "doas" | "su" | "rm" | "dd" | "mkfs" | "shred" => Reach::Harm,
        "bash" | "sh" | "zsh" | "fish" | "dash" | "ksh" | "powershell" | "pwsh" | "cmd" | "env"
        | "eval" | "exec" | "source" | "xargs" | "nohup" | "timeout" | "python" | "node"
        | "deno" | "bun" | "perl" | "ruby" | "php" | "lua" | "awk" | "osascript" | "npx"
        | "bunx" | "uvx" | "pipx" | "docker" | "podman" | "ssh" | "make" | "just"
            if open =>
        {
            Reach::AnyCode
        }
        _ => Reach::Some,
    }
}

pub struct Prefix {
    pub rule: Rule,
    pub decision: String,
    pub range: Range<usize>,
}

#[derive(Debug, PartialEq)]
enum Token {
    Word(String),
    Text(String),
    Sign(char),
}

pub fn starlark(text: &str) -> (Vec<Prefix>, bool) {
    let (tokens, mut clear) = tokens(text);
    let mut found = Vec::new();
    let mut at = 0;
    while at < tokens.len() {
        let (token, start) = (&tokens[at].0, tokens[at].1.start);
        at += 1;
        let Token::Word(name) = token else {
            clear = false;
            continue;
        };
        let opens = tokens.get(at).is_some_and(|(token, _)| *token == Token::Sign('('));
        if name != "prefix_rule" || !opens {
            clear = false;
            continue;
        }
        let (mut depth, mut field) = (0_usize, String::new());
        let (mut words, mut decision) = (Vec::new(), "allow".to_string());
        let mut end = None;
        while let Some((token, range)) = tokens.get(at) {
            at += 1;
            match token {
                Token::Sign('(' | '[') => depth += 1,
                Token::Sign(')' | ']') => {
                    depth = depth.saturating_sub(1);
                    if depth == 0 {
                        end = Some(range.end);
                        break;
                    }
                }
                Token::Sign(',' | '=') => {}
                Token::Word(word) if depth == 1 => field.clone_from(word),
                Token::Text(text) if field == "pattern" && depth == 2 => words.push(text.clone()),
                Token::Text(text) if field == "pattern" && depth == 3 => {
                    match words.last_mut().filter(|_| tokens[at - 2].0 != Token::Sign('[')) {
                        Some(last) => *last += &format!("|{text}"),
                        None => words.push(text.clone()),
                    }
                }
                Token::Text(text) if field == "decision" => decision.clone_from(text),
                Token::Text(_) => {}
                _ => clear &= !matches!(&field[..], "pattern" | "decision"),
            }
        }
        let Some(end) = end.filter(|_| !words.is_empty()) else {
            clear = false;
            continue;
        };
        let rule = Rule::new("bash", &format!("{} *", words.join(" ")));
        found.push(Prefix { rule, decision, range: start..end });
    }
    (found, clear)
}

fn tokens(text: &str) -> (Vec<(Token, Range<usize>)>, bool) {
    let mut tokens = Vec::new();
    let mut at = 0;
    while let Some(first) = text[at..].chars().next() {
        let rest = &text[at..];
        let start = at;
        let is_word = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.');
        let token = match first {
            '#' => {
                at += rest.find('\n').unwrap_or(rest.len());
                continue;
            }
            '"' | '\'' => {
                let triple = [first; 3].iter().collect::<String>();
                let long = rest.starts_with(&triple);
                let quote = if long { &triple[..] } else { &triple[..1] };
                let mut value = String::new();
                let mut inside = rest[quote.len()..].char_indices();
                let end = loop {
                    let Some((place, character)) = inside.next() else { return (tokens, false) };
                    if rest[quote.len() + place..].starts_with(quote) {
                        break quote.len() * 2 + place;
                    }
                    match character {
                        '\\' => value.extend(inside.next().map(|(_, next)| next)),
                        '\n' if !long => return (tokens, false),
                        character => value.push(character),
                    }
                };
                at += end;
                Token::Text(value)
            }
            first if first.is_whitespace() => {
                at += first.len_utf8();
                continue;
            }
            first if is_word(first) => {
                at += rest.find(|c| !is_word(c)).unwrap_or(rest.len());
                Token::Word(text[start..at].to_string())
            }
            first => {
                at += first.len_utf8();
                Token::Sign(first)
            }
        };
        tokens.push((token, start..at));
    }
    (tokens, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_permission_gives_is_measured() {
        let cases = [
            ("Bash", Reach::AnyOrder),
            ("Bash(*)", Reach::AnyOrder),
            ("Bash(:*)", Reach::AnyOrder),
            ("Bash(* --version)", Reach::AnyOrder),
            ("command(*)", Reach::AnyOrder),
            ("Bash(python3:*)", Reach::AnyCode),
            ("Bash(python3.12 *)", Reach::AnyCode),
            ("Bash(/bin/bash -c *)", Reach::AnyCode),
            ("Bash(X=1 npx -y *)", Reach::AnyCode),
            ("Bash(sudo apt *)", Reach::Harm),
            ("Bash(rm -rf:*)", Reach::Harm),
            ("Bash(rm -rf node_modules)", Reach::Some),
            ("Bash(npx prettier *)", Reach::Some),
            ("Bash(npm run test:*)", Reach::Some),
            ("Bash(git *)", Reach::Some),
            ("Edit", Reach::Some),
            ("Write(~/**)", Reach::AnyPath),
            ("Read(./src/**)", Reach::Look),
            ("Read(~/.ssh/id)", Reach::Some),
            ("WebFetch(domain:a.b)", Reach::Look),
            ("mcp__x__y", Reach::Some),
            ("*", Reach::Everything),
        ];
        for (text, reach) in cases {
            assert_eq!(Rule::read(text).reach(), reach, "{text}");
        }
    }

    #[test]
    fn a_wider_rule_covers_a_narrower_one() {
        let covers = |one: &str, other: &str| Rule::read(one).covers(&Rule::read(other));
        assert!(covers("Bash", "Bash(rm:*)") && covers("Bash(rm:*)", "Bash(rm *)"));
        assert!(covers("Bash(rm:*)", "Bash(rm)") && covers("*", "Read(a)"));
        assert!(!covers("Bash(rm -rf *)", "Bash(rm *)") && !covers("Read", "Edit"));
    }

    #[test]
    fn lists_of_tools_are_split() {
        assert_eq!(
            split("Read, Bash(git add *) Grep,Bash(a, b)"),
            ["Read", "Bash(git add *)", "Grep", "Bash(a, b)"]
        );
    }

    #[test]
    fn codex_rules_are_read() {
        let text = "# prefix_rule(pattern=[\"no\"])\nprefix_rule(\n  pattern = [\"gh\", [\"view\", 'list']],\n  \
                    justification = \"\"\"it's (ok)\"\"\",\n  match = [[\"gh\", \"view\"]],\n)\n\
                    prefix_rule(decision=\"forbidden\", pattern=[\"rm\"])\n";
        let (found, clear) = starlark(text);
        assert!(clear);
        let shown: Vec<_> = found.iter().map(|p| (&p.rule.what[..], &p.decision[..])).collect();
        assert_eq!(shown, [("gh view|list *", "allow"), ("rm *", "forbidden")]);
        assert!(text[found[1].range.clone()].ends_with("[\"rm\"])"));
        for text in [
            "x = [\"rm\"]\nprefix_rule(pattern = x)",
            "prefix_rule(pattern=[\"a\"",
            "'",
            "for a in b:",
        ] {
            assert!(!starlark(text).1, "{text}");
        }
        assert!(!starlark("prefix_rule(pattern=[\"a\"] + b)").1);
    }
}
