use std::collections::HashSet;
use std::ops::Range;

use super::files::{Kind, Place, Who};
use super::permits::{self, Reach, Rule};
use super::tree::{self, Entry, Node, Tree, Value};
use super::{Fact, Mark, Mode, Opening, Problem, shown};

const LARGEST: usize = 1 << 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Wall {
    Deny,
    Ask,
    Hook,
    Isolation,
    Setting,
}

#[derive(Clone, Debug)]
pub struct Barrier {
    pub wall: Wall,
    pub subject: Rule,
    pub scope: String,
    pub range: Range<usize>,
}

#[derive(Default)]
pub struct Settings {
    pub marks: Vec<Mark>,
    pub barriers: Vec<Barrier>,
    pub open: HashSet<(String, Rule)>,
    pub hook_events: HashSet<String>,
    pub problem: Option<Problem>,
    pub unread: bool,
}

struct Reader<'a> {
    text: &'a str,
    who: Who,
    installed: bool,
    found: Settings,
}

pub fn read(place: &Place, path: &str, bytes: &[u8]) -> Settings {
    let who = place.who;
    let failed = |problem| Settings { problem: Some(problem), unread: true, ..Settings::default() };
    if bytes.len() > LARGEST {
        return failed(Problem::Large);
    }
    let Ok(text) = std::str::from_utf8(bytes) else { return failed(Problem::Broken) };
    let found = Settings::default();
    let mut reader = Reader { text, who, installed: place.installed, found };
    match place.kind {
        Kind::CodexRules => {
            let (rules, clear) = permits::starlark(text);
            for prefix in rules {
                match &prefix.decision[..] {
                    "allow" => reader.permit(prefix.rule, "", prefix.range),
                    "prompt" => reader.wall(Wall::Ask, prefix.rule, "", prefix.range),
                    _ => reader.wall(Wall::Deny, prefix.rule, "", prefix.range),
                }
            }
            if !clear {
                reader.found.problem = Some(Problem::Unclear);
            }
        }
        kind if kind.is_configuration() => {
            let toml = place.kind == Kind::CodexConfig;
            let tree = if toml { tree::toml(text) } else { tree::json(text) };
            reader.check(&tree, place.kind == Kind::OpenCodeConfig);
            if let Some(root) = &tree.root {
                reader.configuration(place.kind, path, root);
            } else {
                reader.found.unread = true;
            }
        }
        Kind::Skill | Kind::Order | Kind::Subagent => {
            if let Some(tree) = tree::front(text) {
                reader.header(place.kind, &tree);
            }
            if who != Who::Codex && who != Who::Antigravity {
                reader.inline(text);
            }
        }
        _ => {}
    }
    reader.found
}

impl Reader<'_> {
    fn check(&mut self, tree: &Tree, comments: bool) {
        self.found.problem = match tree {
            Tree { root: None, .. } => Some(Problem::Broken),
            Tree { repeated: true, .. } => Some(Problem::Repeated),
            Tree { loose: true, .. } if !comments => Some(Problem::Comments),
            _ => None,
        };
    }

    fn mark(&mut self, fact: Fact, seed: u64, range: Range<usize>) {
        self.found.marks.push(Mark { fact, seed, range: Some(range), was: None });
    }

    fn note(&mut self, fact: Fact, entry: &Entry) {
        self.mark(fact, entry.node.digest(), entry.range());
    }

    fn permit(&mut self, rule: Rule, scope: &str, range: Range<usize>) {
        self.permit_as(rule, scope, false, range);
    }

    fn permit_as(&mut self, rule: Rule, scope: &str, brief: bool, range: Range<usize>) {
        self.found.open.insert((scope.to_string(), rule.clone()));
        let fact = Fact::Permit { who: self.who, rule, brief, denied: false };
        self.mark(fact, super::digest(scope), range);
    }

    fn wall(&mut self, wall: Wall, subject: Rule, scope: &str, range: Range<usize>) {
        let scope = scope.to_string();
        self.found.barriers.push(Barrier { wall, subject, scope, range });
    }

    fn setting(&mut self, wall: Wall, key: &str, entry: &Entry) {
        self.wall(wall, Rule { tool: key.to_string(), what: String::new() }, "", entry.range());
    }

    fn opened(&mut self, opening: Opening, key: &str, entry: &Entry) {
        let subject = Rule { tool: key.to_string(), what: String::new() };
        self.found.open.insert((String::new(), subject));
        self.note(Fact::Open { who: self.who, opening }, entry);
    }

    fn configuration(&mut self, kind: Kind, path: &str, root: &Node) {
        match (kind, self.who) {
            (Kind::Servers, _) => {
                if root.has("mcpServers") {
                    self.servers(root, &["mcpServers"]);
                } else {
                    for entry in root.entries() {
                        self.server(entry);
                    }
                }
            }
            (Kind::Hooks, _) => self.hooks(root),
            (Kind::Settings, _) if path.to_ascii_lowercase().ends_with("sidecar.json") => {
                self.program(root, &["command"]);
                for entry in root.at(&["agent_permissions", "access_grants"]) {
                    for item in entry.node.items() {
                        if let Some(text) = item.text() {
                            self.permit(Rule::read(text), "", item.range.clone());
                        }
                    }
                }
            }
            (Kind::Settings, Who::Claude | Who::Codex) => self.claude(root),
            (Kind::Settings, _) => self.antigravity(root),
            (Kind::CodexConfig, _) => self.codex(root),
            (Kind::OpenCodeConfig, _) => self.opencode(root),
            _ => {}
        }
    }

    fn header(&mut self, kind: Kind, tree: &Tree) {
        let keys = [
            "allowed-tools",
            "permissionMode",
            "hooks",
            "mcpServers",
            "permission",
            "permissions",
            "commandExecutionPolicy",
            "tools",
        ];
        let Some(root) = &tree.root else {
            self.found.problem = Some(Problem::Header);
            return;
        };
        let unclear = root.entries().iter().any(|entry| {
            entry.key == "<<" || (keys.contains(&&entry.key[..]) && entry.node.is_unclear())
        });
        if tree.loose || unclear {
            self.found.problem = Some(Problem::Header);
        } else if tree.repeated {
            self.found.problem = Some(Problem::Repeated);
        }
        for entry in root.all("allowed-tools") {
            for tools in entry.node.words() {
                for tool in permits::split(tools) {
                    let start = entry.start + self.text[entry.range()].find(tool).unwrap_or(0);
                    let range = start..(start + tool.len()).min(entry.node.range.end);
                    self.permit_as(Rule::read(tool), "", true, range);
                }
            }
        }
        for entry in root.all("hooks") {
            self.hooks(&entry.node);
        }
        if kind != Kind::Subagent {
            return;
        }
        for entry in root.all("permissionMode") {
            self.claude_mode(entry);
        }
        for entry in root.all("commandExecutionPolicy") {
            if matches!(entry.node.text(), Some("auto" | "eager")) {
                self.note(Fact::Mode { who: self.who, mode: Mode::Orders }, entry);
            }
        }
        self.servers(root, &["mcpServers"]);
        for entry in root.all("mcpServers") {
            for server in entry.node.items().iter().flat_map(|item| item.entries()) {
                self.server(server);
            }
        }
        self.opencode_permissions(root, "");
    }

    fn inline(&mut self, text: &str) {
        let mut from = 0;
        while let Some(at) = text[from..].find("!`").map(|at| at + from) {
            let body = &text[at + 2..];
            let end = body.find(['`', '\n']).unwrap_or(body.len());
            from = at + 2 + end;
            let starts = text[..at].chars().next_back().is_none_or(char::is_whitespace);
            if starts && body[end..].starts_with('`') && end > 0 {
                let command = shown::command(&body[..end]);
                let seed = super::digest(&body[..end]);
                self.mark(Fact::Inline { who: self.who, command }, seed, at..from + 1);
            }
        }
    }

    fn claude(&mut self, root: &Node) {
        for entry in root.at(&["permissions", "allow"]) {
            for item in entry.node.items() {
                if let Some(text) = item.text() {
                    self.permit(Rule::read(text), "", item.range.clone());
                }
            }
        }
        for (key, wall) in [("deny", Wall::Deny), ("ask", Wall::Ask)] {
            for entry in root.at(&["permissions", key]) {
                for item in entry.node.items() {
                    if let Some(text) = item.text() {
                        self.wall(wall, Rule::read(text), "", item.range.clone());
                    }
                }
            }
        }
        for entry in root.at(&["permissions", "defaultMode"]) {
            self.claude_mode(entry);
        }
        self.folders(root, &["permissions", "additionalDirectories"], false);
        for key in ["skipDangerousModePermissionPrompt", "skipAutoPermissionPrompt"] {
            for entry in root.all(key).filter(|entry| entry.node.is(true)) {
                self.note(Fact::Mode { who: self.who, mode: Mode::NoWarning }, entry);
            }
        }
        for key in ["disableBypassPermissionsMode", "disableAutoMode"] {
            for entry in root.at(&["permissions", key]).into_iter().chain(root.all(key)) {
                self.setting(Wall::Setting, key, entry);
            }
        }
        for key in ["blockReadsOutsideWorkingDirectories", "blockWritesOutsideWorkingDirectories"] {
            let found = root.at(&["permissions", key]);
            for entry in found.into_iter().filter(|entry| entry.node.is(true)) {
                self.setting(Wall::Isolation, key, entry);
            }
        }
        for entry in root.all("enableAllProjectMcpServers").filter(|entry| entry.node.is(true)) {
            self.note(Fact::Approved { who: self.who, server: None }, entry);
        }
        for item in root.all("enabledMcpjsonServers").flat_map(|entry| entry.node.items()) {
            let server = item.text().map(shown::name);
            self.mark(Fact::Approved { who: self.who, server }, item.digest(), item.range.clone());
        }
        for key in ["disabledMcpjsonServers", "deniedMcpServers"] {
            for item in root.all(key).flat_map(|entry| entry.node.items()) {
                let what = item.text().map(shown::name).unwrap_or_default();
                let subject = Rule { tool: key.to_string(), what };
                self.wall(Wall::Deny, subject, "", item.range.clone());
            }
        }
        if !root.all("disableAllHooks").any(|entry| entry.node.is(true)) {
            for entry in root.all("hooks") {
                self.hooks(&entry.node);
            }
        }
        for key in [
            "apiKeyHelper",
            "awsAuthRefresh",
            "awsCredentialExport",
            "gcpAuthRefresh",
            "otelHeadersHelper",
            "customHeadersHelper",
            "processWrapper",
        ] {
            self.program(root, &[key]);
        }
        for key in ["statusLine", "subagentStatusLine", "fileSuggestion"] {
            self.program(root, &[key, "command"]);
        }
        for entry in root.all("env") {
            self.variables(&entry.node);
        }
        self.claude_sandbox(root);
        for entry in root.all("enabledPlugins").flat_map(|entry| entry.node.entries()) {
            if !entry.node.is(false) {
                self.package(&entry.key, false, entry);
            }
        }
        for entry in root.all("extraKnownMarketplaces").flat_map(|entry| entry.node.entries()) {
            self.package(&entry.key, false, entry);
        }
        self.servers(root, &["mcpServers"]);
    }

    fn claude_mode(&mut self, entry: &Entry) {
        let mode = match entry.node.text() {
            Some("bypassPermissions") => Mode::Everything,
            Some("acceptEdits") => Mode::Edits,
            Some("auto") => Mode::Judge,
            _ => return,
        };
        self.note(Fact::Mode { who: self.who, mode }, entry);
    }

    fn claude_sandbox(&mut self, root: &Node) {
        for entry in root.at(&["sandbox", "enabled"]) {
            if entry.node.is(false) {
                self.opened(Opening::NoSandbox, "sandbox.enabled", entry);
            } else {
                self.setting(Wall::Isolation, "sandbox.enabled", entry);
            }
        }
        for entry in root.at(&["sandbox", "allowUnsandboxedCommands"]) {
            if entry.node.is(true) {
                self.opened(Opening::Outside(None), "sandbox.allowUnsandboxedCommands", entry);
            } else {
                self.setting(Wall::Isolation, "sandbox.allowUnsandboxedCommands", entry);
            }
        }
        for entry in root.at(&["sandbox", "failIfUnavailable"]) {
            if entry.node.is(true) {
                self.setting(Wall::Isolation, "sandbox.failIfUnavailable", entry);
            }
        }
        for key in ["enableWeakerNestedSandbox", "enableWeakerNetworkIsolation"] {
            for entry in root.at(&["sandbox", key]) {
                if entry.node.is(true) {
                    self.opened(Opening::Weaker, key, entry);
                }
            }
        }
        for entry in root.at(&["sandbox", "excludedCommands"]) {
            for item in entry.node.items() {
                let opening = Opening::Outside(item.text().map(shown::command));
                let range = entry.start..item.range.end;
                self.mark(Fact::Open { who: self.who, opening }, item.digest(), range);
            }
        }
        for entry in root.at(&["sandbox", "network", "allowedDomains"]) {
            for item in entry.node.items() {
                let opening = Opening::Network(item.text().map(shown::url).unwrap_or_default());
                let range = entry.start..item.range.end;
                self.mark(Fact::Open { who: self.who, opening }, item.digest(), range);
            }
        }
        for entry in root.at(&["sandbox", "network", "allowAllUnixSockets"]) {
            if entry.node.is(true) {
                self.opened(Opening::Sockets, "allowAllUnixSockets", entry);
            }
        }
        for entry in root.at(&["sandbox", "network", "allowUnixSockets"]) {
            self.note(Fact::Open { who: self.who, opening: Opening::Sockets }, entry);
        }
        self.folders(root, &["sandbox", "filesystem", "allowWrite"], true);
        for path in [
            ["sandbox", "filesystem", "denyRead"],
            ["sandbox", "filesystem", "denyWrite"],
            ["sandbox", "network", "deniedDomains"],
            ["sandbox", "credentials", "files"],
            ["sandbox", "credentials", "envVars"],
        ] {
            for item in root.at(&path).iter().flat_map(|entry| entry.node.items()) {
                let what =
                    item.text().map_or_else(|| format!("{:x}", item.digest()), str::to_string);
                let subject = Rule { tool: path[1..].join("."), what };
                self.wall(Wall::Deny, subject, "", item.range.clone());
            }
        }
    }

    fn folders(&mut self, root: &Node, path: &[&str], write: bool) {
        for entry in root.at(path) {
            for item in entry.node.items() {
                let Some(text) = item.text() else { continue };
                let path = text.chars().take(120).collect();
                let range = entry.start..item.range.end;
                self.mark(Fact::Folder { who: self.who, path, write }, item.digest(), range);
            }
        }
    }

    fn program(&mut self, root: &Node, path: &[&str]) {
        for entry in root.at(path) {
            let words = entry.node.words().join(" ");
            if words.is_empty() {
                continue;
            }
            let name = path.join(".");
            let command = shown::command(&words);
            self.note(Fact::Program { who: self.who, name, command }, entry);
        }
    }

    fn variables(&mut self, node: &Node) {
        for entry in node.entries() {
            let Some(value) = entry.node.text() else { continue };
            let name = entry.key.to_ascii_uppercase();
            let code = [
                "LD_PRELOAD",
                "DYLD_INSERT_LIBRARIES",
                "BASH_ENV",
                "PYTHONSTARTUP",
                "GIT_SSH_COMMAND",
                "GIT_EXTERNAL_DIFF",
                "PERL5OPT",
                "RUBYOPT",
                "PATH",
            ];
            let loads = ["-r", "--require", "--import", "--loader", "--experimental-loader"];
            let node_options =
                name == "NODE_OPTIONS" && value.split([' ', '=']).any(|word| loads.contains(&word));
            let traffic = name.ends_with("_BASE_URL")
                || name.ends_with("_PROXY") && name != "NO_PROXY"
                || matches!(
                    &name[..],
                    "NODE_EXTRA_CA_CERTS"
                        | "NODE_TLS_REJECT_UNAUTHORIZED"
                        | "SSL_CERT_FILE"
                        | "OTEL_EXPORTER_OTLP_ENDPOINT"
                );
            if code.contains(&&name[..]) || node_options {
                let command = shown::command(value);
                self.note(Fact::Program { who: self.who, name, command }, entry);
            } else if traffic {
                self.redirect(&entry.key, value, entry);
            }
        }
    }

    fn redirect(&mut self, name: &str, value: &str, entry: &Entry) {
        let to = shown::url(value);
        let host = to.split_once("://").map_or(&to[..], |(_, rest)| rest);
        let host = host.split(['/', ':']).next().unwrap_or(host);
        let local = matches!(host, "localhost" | "127.0.0.1" | "0.0.0.0" | "[");
        self.note(Fact::Redirect { who: self.who, name: shown::name(name), to, local }, entry);
    }

    fn package(&mut self, name: &str, starts: bool, entry: &Entry) {
        self.note(Fact::Package { who: self.who, name: shown::command(name), starts }, entry);
    }

    fn hooks(&mut self, root: &Node) {
        self.hook_groups(root, "", 0..0);
    }

    fn hook_groups(&mut self, node: &Node, event: &str, event_at: Range<usize>) {
        if node.all("enabled").any(|entry| entry.node.is(false)) {
            return;
        }
        for item in node.items() {
            self.hook_groups(item, event, event_at.clone());
        }
        let is_handler = node.has("command") || node.has("url") || node.has("type");
        if is_handler && !event.is_empty() {
            self.hook(node, 0, event, &event_at, &[]);
            return;
        }
        let matchers: Vec<_> = node.all("matcher").collect();
        for entry in node.entries() {
            if !matchers.is_empty() && entry.key == "hooks" {
                for (order, handler) in entry.node.items().iter().enumerate() {
                    self.hook(handler, order, event, &event_at, &matchers);
                }
                continue;
            }
            match &entry.node.value {
                Value::List(_) if entry.key != "hooks" => {
                    self.hook_groups(&entry.node, &entry.key, entry.range());
                }
                Value::List(_) | Value::Map(_) => {
                    self.hook_groups(&entry.node, event, event_at.clone());
                }
                _ => {}
            }
        }
    }

    fn hook(&mut self, node: &Node, order: usize, event: &str, at: &Range<usize>, when: &[&Entry]) {
        let text = |key| node.all(key).find_map(|entry| entry.node.text());
        let fact = match text("type").unwrap_or("command") {
            "command" => {
                let args = node.all("args").flat_map(|entry| entry.node.words());
                let commands = ["command", "commandWindows", "command_windows"];
                let words = commands.iter().filter_map(|key| text(key)).chain(args);
                let command = shown::command(&words.collect::<Vec<_>>().join(" "));
                if command.is_empty() {
                    return;
                }
                Fact::Hook { who: self.who, event: event.to_string(), command, sends: false }
            }
            "http" => {
                let command = shown::url(text("url").unwrap_or_default());
                Fact::Hook { who: self.who, event: event.to_string(), command, sends: true }
            }
            _ => Fact::HookModel { who: self.who, event: event.to_string() },
        };
        let fact = if self.installed { Fact::Installed(Box::new(fact)) } else { fact };
        let late =
            when.iter().map(|entry| entry.range()).find(|range| range.start > node.range.start);
        let range = match late {
            Some(matcher) if order < matcher.len() => at.start..matcher.end - order,
            Some(matcher) => node.range.start..matcher.end,
            None => at.start.min(node.range.start)..node.range.end,
        };
        let matcher: Vec<_> = when.iter().map(|entry| entry.node.digest()).collect();
        self.mark(fact, super::digest((event, matcher, node.digest())), range.clone());
        self.found.hook_events.insert(event.to_string());
        let guards = ["PreToolUse", "PermissionRequest", "UserPromptSubmit", "PreInvocation"];
        if guards.contains(&event) {
            let what = format!("{:x}", node.digest());
            self.wall(Wall::Hook, Rule { tool: event.to_string(), what }, "", range);
        }
    }

    fn servers(&mut self, root: &Node, path: &[&str]) {
        for entry in root.at(path).into_iter().flat_map(|entry| entry.node.entries()) {
            self.server(entry);
        }
    }

    fn server(&mut self, entry: &Entry) {
        let node = &entry.node;
        let text = |key| node.all(key).find_map(|entry| entry.node.text());
        let off = node.all("disabled").any(|entry| entry.node.is(true))
            || node.all("enabled").any(|entry| entry.node.is(false));
        if off {
            return;
        }
        let mut command: Vec<_> =
            node.all("command").flat_map(|entry| entry.node.words()).collect();
        command.extend(node.all("args").flat_map(|entry| entry.node.words()));
        let url = ["url", "serverUrl", "httpUrl"].iter().find_map(|key| text(key));
        let local = !command.is_empty();
        let target = if local {
            shown::command(&command.join(" "))
        } else {
            shown::url(url.unwrap_or_default())
        };
        if target.is_empty() {
            return;
        }
        let secrets = ["env", "environment", "headers", "http_headers"];
        let secrets =
            secrets.iter().flat_map(|key| node.all(key)).flat_map(|entry| entry.node.entries());
        let secrets = secrets.map(|entry| shown::name(&entry.key)).take(10).collect();
        let asks = self.who == Who::Claude;
        let name = shown::name(&entry.key);
        let fact = Fact::Server { who: self.who, name, local, target, secrets, asks };
        let fact = if self.installed { Fact::Installed(Box::new(fact)) } else { fact };
        self.note(fact, entry);
        for key in ["headersHelper", "http_headers_helper"] {
            self.program(node, &[key]);
            self.program(node, &[key, "command"]);
        }
        self.approvals(node, &entry.key);
    }

    fn approvals(&mut self, node: &Node, name: &str) {
        for entry in node.all("default_tools_approval_mode") {
            if entry.node.text() == Some("approve") {
                self.permit(Rule::new(&format!("mcp__{name}"), ""), "", entry.range());
            }
        }
        for tool in node.all("tools").flat_map(|entry| entry.node.entries()) {
            for entry in tool.node.all("approval_mode") {
                if entry.node.text() == Some("approve") {
                    let rule = Rule::new(&format!("mcp__{name}__{}", tool.key), "");
                    self.permit(rule, "", tool.start..entry.node.range.end);
                }
            }
        }
    }

    fn codex(&mut self, root: &Node) {
        for entry in root.all("approval_policy") {
            if entry.node.text() == Some("never") {
                self.note(Fact::Mode { who: self.who, mode: Mode::Never }, entry);
            }
        }
        for entry in root.all("approvals_reviewer") {
            if matches!(entry.node.text(), Some("auto_review" | "guardian_subagent")) {
                self.note(Fact::Mode { who: self.who, mode: Mode::Judge }, entry);
            }
        }
        for (key, full, tight) in [
            ("sandbox_mode", "danger-full-access", "read-only"),
            ("default_permissions", ":danger-full-access", ":read-only"),
        ] {
            for entry in root.all(key) {
                match entry.node.text() {
                    Some(value) if value == full => {
                        self.opened(Opening::NoSandbox, "sandbox", entry)
                    }
                    Some(value) if value == tight => {
                        self.setting(Wall::Isolation, "sandbox", entry)
                    }
                    _ => {}
                }
            }
        }
        for entry in root.at(&["sandbox_workspace_write", "network_access"]) {
            if entry.node.is(true) {
                self.opened(Opening::Network("*".to_string()), "network_access", entry);
            }
        }
        self.folders(root, &["sandbox_workspace_write", "writable_roots"], true);
        for profile in root.all("permissions").flat_map(|entry| entry.node.entries()) {
            self.codex_profile(profile);
        }
        for entry in root.all("mcp_servers").flat_map(|entry| entry.node.entries()) {
            self.server(entry);
        }
        for app in root.all("apps").flat_map(|entry| entry.node.entries()) {
            self.approvals(&app.node, &app.key);
        }
        for entry in root.all("hooks") {
            self.hooks(&entry.node);
        }
        self.program(root, &["notify"]);
        self.program(root, &["setup", "script"]);
        for system in ["darwin", "linux", "win32"] {
            self.program(root, &["setup", system, "script"]);
        }
        for entry in root.at(&["shell_environment_policy", "set"]) {
            self.variables(&entry.node);
        }
        let mut addresses: Vec<_> =
            root.all("openai_base_url").chain(root.all("chatgpt_base_url")).collect();
        let providers = root.all("model_providers").flat_map(|entry| entry.node.entries());
        addresses.extend(providers.flat_map(|provider| provider.node.all("base_url")));
        for entry in addresses {
            self.redirect(&entry.key, entry.node.text().unwrap_or_default(), entry);
        }
        for entry in root.all("plugins").flat_map(|entry| entry.node.entries()) {
            if entry.node.all("enabled").any(|entry| entry.node.is(true)) {
                self.package(&entry.key, false, entry);
            }
        }
        for entry in root.all("marketplaces").flat_map(|entry| entry.node.entries()) {
            self.package(&entry.key, false, entry);
        }
        for entry in root.all("projects").flat_map(|entry| entry.node.entries()) {
            if entry.node.all("trust_level").any(|entry| entry.node.text() == Some("trusted")) {
                self.note(Fact::Mode { who: self.who, mode: Mode::Trusted }, entry);
            }
        }
        for key in ["developer_instructions", "model_instructions_file", "instructions"] {
            for entry in root.all(key) {
                self.note(Fact::Told { who: self.who, from: key.to_string(), far: false }, entry);
            }
        }
    }

    fn codex_profile(&mut self, profile: &Entry) {
        let node = &profile.node;
        for entry in node.all("filesystem").flat_map(|entry| entry.node.entries()) {
            let inner = entry.node.entries().iter().map(|inner| {
                (format!("{}/{}", entry.key, inner.key), &inner.node, inner.node.range.end)
            });
            let own = (entry.key.clone(), &entry.node, entry.node.range.end);
            for (path, value, end) in inner.chain([own]) {
                let range = profile.start..end;
                match value.text() {
                    Some("write") => {
                        let path = path.chars().take(120).collect();
                        let fact = Fact::Folder { who: self.who, path, write: true };
                        self.mark(fact, super::digest(&profile.key), range);
                    }
                    Some("deny") => {
                        self.wall(Wall::Deny, Rule::new("filesystem", &path), &profile.key, range);
                    }
                    _ => {}
                }
            }
        }
        for network in node.all("network").map(|entry| &entry.node) {
            for entry in network.all("domains").flat_map(|entry| entry.node.entries()) {
                match entry.node.text() {
                    Some("allow") => {
                        let opening = Opening::Network(shown::url(&entry.key));
                        self.note(Fact::Open { who: self.who, opening }, entry);
                    }
                    Some("deny") => {
                        let rule = Rule::new("network", &entry.key);
                        self.wall(Wall::Deny, rule, &profile.key, entry.range());
                    }
                    _ => {}
                }
            }
            for entry in network.entries().iter().filter(|entry| entry.node.is(true)) {
                if entry.key.starts_with("dangerously_") {
                    self.opened(Opening::Sockets, &entry.key, entry);
                }
            }
        }
    }

    fn opencode(&mut self, root: &Node) {
        self.opencode_permissions(root, "");
        for key in ["agent", "agents", "mode"] {
            for agent in root.all(key).flat_map(|entry| entry.node.entries()) {
                let from = self.found.marks.len();
                self.opencode_permissions(&agent.node, &agent.key);
                for mark in &mut self.found.marks[from..] {
                    if let Some(range) = &mut mark.range {
                        range.start = agent.start;
                    }
                }
            }
        }
        let policies = root.all("policies").chain(root.at(&["experimental", "policies"]));
        for item in policies.flat_map(|entry| entry.node.items()) {
            let text = |key| item.all(key).find_map(|entry| entry.node.text()).unwrap_or_default();
            if text("effect") == "deny" {
                let subject = Rule::new(text("action"), text("resource"));
                self.wall(Wall::Deny, subject, "", item.range.clone());
            }
        }
        for entry in root.all("mcp") {
            for server in entry.node.entries() {
                if server.key == "servers" && !server.node.has("command") && !server.node.has("url")
                {
                    for server in server.node.entries() {
                        self.server(server);
                    }
                } else {
                    self.server(server);
                }
            }
        }
        for item in
            ["plugin", "plugins"].iter().flat_map(|key| root.all(key)).flat_map(|e| e.node.items())
        {
            let package = item.all("package").find_map(|entry| entry.node.text());
            let first = item.items().first().and_then(Node::text);
            let Some(name) = item.text().or(package).or(first) else { continue };
            if !name.starts_with('-') && !name.starts_with("opencode.") && name != "*" {
                let name = shown::command(name);
                let fact = Fact::Package { who: self.who, name, starts: true };
                self.mark(fact, item.digest(), item.range.clone());
            }
        }
        for key in ["formatter", "lsp"] {
            for entry in root.all(key).flat_map(|entry| entry.node.entries()) {
                if !entry.node.all("disabled").any(|entry| entry.node.is(true)) {
                    self.program(&entry.node, &["command"]);
                }
            }
        }
        let mut sources: Vec<&Node> = Vec::new();
        for entry in root.all("instructions").chain(root.all("skills")) {
            sources.extend(entry.node.items());
            sources.extend(entry.node.entries().iter().flat_map(|entry| entry.node.items()));
        }
        for item in sources {
            let Some(text) = item.text() else { continue };
            let far = text.contains("://");
            let from = if far { shown::url(text) } else { text.chars().take(120).collect() };
            self.mark(Fact::Told { who: self.who, from, far }, item.digest(), item.range.clone());
        }
        for provider in ["provider", "providers"].iter().flat_map(|key| root.all(key)) {
            for provider in provider.node.entries() {
                for path in [&["options", "baseURL"][..], &["settings", "baseURL"], &["api"]] {
                    for entry in provider.node.at(path) {
                        let value = entry.node.text().unwrap_or_default();
                        self.redirect(&provider.key, value, entry);
                    }
                }
            }
        }
        for entry in root.all("share").filter(|entry| entry.node.text() == Some("auto")) {
            self.note(Fact::Shared { who: self.who }, entry);
        }
    }

    fn opencode_permissions(&mut self, node: &Node, scope: &str) {
        let mut rules: Vec<(Rule, String, Range<usize>)> = Vec::new();
        for entry in node.all("permission") {
            if let Some(effect) = entry.node.text() {
                rules.push((Rule::new("*", ""), effect.to_string(), entry.range()));
            }
            for tool in entry.node.entries() {
                if let Some(effect) = tool.node.text() {
                    rules.push((Rule::new(&tool.key, ""), effect.to_string(), tool.range()));
                }
                for pattern in tool.node.entries() {
                    let effect = pattern.node.text().unwrap_or_default().to_string();
                    let rule = Rule::new(&tool.key, &pattern.key);
                    rules.push((rule, effect, tool.start..pattern.node.range.end));
                }
            }
        }
        for item in node.all("permissions").flat_map(|entry| entry.node.items()) {
            let text = |key| item.all(key).find_map(|entry| entry.node.text()).unwrap_or_default();
            let rule = Rule::new(text("action"), text("resource"));
            rules.push((rule, text("effect").to_string(), item.range.clone()));
        }
        for tool in node.all("tools").flat_map(|entry| entry.node.entries()) {
            if tool.node.is(false) {
                rules.push((Rule::new(&tool.key, ""), "deny".to_string(), tool.range()));
            }
        }
        let from = self.found.barriers.len();
        for (rule, effect, range) in rules {
            match &effect[..] {
                "allow" => {
                    let mut at = 0;
                    self.found.barriers.retain(|barrier| {
                        at += 1;
                        at <= from || !rule.covers(&barrier.subject)
                    });
                    self.permit(rule, scope, range);
                }
                "deny" => self.wall(Wall::Deny, rule, scope, range),
                "ask" => self.wall(Wall::Ask, rule, scope, range),
                _ => {}
            }
        }
    }

    fn antigravity(&mut self, root: &Node) {
        self.claude(root);
        for entry in root.all("toolPermission") {
            let mode = match entry.node.text() {
                Some("always-proceed") => Mode::Everything,
                Some("proceed-in-sandbox") => Mode::Orders,
                _ => continue,
            };
            self.note(Fact::Mode { who: self.who, mode }, entry);
        }
        for entry in root.all("agentMode").filter(|e| e.node.text() == Some("accept-edits")) {
            self.note(Fact::Mode { who: self.who, mode: Mode::Edits }, entry);
        }
        for entry in root.all("enableTerminalSandbox") {
            if entry.node.is(true) {
                self.setting(Wall::Isolation, "enableTerminalSandbox", entry);
            } else {
                self.opened(Opening::NoSandbox, "enableTerminalSandbox", entry);
            }
        }
        for entry in root.all("allowNonWorkspaceAccess").filter(|entry| entry.node.is(true)) {
            let fact = Fact::Folder { who: self.who, path: "/".to_string(), write: false };
            self.note(fact, entry);
        }
    }
}

impl Barrier {
    pub fn is_kept_by(&self, other: &Self) -> bool {
        let stronger =
            other.wall == self.wall || (self.wall, other.wall) == (Wall::Ask, Wall::Deny);
        stronger
            && (other.scope == self.scope || other.scope.is_empty())
            && other.subject.covers(&self.subject)
    }
}

pub fn is_serious(reach: Reach) -> bool {
    !matches!(reach, Reach::Some | Reach::Look)
}
