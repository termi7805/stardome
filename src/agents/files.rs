#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Who {
    Claude,
    Codex,
    OpenCode,
    Antigravity,
    Several,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Guide,
    Skill,
    Subagent,
    Order,
    Script,
    HookScript,
    Plugin,
    Settings,
    Servers,
    Hooks,
    CodexConfig,
    CodexRules,
    OpenCodeConfig,
    Folder,
    Subfolder,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Place {
    pub who: Who,
    pub kind: Kind,
    pub base: String,
    pub installed: bool,
}

impl Kind {
    pub fn is_configuration(self) -> bool {
        matches!(
            self,
            Self::Settings
                | Self::Servers
                | Self::Hooks
                | Self::CodexConfig
                | Self::CodexRules
                | Self::OpenCodeConfig
        )
    }

    pub fn is_instructions(self) -> bool {
        matches!(self, Self::Guide | Self::Skill | Self::Subagent | Self::Order)
    }
}

fn owner(part: &str) -> Option<Who> {
    Some(match part {
        ".claude" => Who::Claude,
        ".codex" => Who::Codex,
        ".opencode" => Who::OpenCode,
        ".agents" => Who::Several,
        ".agent" | "_agents" | "_agent" | ".gemini" => Who::Antigravity,
        _ => return None,
    })
}

pub fn is_folder(path: &str) -> bool {
    let path = path.to_ascii_lowercase();
    let name = path.rsplit('/').next().unwrap_or_default();
    let mut parts = path.split('/');
    !parts.clone().any(|part| part == "node_modules")
        && (parts.any(|part| owner(part).is_some())
            || matches!(name, ".claude-plugin" | ".codex-plugin" | "hooks"))
}

pub fn place(path: &str) -> Option<Place> {
    let path = path.to_ascii_lowercase();
    let parts: Vec<_> = path.split('/').collect();
    let (name, folders) = parts.split_last()?;
    let found = folders.iter().rposition(|part| owner(part).is_some());
    let base = folders[..found.unwrap_or(folders.len())].join("/");
    let tell = |who, kind| Some(Place { who, kind, base: base.clone(), installed: false });
    if let Some(who) = owner(name) {
        return tell(who, Kind::Folder);
    }
    match *name {
        "claude.md" | "claude.local.md" => return tell(Who::Claude, Kind::Guide),
        "agents.md" => return tell(Who::Several, Kind::Guide),
        "agents.override.md" => return tell(Who::Codex, Kind::Guide),
        "gemini.md" => return tell(Who::Antigravity, Kind::Guide),
        ".mcp.json" => return tell(Who::Claude, Kind::Servers),
        "mcp_config.json" => return tell(Who::Antigravity, Kind::Servers),
        "opencode.json" | "opencode.jsonc" => return tell(Who::OpenCode, Kind::OpenCodeConfig),
        _ => {}
    }
    let plugin = match folders.last() {
        Some(&".claude-plugin") if *name == "plugin.json" => Some((Who::Claude, Kind::Settings)),
        Some(&".codex-plugin") if *name == "plugin.json" => Some((Who::Codex, Kind::Settings)),
        Some(&"hooks") if *name == "hooks.json" => Some((Who::Claude, Kind::Hooks)),
        _ => None,
    };
    if let Some((who, kind)) = plugin {
        return Some(Place { who, kind, base, installed: true });
    }
    let found = found?;
    let who = owner(folders[found])?;
    let inside = &folders[found + 1..];
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    let Some(folder) = inside.first() else {
        return match (who, *name) {
            (Who::Claude, "settings.json" | "settings.local.json") => tell(who, Kind::Settings),
            (Who::Codex, _) if ending == "toml" => tell(who, Kind::CodexConfig),
            (Who::Codex, "hooks.json") => tell(who, Kind::Hooks),
            (Who::Several | Who::Antigravity, "hooks.json") => tell(Who::Antigravity, Kind::Hooks),
            (
                Who::Several | Who::Antigravity,
                "skills.json" | "rules.json" | "agents.json" | "plugins.json" | "workflows.json",
            ) => tell(Who::Antigravity, Kind::Guide),
            (_, "skills" | "skill" | "agents" | "commands" | "hooks" | "rules" | "plugins") => {
                tell(who, Kind::Subfolder)
            }
            _ => None,
        };
    };
    let words = matches!(ending, "md" | "mdc" | "txt");
    let picture = matches!(
        ending,
        "png" | "jpg" | "jpeg" | "gif" | "svg" | "webp" | "ico" | "pdf" | "ttf" | "woff" | "woff2"
    );
    let data = matches!(ending, "json" | "yaml" | "yml" | "toml" | "csv" | "xml" | "html" | "css");
    match *folder {
        _ if inside.contains(&"node_modules") => None,
        "worktrees" => None,
        "hooks" => tell(who, if words { Kind::Guide } else { Kind::HookScript }),
        "skills" | "skill" if picture => None,
        "skills" | "skill" if words || data => tell(who, Kind::Skill),
        "skills" | "skill" => tell(who, Kind::Script),
        "agents" | "agent" | "modes" | "mode" if words => tell(who, Kind::Subagent),
        "agents" if who == Who::Codex && ending == "toml" => tell(who, Kind::CodexConfig),
        "commands" | "command" | "prompts" | "workflows" if words => tell(who, Kind::Order),
        "rules" if who == Who::Codex && ending == "rules" => tell(who, Kind::CodexRules),
        "rules" | "output-styles" if words => tell(who, Kind::Guide),
        "environments" if who == Who::Codex && ending == "toml" => tell(who, Kind::CodexConfig),
        "plugins" | "plugin" | "tools" | "tool"
            if who == Who::OpenCode
                && matches!(
                    ending,
                    "ts" | "js" | "mts" | "mjs" | "cts" | "cjs" | "tsx" | "jsx"
                ) =>
        {
            tell(who, Kind::Plugin)
        }
        "plugins" if *name == "hooks.json" => tell(Who::Antigravity, Kind::Hooks),
        "config" if *name == "hooks.json" => tell(who, Kind::Hooks),
        folder if folder.starts_with("antigravity") && *name == "settings.json" => {
            tell(who, Kind::Settings)
        }
        _ if *name == "sidecar.json" => tell(who, Kind::Settings),
        _ => None,
    }
}

pub fn is_code(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    matches!(
        ending,
        "rs" | "ts"
            | "mts"
            | "cts"
            | "tsx"
            | "js"
            | "mjs"
            | "cjs"
            | "jsx"
            | "py"
            | "pyi"
            | "go"
            | "java"
            | "kt"
            | "kts"
            | "scala"
            | "groovy"
            | "gradle"
            | "c"
            | "h"
            | "cc"
            | "cpp"
            | "cxx"
            | "hpp"
            | "m"
            | "mm"
            | "cs"
            | "fs"
            | "vb"
            | "rb"
            | "php"
            | "swift"
            | "dart"
            | "lua"
            | "pl"
            | "pm"
            | "r"
            | "jl"
            | "ex"
            | "exs"
            | "erl"
            | "hs"
            | "ml"
            | "clj"
            | "zig"
            | "nim"
            | "sol"
            | "vue"
            | "svelte"
            | "astro"
            | "sh"
            | "bash"
            | "zsh"
            | "fish"
            | "ps1"
            | "bat"
            | "cmd"
            | "sql"
            | "tf"
            | "mk"
            | "cmake"
            | "nix"
    ) || matches!(&name[..], "makefile" | "dockerfile" | "justfile" | "jenkinsfile")
}

pub fn is_readable(path: &str) -> bool {
    let name = path.rsplit('/').next().unwrap_or(path).to_ascii_lowercase();
    let ending = name.rsplit_once('.').map_or("", |(_, ending)| ending);
    is_code(path)
        || matches!(
            ending,
            "md" | "mdx"
                | "mdc"
                | "txt"
                | "rst"
                | "adoc"
                | "json"
                | "jsonc"
                | "json5"
                | "yaml"
                | "yml"
                | "toml"
                | "ini"
                | "cfg"
                | "conf"
                | "env"
                | "csv"
                | "tsv"
                | "xml"
                | "html"
                | "htm"
                | "css"
                | "scss"
                | "svg"
                | "tex"
                | "po"
                | "properties"
                | "lock"
        )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_files_of_each_agent_are_known() {
        use Kind::*;
        let cases = [
            ("CLAUDE.md", Who::Claude, Guide, ""),
            ("a/b/Claude.MD", Who::Claude, Guide, "a/b"),
            ("a/.claude/Settings.json", Who::Claude, Settings, "a"),
            (".claude/settings.local.json", Who::Claude, Settings, ""),
            (".claude/skills/x/SKILL.md", Who::Claude, Skill, ""),
            (".claude/skills/x/run.py", Who::Claude, Script, ""),
            (".claude/skills/x/run", Who::Claude, Script, ""),
            (".claude/hooks/a.sh", Who::Claude, HookScript, ""),
            (".claude/agents/a/b.md", Who::Claude, Subagent, ""),
            (".claude/commands/a.md", Who::Claude, Order, ""),
            ("x/.mcp.json", Who::Claude, Servers, "x"),
            ("AGENTS.md", Who::Several, Guide, ""),
            ("a/.codex/config.toml", Who::Codex, CodexConfig, "a"),
            (".codex/agents/a.toml", Who::Codex, CodexConfig, ""),
            (".codex/rules/default.rules", Who::Codex, CodexRules, ""),
            (".codex/hooks.json", Who::Codex, Hooks, ""),
            ("a/opencode.jsonc", Who::OpenCode, OpenCodeConfig, "a"),
            (".opencode/opencode.json", Who::OpenCode, OpenCodeConfig, ""),
            (".opencode/plugin/a.ts", Who::OpenCode, Plugin, ""),
            (".opencode/agent/a.md", Who::OpenCode, Subagent, ""),
            (".agents/hooks.json", Who::Antigravity, Hooks, ""),
            (".agent/mcp_config.json", Who::Antigravity, Servers, ""),
            (".agents/skills/x/SKILL.md", Who::Several, Skill, ""),
            ("GEMINI.md", Who::Antigravity, Guide, ""),
            (".claude", Who::Claude, Folder, ""),
        ];
        for (path, who, kind, base) in cases {
            let expected = Place { who, kind, base: base.to_string(), installed: false };
            assert_eq!(place(path), Some(expected), "{path}");
        }
        assert!(place("hooks/hooks.json").unwrap().installed);
        for other in ["README.md", "claude/settings.json", "src/agents.rs", ".vscode/settings.json"]
        {
            assert_eq!(place(other), None, "{other}");
        }
    }
}
