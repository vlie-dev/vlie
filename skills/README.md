# Connect a coding agent to Vlie

`vlie mcp` is a Model Context Protocol (MCP) server over standard input
and output. Its `vlie_eval` tool answers questions and stages edits in
Java and Kotlin code. Run `vlie agent setup` to add the server and the
skills to the agents it detects, or connect one by hand as this page
describes.

[Install Vlie](../README.md#install-and-quick-start) first. The agent must find `vlie` on
its `PATH`. If it doesn't, which can happen with an app started from the
desktop, write the full path of `vlie` as the command.

## The MCP entry

Every MCP client needs the same two values: the command `vlie` and the
argument `mcp`, over standard input and output.

```json
{ "command": "vlie", "args": ["mcp"] }
```

The server reads the directory it starts in, so start it in the project
directory. For a client that starts servers somewhere else, use the
arguments `mcp`, `--root` and the project directory.

For a Maven or Gradle project you trust, run this once in the project
directory, so that answers include its dependencies:

```sh
vlie sync --trust
```

## Cursor

Save this as `.cursor/mcp.json` in the project directory. Cursor
replaces `${workspaceFolder}` with that directory.

```json
{
  "mcpServers": {
    "vlie": {
      "type": "stdio",
      "command": "vlie",
      "args": ["mcp", "--root", "${workspaceFolder}"]
    }
  }
}
```

Open the project in Cursor and check under **Customize** that the `vlie`
server is on.

Copy the `vlie-cli` and `vlie-mcp` directories to `.cursor/skills/` in
the project, or to `~/.cursor/skills/` for all your projects.

## Zed

Add this to `.zed/settings.json` in the project directory:

```json
{
  "context_servers": {
    "vlie": {
      "command": "vlie",
      "args": ["mcp"]
    }
  }
}
```

Open the project in Zed and trust it. Under **Settings → AI → MCP
Servers**, a green dot shows that the `vlie` server is running.

Copy the `vlie-cli` and `vlie-mcp` directories to `.agents/skills/` in
the project, or to `~/.agents/skills/` for all your projects.

## OpenCode

Add this to `opencode.json` in the project directory. OpenCode takes the
command and its argument as one list.

```json
{
  "mcp": {
    "vlie": {
      "type": "local",
      "command": ["vlie", "mcp"]
    }
  }
}
```

Start `opencode` in the project directory. `opencode mcp list` shows the
server's status.

Copy the `vlie-cli` and `vlie-mcp` directories to `.opencode/skills/` in
the project, or to `~/.config/opencode/skills/` for all your projects.

## Get the skills

`vlie agent setup --skills-only` writes the skills that the binary
carries. To copy them by hand, take the two directories in `skills/` of
the [Vlie repository](https://github.com/vlie-dev/vlie). The release
archives don't contain them as files. Clone the repository outside your
project, then copy both directories whole. For example, for Cursor on
Linux or macOS, from the project directory:

```sh
git clone --depth 1 https://github.com/vlie-dev/vlie ~/vlie-source
mkdir -p .cursor/skills
cp -R ~/vlie-source/skills/vlie-cli ~/vlie-source/skills/vlie-mcp .cursor/skills/
```

## Ask a first question

Ask the agent:

> Call `api()` with the `vlie_eval` tool and list the areas of the Vlie
> script API.

The connection works when the agent shows a `vlie_eval` tool call and
lists these areas: `workspace`, `edits`, `tx`, `file`, `Declaration`,
`Node`, `Diagnostic`, `global`, `arg` and `scripts`. The `edits` area
describes the transform edit primitives, and `tx` lists the transaction
staging calls. An answer without the tool call doesn't show a
connection.

## When it doesn't work

Run these in a terminal, in the project directory:

```sh
vlie doctor
vlie check
```

`vlie doctor` reports the JDK, Kotlin standard library, build tool,
trust and project model that Vlie finds. `vlie check` shows whether Vlie
can analyze the project without the agent.

If both work, the problem is between the agent and the server. Check
that the configuration file is at the path above and that the agent can
run the command you wrote, then restart the agent. To read the server's
errors, in Cursor open the Output panel and select **MCP Logs**.
