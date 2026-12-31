# The `stardome:agents` module
Reports changes that affect what an agent can do on your computer, and text that a person does not see but an agent does read. It explains in plain words what is now allowed.

Severity is high when something runs or is allowed without anyone approving it again, or when the text looks like something else. An ordinary change in `CLAUDE.md` gives a low finding and does not block.

| Rule | What it reports | Severity |
|---|---|---|
| `stardome:agents/changed-instructions` | Instructions, skills, commands or subagents that are new, changed, deleted or linked | Low; medium if they are read from an internet address |
| `stardome:agents/changed-program` | A program in the folder of hooks or of a skill | Medium in hooks; low in skills |
| `stardome:agents/widened-permission` | Something the agent no longer has to ask about | High if it covers any command or code, allows deleting, or was banned before; medium for the rest; low if it only reads |
| `stardome:agents/unattended-mode` | A way of working that asks less or nothing | High if it skips every permission; medium for the rest |
| `stardome:agents/weakened-isolation` | More folders, more network or commands outside the isolation | High if it is turned off or reaches everything; medium or low for the rest |
| `stardome:agents/automatic-command` | Hooks, helpers and local plugins that run by themselves | High; medium if it asks a model or belongs to a plugin yet to be installed; low for commands inside a skill |
| `stardome:agents/mcp-server` | An MCP server that is new, changed or approved in advance | High if it starts a program without asking or is approved automatically; medium for the rest |
| `stardome:agents/added-plugin` | A new plugin or catalogue | Medium; high in OpenCode, which runs its code at start-up |
| `stardome:agents/redirected-connection` | Another address for the traffic of the agent, or sessions that publish themselves | High; medium if it is local or only shared |
| `stardome:agents/removed-restriction` | A ban, a required question, a hook that could stop the agent or a limit that disappears | High for bans and isolation; medium for the rest or if there is a similar one |
| `stardome:agents/hidden-text` | Invisible characters and terminal commands, in any file or in its name | High in agent files, in Unicode tags and in long runs; medium for the rest, and for the terminal commands that move the cursor in the recorded output of a test |
| `stardome:agents/reordered-text` | Characters that change the order in which the text is shown | High if they force it, are left open or are in agent files; medium for the rest |

Removing permissions, adding bans or changing only the format gives no findings.

In the terminal, three or more findings of the same kind are shown together, also if they are in several files. Those of high severity only if they say exactly the same. Each one keeps its place and its `id`, and SARIF lists them one by one.

## What `stardome:agents` reads
- **Settings** of Claude Code (`.claude/`, `.mcp.json`), Codex (`.codex/`), OpenCode (`opencode.json`, `.opencode/`) and Antigravity (`.agents/`), in any subfolder, and the instructions in `CLAUDE.md`, `AGENTS.md` and `GEMINI.md`.
- **Hidden text:** every text file. Emoji, Persian, Arabic, Hebrew, the languages of India and Thai use some of those characters normally, and that is not reported.

Hidden text is shown with its code, such as `[U+202E]`, and is not decoded: an agent may read the report too. For keys and passwords in the settings, the name is shown and not the value. In allowed commands, the ones recognised by their name, shape or option are masked; a short password on its own may not be recognised.

Settings with mistakes, with repeated keys, over 1 MiB or that are a link are listed under "Not reviewed".

## What `stardome:agents` misses
- A new permission in a file that Git already ignored is shown, but it does not block, unless [the project asks for it](../settings.md#block-what-nobody-has-accepted), and cannot be told apart from the ones that were there.
- Settings inside another folder that is ignored as a whole, such as `node_modules/x/.claude/`, or `tools/.claude/` if `tools` is ignored.
- In ignored files, the fact that there are instructions or hook programs: only what they allow and hidden text are reported. The programs of skills are not read.
- Harmful instructions written in plain sight: it reports that the file has changed, not what it says.
- A program that a hook uses and that is outside the folders of the agent, or a file included with `@`.
- What is already allowed by your personal settings or by files that have not changed. It cannot tell whether a removed ban is still in one of them either: it is reported needlessly.
- What a hook decides on its own, and what a server or plugin does inside.
- A message hidden with the characters that a language uses normally, within a text in that language.
- Options that those programs add later, and the settings of other agents.
