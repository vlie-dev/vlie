# Coding agents and MCP

Vlie integrates with coding agents through `vlie agent`, embedded Agent
Skills, and a Model Context Protocol (MCP) server (`vlie mcp`).

## Set up coding agents

`vlie agent setup` adds Vlie's MCP server entry and Agent Skills to
detected coding agents across 15 supported clients. It prints a diff and
asks before writing.

```sh
vlie agent detect
vlie agent setup --dry-run
vlie agent setup --agent cursor --scope project --hooks
vlie agent status
vlie agent update
vlie agent uninstall
```

Useful flags:

- `--hooks`: opt into post-edit diagnostic hooks on supported agents.
  The hook calls the daemon, reports bounded errors from edited files
  and affected callers, and exits silently on a clean result, missing
  trust or model, or after two seconds (`--timeout-ms`). It never syncs
  or builds.
- `--skills-only` / `--mcp-only`: install only skills or only the MCP
  entry.
- `--yes` (`-y`): apply without prompting (required in non-interactive
  scripts; without a terminal, mutating commands preview and exit `2`).
- Remote daemon propagation: when `VLIE_DAEMON_ADDR`, `VLIE_PATH_MAP`,
  or `VLIE_DAEMON_TOKEN_FILE` (or `--daemon-addr`, `--path-map`,
  `--token-file`) are set, `setup` and `update` write them into each
  agent's MCP environment block without ever writing
  `VLIE_DAEMON_TOKEN`.

`vlie agent status` checks each configured entry's connection to
`vlied`, and `vlie daemon status` prints a one-line notice when
installed skills or MCP entries are outdated. To configure an agent by
hand, see
[Connect a coding agent to Vlie](https://github.com/vlie-dev/vlie/blob/main/skills/README.md).

## Agent Skills

Vlie ships two embedded Agent Skills:

- [`vlie-cli`](https://github.com/vlie-dev/vlie/blob/main/skills/vlie-cli/SKILL.md):
  teaches terminal agents when to sync, check, fix, format, query, and
  refactor Java and Kotlin code, including cross-language renames and
  exit codes. Its
  [worktree guide](https://github.com/vlie-dev/vlie/blob/main/skills/vlie-cli/references/worktrees.md)
  covers daemon inspection, `vlie check --project <worktree>`, and
  sibling model reuse.
- [`vlie-mcp`](https://github.com/vlie-dev/vlie/blob/main/skills/vlie-mcp/SKILL.md):
  teaches semantic queries and transactions over `vlie_eval`, including
  API discovery, batched reads and edits, dry-run previews with
  diagnostic verification, and recovery from conflicts or rollbacks.

Scripts and MCP calls can discover embedded skills directly from the
running binary:

```sh
vlie eval "skills()"
vlie eval "skills('vlie-mcp')"
vlie eval "skills(search = 'find usages of a Java method')"
```

Search in English and follow the returned read calls.

## MCP server (`vlie mcp`)

Start `vlie mcp` as a stdio subprocess from the project root, or pass
`--root <DIR>`. The server speaks MCP revisions `2026-07-28` and
`2025-11-25`.

- **Tool `vlie_eval`:** evaluates inline Starlark (`script`) or runs a
  packaged script or transform (`name`). Transforms respect `mode`:
  `dry_run` returns a unified diff, `commit` applies atomically, and
  `read_only` (default) refuses edits.
- **Resources:** `vlie://api` explains how to explore the API with
  `api()`, and `vlie://scripts/<name>` lists a packaged script's
  arguments.
- **Warm daemon and editor buffers:** `vlie mcp` reuses the workspace
  analysis held by `vlied`. When an attached editor holds unsaved files,
  `vlie_eval` reads those buffers and reports the source; pass
  `disk: true` to read saved files instead. Use
  `workspace.diagnostics(overlays = [{"path": "src/A.java", "text": "..."}])`
  to check proposed edits in memory.
- **Confined remote daemon:** attachments with `VLIE_PATH_MAP` or root
  restrictions serve MCP in a private worker. Read-only calls and
  dry-run previews use saved files and the existing model, translate
  client paths and diagnostics, and refuse Git `base` and `commit`.
