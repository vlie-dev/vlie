# Command line

The `vlie` command checks Java and Kotlin sources, queries semantic
information, formats code, applies refactorings, and runs Starlark
scripts. Run `vlie --help` or `vlie <command> --help` for the full list
of flags. See the
[CLI specification](https://github.com/vlie-dev/vlie/blob/main/project/specs/SPC-0750-cli-command-surface.md)
for every option and exit code.

## Check sources

By default, `vlie check` analyzes working-tree changes relative to
`HEAD` and their workspace dependents. When Git is unavailable, the
workspace is untrusted, or a change cannot be bounded, it falls back to
the whole workspace and prints the reason on stderr.

```sh
vlie check                         # working-tree changes and dependents
vlie check --all                   # whole workspace (or `vlie check .`)
vlie check src/main/java/p/        # specific files or directories
vlie check --staged                # staged changes and dependents
vlie check --changed-since main    # commits since merge-base with main
vlie check --project /path/to/repo # another workspace root
```

Key check options:

- `--limit <N>`: print at most `N` diagnostics, keeping the most severe
  first, and report on stderr how many were omitted. The default is `50`
  for text, compact, JSON, and agent output, and unlimited for SARIF,
  GitHub Actions, and GitLab Code Quality output. Pass `--limit 0` for
  all diagnostics. The exit code counts every diagnostic regardless of
  `--limit`.
- `--min-severity <LEVEL>` and `--fail-on <LEVEL>`: filter reported
  diagnostics and set the exit-code threshold (`error`, `warning`,
  `information`, or `hint`; default `--fail-on error`).
- `--count-severities`: also print on stderr how many diagnostics each
  severity has, before `--min-severity` and `--limit` leave any out. It
  runs the checks below `--min-severity`, so it takes longer.
- `--no-sync`: skip automatic build sync and the missing-model hint.
- `--jobs <N>` (`-j`): cap analysis worker threads (`0` auto-detects).
- `--strict`: validate CST and HIR structural invariants on every
  checked file. Structural violations report on stderr and exit with
  code `2` regardless of `--fail-on` (and stop `--watch`).
- `--disk`: analyze saved files on disk even when an attached editor
  holds unsaved buffers. By default, compatible checks read open editor
  buffers and label their source (`overlay` or `disk`).
- `--file <PATH>`: check one file against the full workspace index. Add
  `--dump-cst` to print that file's syntax tree as JSON (node kinds and
  byte ranges) without running analysis.
- `--list-groups`: print each diagnostic group and theme with its codes,
  whether each is enabled under `.vlie.toml`, and which setting decided
  it (supports `--format json`).

If source discovery cannot read a workspace file or directory,
`vlie check` prints its path on stderr and exits with code `2`, even
with `--quiet`. A path that disappears during discovery counts as
absent.

### Check snippets, proposed edits, and Git refs

Check a snippet from standard input without creating a file (reported as
`<stdin>`):

```sh
echo 'class A { int x = "s"; }' | vlie check --stdin --language java
```

`--language` accepts `java` or `kotlin`. Inside a workspace, the snippet
sees workspace sources and classpath; outside one, it checks against the
detected JDK.

Check proposed edits at workspace paths without writing them to disk:

```sh
vlie check --overlay src/A.java=proposed.txt
cat proposed.kt | vlie check --overlay src/B.kt=-
```

Repeat `--overlay` for multiple files. New `.java` and `.kt` paths are
accepted inside the workspace, and Vlie checks every proposed file and
its dependents. Each UTF-8 proposal is limited to 8 MiB, and combined
overlay input to 32 MiB.

Analyze a Git ref in a trusted repository without creating a worktree or
modifying the working tree, editor overlays, or cached stores:

```sh
vlie check --base main
```

`--base <REF>` also works on `vlie eval`, `vlie run` and unconfined MCP
`vlie_eval` calls. Vlie refuses refs whose build or extension
configuration files differ from the working tree.

### Output formats, watch mode, and baselines

Select an output format with `--format` (`-f`): `text` (default),
`compact`, `json`, `sarif`, `agent`, `github`, or `gitlab`. Use
`--output <FILE>` (`-o`) to atomically replace a destination file.

Combine `--watch` (`-w`) with `--format sarif` or `--format gitlab` to
stream one compact JSON document per line on stdout, or add
`--output <FILE>` to keep the latest batch as a pretty JSON report.

Output is plain when piped. Pass `--color always|never|auto` or set
`NO_COLOR` to disable automatic color. No command prompts when standard
input has no terminal.

To adopt checks incrementally on an existing codebase, record a baseline
and report only new findings:

```sh
vlie check --all --format json --limit 0 --output baseline.jsonl
vlie check --all --baseline baseline.jsonl
```

Baselines match by file, diagnostic code, and message, so moving a line
preserves suppression while new occurrences still count toward
`--fail-on`. You can also set `[lint] baseline` in `.vlie.toml` (see
[Configuration](configuration.md)).

### Failure isolation and parse budgets

Files whose parse reaches the 100-error budget or takes more than five
seconds receive syntax diagnostics only for that content, in both the
CLI and editors.

If a diagnostic stage panics, Vlie keeps findings from completed stages.
`vlie check` labels affected files `[partial analysis]`, and the
language server marks partial reports and withholds actions that could
remove imports until analysis completes.

## Semantic navigation and inspection

Query declarations, types, implementations, references, and hierarchies
from the project root:

```sh
vlie def 'p.Shape#area'
vlie type-def 'p.Shape#area'
vlie impls p.Shape
vlie refs 'p.Shape#area' --format json
vlie hierarchy 'p.Shape#area' --call --in
vlie hierarchy p.Shape --type --in
```

Search symbols, outline files, and inspect hover text or expression
types:

```sh
vlie symbols Shape --scope deps --kind interface
vlie outline src/main/java/p/Shape.java
vlie hover p.Shape
vlie type-at src/main/kotlin/p/Main.kt:12:9
```

Navigation queries read saved files and return canonical targets. They
default to 50 results; pass `--limit 0` to print all results.

## Format and fix

Format Java and Kotlin files with the same settings editors use (see
[Configuration](configuration.md)):

```sh
vlie fmt                                # format workspace
vlie fmt --check                        # exit 1 if changes are needed
vlie fmt --diff                         # print unified diff
vlie fmt --organize-imports             # organize imports before formatting
vlie fmt --changed-since main           # format files changed since main (trusted Git)
vlie fmt --stdin --stdin-filepath src/A.java < src/A.java
```

`--stdin` with `--stdin-filepath` resolves formatting settings for that
path even if the file does not exist on disk.

For safe `quickfix` code actions and refactorings (`vlie check --fix`, `vlie fix`,
`vlie rename`, `vlie refactor`), see
[Code actions and refactoring](refactoring.md).

## Workspace setup and troubleshooting

- `vlie init`: write a commented default `.vlie.toml` in the current
  directory without overwriting an existing file. Accepts
  `--java-version <N>`, `--kotlin`, and
  `--build-system gradle|maven|bazel`.
- `vlie trust --grant [DIR]` / `vlie trust --revoke [DIR]`: manage
  per-workspace trust grants without running a build.
- `vlie doctor --project <DIR>`: inspect JDKs, Kotlin standard library,
  build launcher, workspace trust, model freshness, persistent stores,
  daemon settings, and configuration without running a build or writing
  to disk. Add `--format json` for bug reports.

### Logging

Set `VLIE_LOG` (or `RUST_LOG` when `VLIE_LOG` is unset) to control
stderr logging for any subcommand. The default level is `warn`; `-v`
raises it to at least `info` while preserving target directives. Use
`--log-format json` for line-delimited structured JSON log records with
span context (default `human`).

```sh
VLIE_LOG=warn,vlie_analysis=debug vlie check
VLIE_LOG=debug vlie --no-daemon check
VLIE_LOG=vlie_analysis::stage=debug vlie check
```

`VLIE_LOG=debug vlie --no-daemon check` logs startup span durations,
workspace roots, and file counts for project detection, workspace
bootstrap, and VFS scans. `vlie_analysis::stage=debug` logs per-file
query spans and completion timings (`elapsed_ns`), including body
identities for lowering, inference, CFG construction, and dataflow.
