const LONGEST: usize = 160;
const RANDOM: usize = 20;

pub fn command(text: &str) -> String {
    let mut shown = String::new();
    let mut length = 0;
    let mut mask_next = false;
    let mut flag = None;
    for word in text.split_whitespace() {
        if length > 0 {
            shown.push(' ');
        }
        if length > LONGEST {
            shown.push('…');
            break;
        }
        let core = word.trim_matches(['"', '\'']);
        let lower = core.to_ascii_lowercase();
        let scheme = matches!(lower.trim_end_matches(':'), "bearer" | "basic" | "token");
        let piece = if core.contains("://") {
            url(core)
        } else if let Some(at) = core.find(['=', ':']).filter(|at| is_secret_name(&core[..*at])) {
            mask_next = at + 1 == core.len();
            format!("{}…", &core[..=at])
        } else if let Some(flag) = flag.filter(|flag| core.starts_with(flag)) {
            mask_next = core == flag;
            format!("{flag}…")
        } else if mask_next && !scheme || looks_secret(core) {
            mask_next = false;
            "…".to_string()
        } else {
            mask_next = scheme || core == "-u" || (core.starts_with('-') && is_secret_name(core));
            word.chars().take(LONGEST).collect()
        };
        flag = password_flag(core).or(flag);
        length += piece.chars().count() + 1;
        shown += &piece;
    }
    shown
}

pub fn url(text: &str) -> String {
    let (scheme, rest) = text.split_once("://").unwrap_or(("", text));
    let end = rest.find(['?', '#']).unwrap_or(rest.len());
    let place = &rest[..end];
    let host_end = place.find('/').unwrap_or(place.len());
    let (host, path) = place.split_at(host_end);
    let host = host.rsplit('@').next().unwrap_or(host);
    let path: Vec<_> =
        path.split('/').map(|part| if looks_secret(part) { "…" } else { part }).collect();
    let more = if end < rest.len() { "?…" } else { "" };
    let separator = if scheme.is_empty() { "" } else { "://" };
    let whole = format!("{scheme}{separator}{host}{}{more}", path.join("/"));
    whole.chars().take(LONGEST).collect()
}

pub fn name(text: &str) -> String {
    if looks_secret(text) { "…".to_string() } else { text.chars().take(80).collect() }
}

fn password_flag(program: &str) -> Option<&'static str> {
    match program.rsplit('/').next()? {
        "sshpass" | "mysql" | "mysqldump" | "mysqladmin" | "mariadb" => Some("-p"),
        "redis-cli" => Some("-a"),
        _ => None,
    }
}

fn is_secret_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let parts = ["token", "secret", "passw", "pwd", "apikey", "api-key", "auth", "cred", "cookie"];
    name.ends_with("key") || name.ends_with("pass") || parts.iter().any(|part| name.contains(part))
}

fn looks_secret(word: &str) -> bool {
    let known = [
        "sk-",
        "pk-",
        "ghp_",
        "gho_",
        "ghs_",
        "ghu_",
        "github_pat_",
        "glpat-",
        "xox",
        "AKIA",
        "AIza",
        "eyJ",
        "npm_",
        "hf_",
        "ctx7sk",
    ];
    let mut pieces = word.split(|c: char| !(c.is_ascii_alphanumeric() || matches!(c, '-' | '_')));
    pieces.any(|piece| {
        let digits = piece.bytes().filter(u8::is_ascii_digit).count();
        (piece.len() > 8 && known.iter().any(|start| piece.starts_with(start)))
            || (piece.len() >= RANDOM && digits >= 3 && digits < piece.len())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_are_not_repeated() {
        let cases = [
            "curl -H \"Authorization: Bearer hunter2\" https://user:hunter2@a.b/x?k=hunter2",
            "API_KEY=hunter2 run --token hunter2 --password=hunter2",
            "run sk-hunter2hunter2 ghp_hunter2xyz",
            "curl -u me:hunter2 a.b",
            "npx x --header Authorization:hunter2",
            "sshpass -p hunter2 ssh a",
            "sudo /usr/bin/mysql -u me -phunter2 -e x",
            "redis-cli -a hunter2 ping",
            "DB_PASS=hunter2 run",
            "curl https://a.b/hooks/hunter2hunter2hunter2abc",
        ];
        for case in cases {
            assert!(!command(case).contains("hunter2"), "{}", command(case));
        }
    }

    #[test]
    fn ordinary_commands_stay_as_they_are() {
        for case in [
            "npx -y @playwright/mcp@latest --port 80",
            "bash .claude/hooks/check.sh",
            "cargo fmt --all -- --check",
            "curl https://mcp.example.com/v1/mcp",
        ] {
            assert_eq!(command(case), case);
        }
        assert!(command(&"a ".repeat(100_000)).len() < 400);
    }
}
