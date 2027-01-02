---
id: SPC-0760
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-3212,
    REQ-3213,
    REQ-3214,
    REQ-3216,
    REQ-3217,
    REQ-3218,
    REQ-3219,
    REQ-3221,
    REQ-3227,
    REQ-3228,
    REQ-3230,
    REQ-8857,
    REQ-8860,
    REQ-8867,
    REQ-8869,
    REQ-8879,
    REQ-9501,
    REQ-9996,
    REQ-0670,
    REQ-0721,
    REQ-0727,
    REQ-0728,
    REQ-0729,
    REQ-0730,
    REQ-0731,
    REQ-0732,
    REQ-0733,
    REQ-0735,
    REQ-0736,
    REQ-0768,
  ]
---

# CLI output formats

## Status

| Field          | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| -------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| State          | **Live** — `text`, `compact`, `json`, `sarif`, `agent`, `github`, and `gitlab` are implemented and wired to `--format` / `-f`.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| Owning modules | `crates/ide/vlie-ide-diagnostic-reports/src/lib.rs` (shared reporting and plain labelled messages), `crates/base/vlie-diagnostics/src/baseline.rs` (`Baseline`, `FileBaseline` matcher), `crates/workspace/vlie-workspace/src/baseline.rs` (`read_baseline`). Root `vlie` package: `src/cli.rs` (`OutputFormat`). `crates/base/vlie-runtime/src/filesystem/publish.rs` (`publish_workspace_file`, atomic file replacement relative to one opened parent directory). `crates/app/vlied`: `crates/app/vlied-output/src/output/baseline.rs` (`suppress_baseline`), `crates/app/vlied-output/src/output/limit.rs` (`result_limit`, `cut`, `Omitted`), `crates/app/vlied-output/src/output.rs` (`render`, `format_text`, `format_compact`, `format_json`, `format_sarif`, `format_github`), `crates/app/vlied-output/src/output/gitlab.rs` (GitLab Code Quality), `crates/app/vlied-output/src/agent.rs` (`format_agent`), `crates/app/vlied-check/src/diagnostics.rs` (`FileDiagnostic`, `render_merged_files`, `relativize`, `compilation_reports_with_class_files`, re-exported from `crates/app/vlied/src/lib.rs`), and `crates/app/vlied/src/command.rs`. |

## Scope

This specification defines the diagnostic output formats emitted by
`vlie check --format <FORMAT>` (`-f`), including their schemas, sorting,
severity vocabulary, compilation labels, and stdout/stderr separation.
Navigation location records and their result limits live in `SPC-0750`.
Subcommands, flags, and exit codes live in `SPC-0750`; severity
configuration rules live in `SPC-0230` and `SPC-0770`. Which output
fields may change between releases is set by `SPC-0785`.

The workspace report emitted by `vlie doctor --format json` is defined
in `SPC-0750`.

Daemon inspection supports `--format text` and `--format json`. Text
status reports PID, uptime in seconds, RSS in bytes, stub memo entry
count, session count, connected client count, admitted editor reconnect
count (`Reconnects:`), and the log path. Both text status and text list
report root, session kind, state (`hibernated`, `busy` or `idle`), file
count and estimated memo bytes per workspace. JSON status is an object
containing `pid`, `uptime_secs`, `rss_bytes` (null when unavailable),
`stub_memo_size`, `sessions`, `connected_clients`, `reconnects`, and
`log` (null for a foreground daemon). JSON list is an array of sessions
with `root`, `kind` (`check` or `lsp`), `busy`, `hibernated`, `files`
and `memory_bytes`. A hibernated session has given up its database until
its next call (`SPC-0755`). Unmeasured file counts and memo byte
estimates, such as those of a hibernated session, are null in JSON and
unavailable in text. LSP roots are busy while their session is
connected. When no daemon runs, both inspection commands print
`No daemon running.` in text or `{"running":false}` in JSON, and status
adds the path a daemon would log to, as a `Log:` line or a `log` field.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

Every formatter is a pure `&[FileDiagnostic] -> String` function
dispatched by `vlied_output::output::render`
(`crates/app/vlied-output/src/output.rs`) on `OutputFormat`
(`src/cli.rs`), selectable via the global `--format` / `-f` option in
both single-pass and `--watch` modes (`REQ-8869`, `REQ-3230`), and
optionally written to a file via `vlie check --output <FILE>` (`-o`).

| Format    | Encoding                            | Indexing                    | Use case                                          |
| --------- | ----------------------------------- | --------------------------- | ------------------------------------------------- |
| `text`    | Plain text / ANSI (TTY)             | 1-indexed (UTF-16 columns)  | Default human-readable terminal output            |
| `compact` | Plain text (1 line / diag, no ANSI) | 1-indexed (UTF-16 columns)  | Line-oriented editors and scripts (`REQ-3214`)    |
| `json`    | NDJSON (1 object / line)            | 0-indexed (UTF-16 columns)  | Stable machine-readable stream (`REQ-3212`)       |
| `sarif`   | SARIF 2.1.0 (pretty or NDJSON)      | 1-indexed (UTF-16 columns)  | Code-scanning tools (`REQ-3228`)                  |
| `agent`   | NDJSON (schema v1)                  | 0-indexed UTF-16 + byte CST | LLM agents needing CST/scope context (`REQ-3230`) |
| `github`  | GitHub Actions workflow commands    | 1-indexed (UTF-16 columns)  | Native GitHub Actions annotations (`REQ-8857`)    |
| `gitlab`  | JSON array (pretty or NDJSON)       | 1-indexed lines             | GitLab Code Quality reports (`REQ-8857`)          |

### Cross-format invariants

- **Stdout discipline (`REQ-9501`)**: Machine-readable formats
  (`compact`, `json`, `sarif`, `agent`, `github`, `gitlab`) stay
  pipeable into downstream tools without status text corrupting stdout.
  `vlie check` (both single-pass and `--watch`) writes only the selected
  format's payload to stdout (or to `<FILE>` when `--output <FILE>` is
  passed, leaving stdout empty, and plain unless `--color always` is
  given) and sends every status, progress, warning, timing,
  worker-count, and summary line (`No issues found.` /
  `N diagnostic(s) found.`, or under `vlie check --fix`,
  `Fixed F diagnostic(s), R remaining.` and under `--fix --dry-run`,
  `Would fix F diagnostic(s), R remaining.`) to stderr. Under
  `vlie check --fix`, stdout (or `--output`) carries the remaining
  diagnostics in the selected format; under `--fix --dry-run`, stdout
  (or `--output`) carries the unified diff of proposed edits. Passing
  `--quiet` / `-q` suppresses non-error progress, timing, worker-count,
  and summary lines on stderr while preserving errors on stderr and
  diagnostic output on stdout or `--output`. Every output format renders
  diagnostics, and JSON also renders the skipped-extension notice, with
  the selected format’s payload alone going to stdout (or `--output`).
  Redirecting stdout to a file under the default `text` format omits the
  summary line, which callers read from stderr. Structural violations
  under `--strict` (`SPC-0750`) are emitted on stderr with the checked
  file and, for HIR, the body identity, including under `--quiet`. The
  failed check exits `2`.
- **Report publication (`REQ-9501`, `REQ-3227`, `REQ-0768`)**:
  `--output` writes the complete rendered report to a temporary file in
  the destination directory, then atomically renames it over the
  requested file. A confined worker does both relative to one opened
  parent directory and refuses a linked destination (SPC-0755). Each
  watch batch replaces the report in the same way after applying its
  result limit, including an empty report when the working set changes
  to an empty scope. Readers opening the report see either the previous
  complete payload or the new one. On Unix, a new report uses ordinary
  file creation with the call's effective umask. Replacement of an
  existing regular report retains its read, write, and execute
  permission bits. Special files such as devices or sockets cannot be
  report destinations. Failure to publish exits `2` with `Error:` on
  stderr. On stdout, each watch batch of a document format (SARIF or
  GitLab) is one compact JSON document terminated by a newline.
  Line-oriented formats retain their framing.
- **Text provenance (`REQ-0767`)**: A daemon check with attached editor
  buffers labels divergent files with `text_source` set to `overlay` or
  `disk`. A proposed-text check labels each proposed path `overlay` and
  every other divergent editor path under the root `disk`. JSON and
  agent NDJSON add the field to diagnostics for those files and emit one
  `{"file": ..., "text_source": ...}` record per divergent file,
  including clean files. SARIF records them in
  `runs[0].properties.textSources`. GitLab adds `text_source` to
  matching array elements and appends one complete `info` element
  (`check_name: "text_source"`, `description: "text_source=<source>"`,
  `location.lines.begin: 1`, its own xxHash3 `fingerprint`, and
  `text_source`) per divergent file. Text, compact, and GitHub append
  one `<path>: text_source=<source>` line per divergent file, with
  GitHub escaping property-reserved characters (`%`, `\r`, `\n`, `:`,
  `,`) in `<path>`. Provenance records remain present with `--quiet` and
  are sorted by path. Disk fallback and each worker watch batch report
  the divergent paths using `disk`. Navigation commands identify
  divergent files on stderr (SPC-0750).
- **Severity vocabulary**: All formats share the four-level LSP
  vocabulary `error`, `warning`, `information`, and `hint`
  (`severity_plain_label` in `crates/app/vlied-output/src/output.rs`),
  matching `.vlie.toml` and `--min-severity` / `--fail-on` (`SPC-0230`).
  Each `FileDiagnostic` carries its effective configured severity;
  diagnostics disabled by config or below `--min-severity` are dropped
  before formatting.
- **Determinism and ordering (`REQ-3216`)**: No timestamps are emitted.
  Both `locate_all` (`crates/app/vlied-output/src/output.rs`) and
  `format_agent` (`crates/app/vlied-output/src/agent.rs`) resolve byte
  offsets through `vlie_parse_queries::LineIndex` (`line_col` +
  `to_utf16_col`) and sort diagnostics by
  `(path, start_line, start_col, code)` with ties broken by
  `(end_line, end_col, message, module)`. Global deterministic sorting
  buffers all diagnostics before printing so no format streams; a
  streaming format must explicitly give up global sort order.
- **Project-relative paths (`REQ-3217`)**: `relativize`
  (`crates/app/vlied-check/src/diagnostics.rs`) names text read from
  standard input `<stdin>`, whatever directory it is checked in, and
  strips the canonicalized `project_root` prefix from each file path
  (falling back to the full path if outside the root). `compact`,
  `json`, `sarif`, `agent`, `github`, and `gitlab` normalize backslashes
  to `/`.
- **Column unit (`REQ-3213`, `REQ-3214`)**: All formatters convert line
  byte offsets from `LineIndex::line_col` to **UTF-16 code units** via
  `LineIndex::to_utf16_col` (`line_col_utf16` in
  `crates/app/vlied-output/src/output.rs`), matching the LSP convention
  on both ASCII and non-ASCII source (including multi-byte BMP
  characters and non-BMP surrogate pairs). `json` and `agent` emit
  0-indexed line and UTF-16 `character` values (including `reportedAt`
  and `relatedInformation`); `text`, `compact`, `sarif`, and `github`
  emit 1-indexed line and UTF-16 column values; `gitlab` emits 1-indexed
  line numbers. CST spans inside `agent` (`partial_ast`,
  `enclosing_scope`, `recovery`) remain `[start, end]` UTF-8 byte
  offsets.
- **Multi-compilation views**: When a file belongs to multiple
  compilations (such as a Kotlin Multiplatform common source set),
  `vlie_ide_diagnostic_reports::merge_reported_views` reports a
  diagnostic present in every view once as-is, and appends
  ` [only in <sorted, comma-separated names>]` to the message when only
  a subset of views report it (`labelled_message` in
  `crates/app/vlied-output/src/output.rs`). Every format carries this
  suffix in its message field.
- **Compilation-level diagnostics (`REQ-9996`)**: A diagnostic belonging
  to a build module's compilation as a whole (such as `-Werror`'s
  `J33002`, option/class-file checks, or classpath configuration
  advisories `J33061`–`J33062`) carries `module: Some(<name>)`, uses the
  module's build descriptor as `path` (or `.vlie/project.json` when no
  build file exists; module `"default"` when unowned), and has an empty
  range at `0:0`. Root-owned configuration advisories use the workspace
  root descriptor and its owner key when available. `vlie check`
  evaluates `-Werror` over the diagnostics of the analyzed file set.
- **Schema stability (`REQ-3212`, `REQ-8860`)**: Machine-readable
  formats (`compact`, `json`, `sarif`, `agent`, `github`, `gitlab`) keep
  their diagnostic schemas stable across minor versions, guarded by
  exact field-key snapshot tests in
  `tests/crates/vlied-tests/tests/it/output_formats.rs` and
  `tests/crates/vlied-tests/tests/it/agent_output.rs`.

### Result limit

`vlie check --limit <N>` bounds how many diagnostics a report lists, in
single-pass and `--watch` runs, on stdout and in `--output` alike
(`REQ-0727`). `0` lifts the limit. Without the flag the default depends
on the format:

| Format                             | Default |
| ---------------------------------- | ------- |
| `text`, `compact`, `json`, `agent` | `50`    |
| `sarif`, `github`, `gitlab`        | none    |

The code-scanning formats are whole unless `--limit` is passed, because
a code-scanning system closes each alert an upload leaves out.

The selection is `vlied_output::output::limit::cut`, a pure function
over the reported list that runs before the formatter:

- It keeps the most severe diagnostics: `error`, then `warning`,
  `information` and `hint`. Equal severities are taken in report order,
  by `(file, line, col, code)` and then end of range, message and module
  (`REQ-0728`, `REQ-3216`). The kept diagnostics print in report order.
- `--min-severity` and `--baseline` filter before the limit cuts. The
  exit code and the `N diagnostic(s) found.` line count every diagnostic
  that passes the filter, listed or not (`REQ-0670`). The counts of
  `--count-severities` precede `--min-severity` and the limit
  (`SPC-0750`).
- A kept diagnostic is unchanged, its JSON `codeActions` included. SARIF
  rules cover the listed results.
- When the limit cuts, one line goes to stderr, `--quiet` included
  (`REQ-0730`):
  `vlie: 350 more diagnostics in 28 files not shown; pass --limit 0 or narrow the paths`,
  with `diagnostic` and `file` in the singular for a count of one. A
  watch writes it for each report it cuts.

`vlie agent hook` uses the compact format and the same 50-diagnostic
limit after filtering for errors introduced in dependent files and
errors in the edited files. The hook suppresses the omission notice and
any other progress or status output (`SPC-0750`).

### `text` (default)

```text
src/Foo.java:12:5: error[J06004]: Cannot find symbol 'bar'
 fix: vlie fix src/Foo.java:12:5 --fix add-import:java.util.List
pom.xml: error[J33002]: Warnings found and -Werror specified [module :app]
```

- Uses 1-indexed `line:col` for source diagnostics (`REQ-8867`) and
  omits line/column for compilation-level diagnostics, appending
  ` [module <name>]` (`REQ-9996`). Text rendered from a JSON finding
  converts its unsigned zero-indexed positions to one-indexed positions
  without overflow, and treats missing or non-numeric offsets as zero.
- Emits ANSI colors (bold red `error`, bold yellow `warning`, bold cyan
  `information`, bold blue `hint`, bold code) when `--color` allows it
  (`auto` on a terminal with `NO_COLOR` unset and `--output` not used,
  or `always`), and plain text otherwise, including when piped or
  written to a file (`REQ-8867`, `REQ-0736`). No command prompts: when
  stdin or stdout is not a terminal a question becomes a refusal with
  exit `2` that names the answering option, and a command never waits on
  stdin for an answer (`REQ-0735`).
- Prints each offered fix underneath its source diagnostic as a complete
  `vlie fix` command (`REQ-0733`):
  ` fix: vlie fix <path>:<line>:<col> --fix <id>` (including
  `--project-dir <dir>` when `vlie check` was invoked on a non-default
  project directory). Relative paths starting with `-` are prefixed with
  `./` so `clap` parses them as positional targets. At most three fix
  lines appear per diagnostic; additional fixes are summarized on a
  following line ` (<N> more fix(es): --format json lists them)`. A
  target, project directory, or identifier containing any POSIX
  shell-special character is single-quoted (escaping embedded `'` as
  `'\''`) so the command runs as pasted in `sh`, `bash`, `zsh`, and
  `fish`.
- Omits `relatedInformation` and `tags`.

### `compact`

```text
src/Foo.java:12:5:12:8: error: J06004: Cannot find symbol 'bar'
pom.xml:1:1:1:1: error: J33002: Warnings found and -Werror specified [module :app]
```

One plain-text line per diagnostic (`format_compact` in
`crates/app/vlied-output/src/output.rs`, `REQ-3214`):

- Shape:
  `file:startLine:startCol:endLine:endCol: severity: code: message` with
  1-indexed line and UTF-16 column positions, `/` path separators,
  single-line messages (line breaks normalized to spaces), and zero ANSI
  escape sequences.
- Compilation-level diagnostics keep the same 8-field shape at `1:1:1:1`
  and append ` [module <name>]` to the message (`REQ-9996`).
- Emits no fix lines, `relatedInformation`, or `tags`.

### `json` (NDJSON)

One compact JSON object per line (`format_json` in
`crates/app/vlied-output/src/output.rs`):

```json
{
  "file": "src/com/example/Foo.java",
  "range": {
    "start": { "line": 11, "character": 4 },
    "end": { "line": 11, "character": 7 }
  },
  "severity": "error",
  "code": "J06004",
  "message": "Cannot find symbol 'bar'",
  "tags": [],
  "relatedInformation": [],
  "rule": null,
  "codeActions": []
}
```

- `file`: project-relative path with `/` separators (`REQ-3217`).
- `range`: 0-indexed `start` and `end` `{ line, character }`
  (`REQ-3213`).
- `severity`: `"error"`, `"warning"`, `"information"`, or `"hint"`.
- `code`: diagnostic code string (e.g., `"J06004"`).
- `message`: formatted message including any ` [only in ...]`
  compilation label.
- `tags`: LSP tag names (`"unnecessary"`, `"deprecated"`) from the
  descriptor; `[]` for most diagnostics.
- `relatedInformation`: array of `{ file, range, message }` using the
  same path and 0-indexed range shape.
- `rule` contains the diagnostic's javac lint category or `null` when it
  has none. The category is the one in the javac of the compilation that
  reports it: `J33056` and `J33057` are in `classfile` from javac 27 on,
  and `always` before it.
- `codeActions` contains one object per validated `quickfix` code action
  (`REQ-9801`). Each has an `id`, the stable identifier of the kind of
  fix (`REQ-0732`, `SPC-0370`), a `title`, and an `edit` containing a
  `WorkspaceEdit` with file URI keys and UTF-16 `TextEdit` ranges. The
  edit text is laid out with the format settings of the file it edits,
  resolved from the explicit `--config` file, else the nearest
  `.vlie.toml` or user configuration, and `.editorconfig`, as `vlie fmt`
  does (`REQ-3313`, `REQ-8853`). An empty array indicates no applicable
  fix.
- JSON resolves the reported diagnostics' `quickfix` code actions
  together within each compilation file view (`SPC-0370`). The service
  reuses identical fixes and shares validation of independent sites.
  Workspace edit conversion shares the file's URI and line index. Each
  diagnostic carries its own fix entries. If any analyzed view of the
  physical file is partial or capped, no view of that file offers
  `quickfix` code actions. The rule also applies across separate check
  waves.
- `reportedAt` (optional): 0-indexed `{ line, character }`, included
  only when a Java diagnostic's `reported_at` differs from
  `range.start`.
- `module` (optional): build module name, included only for
  compilation-level diagnostics (`REQ-9996`).

`vlie mcp` returns this same object for each diagnostic a script's
result holds. The session carries it unchanged in
`structuredContent.diagnostics` and presents the line of the `text`
format (`output::text_of_json`) in a corresponding content block. Host
evaluation metadata cannot replace that diagnostic array. The script's
own result, which the first block holds, shows a diagnostic without
`codeActions` (`SPC-0330`). Its output bound retains or omits each pair
as a unit (`REQ-0746`, `SPC-0750`). When an editor holds a file of the
workspace unsaved, the diagnostics of that file carry `text_source`,
`overlay` or `disk`, and the last content block holds one line
`{"file": ..., "text_source": ...}` for each such file, a file without
diagnostics included (`REQ-0767`). The output bound never omits or cuts
that block: it omits other items first, and a bound too small for the
block makes the result an error. An oversized script value does not
discard fitting provenance. When the metadata and required provenance
cannot fit together, the tool and the shared evaluation both report an
error.

Daemon-hosted CLI commits from `vlie run` and `vlie eval` report each
file whose editor text differs from disk on stderr as
`<relative-path>: text_source=overlay`, even if the script reports no
diagnostics for that file. This includes the independently loaded
workspace fallback with editor buffers (REQ-0767, SPC-0750).

The MCP evaluation also carries the bounded `ok`, `result`, `tx`,
`truncated`, and `stats` fields in `structuredContent`. The same
evaluation object is the CLI JSON result for `vlie eval` and `vlie run`.
Its transaction diff is a string with UTF-8-safe truncation and its
status survives truncation (SPC-0750). Trailing introduced diagnostics
are removed in order from the end of the list using their encoded byte
lengths, preserving the order of the surviving prefix. If the MCP
envelope and remaining metadata exhaust the byte limit, the output omits
empty lists and optional statistics as needed. A metadata-only overflow
yields a compact error report preserving the transaction status and
counts as described in SPC-0750. The compact error retains complete
text-source provenance whenever it fits with the mandatory counts.

Check JSON output consists of diagnostic objects and, when workspace
extensions are skipped for lack of trust, one notice object with
`skipped_extensions` (an array of extension directory paths) and
`message` (the workspace trust notice). Consumers distinguish the notice
by the `skipped_extensions` field and exclude it from diagnostic counts.
A watch includes this line in its initial report.
`vlie check --list-groups` reports no diagnostics: its JSON output is
the single listing object SPC-0250 defines.

`vlie check --baseline <FILE>` and `.vlie.toml`'s `[lint].baseline`
(`SPC-0770`, `REQ-1269`) read the regular UTF-8 JSON-lines report as raw
bytes through `vlie_vfs::read_bytes` into `vlie_salsa::Baseline` and
count occurrences by project-relative file path, diagnostic code, and
the rendered message (REQ-3221). In `vlie check`, `--baseline <FILE>`
overrides `[lint].baseline`. The matcher normalizes path separators and
relative components and makes absolute paths under the project root
relative. The message key normally uses the rendered message verbatim.
For workspace configuration advisories `J33061` and `J33062`, the file
key identifies the report location and the matcher omits the absolute
workspace label and, for `J33061`, the affected-file count. For captured
processor diagnostics (`J33025`–`J33035`, `J33039`–`J33043`), it omits
the sync timestamp from the producer's provenance suffix. The compiler
message, processor identity, missing-library names, and report labels
remain part of the key. Both the recorded JSON message and the current
message undergo the same normalization; the displayed message retains
its original context. The range and severity do not participate in the
key. It ignores skipped-extension and standalone text-source records. An
empty report suppresses nothing. A malformed record or unreadable file
is a usage error (exit `2`) in `vlie check`, with the report path and,
for invalid JSON or a missing key, the record line in the error.

After effective severity filtering, the engine visits diagnostics in
file and source-position order and consumes one recorded occurrence per
match. Additional occurrences remain in the report. The resulting list
feeds every output format, the limit, counts, and the `--fail-on`
threshold. Each watch batch starts with the original counts. For
`--fix`, suppression applies to the remaining diagnostics after fixes.
To capture every finding in a baseline, use `--format json --limit 0`.

### `sarif` (SARIF 2.1.0)

One SARIF 2.1.0 JSON document (`format_sarif` in
`crates/app/vlied-output/src/output.rs`, `REQ-3228`). The single-pass
check and `--output` use pretty-printed JSON. A watch on stdout emits
one compact JSON line for every report, including empty reports. The
document has the following structure.

- Top-level fields: `$schema`
  (`https://json.schemastore.org/sarif-2.1.0.json`), `version`
  (`"2.1.0"`), and a single entry in `runs`.
- `runs[0].tool.driver`: `name: "vlie"`, `version` from `vlie::version`,
  and `rules` deduplicated and sorted by `code`. Each rule carries `id`,
  `name`, `shortDescription.text` (reusing `name`),
  `defaultConfiguration.level` (derived from the diagnostic kind's
  default severity via `default_severity()`), and `helpUri`
  (`https://vlie.dev/diagnostics/<code>`).
- `runs[0].results`: one entry per diagnostic with `ruleId`,
  `partialFingerprints["vlie/v1"]` (16 lowercase hex digits computed
  with `xxhash_rust::xxh3::Xxh3` over length-framed `/`-normalized path
  bytes, little-endian 0-indexed
  `start_line`/`start_col`/`end_line`/`end_col`, and length-framed
  `code` bytes, stable across Rust versions and operating systems,
  `REQ-3216`), `level` (carrying the effective configured severity),
  `message.text`, `properties.tags`, `properties.module` (on a
  diagnostic that names its build module, `REQ-9996`; absent otherwise),
  `relatedLocations` (each with 0-based `id`, `message.text`, and
  1-indexed `physicalLocation`), and `locations[0].physicalLocation`
  (1-indexed `startLine`, `startColumn`, `endLine`, `endColumn`).
- Severity mapping (`REQ-3228`): `error` → `"error"`, `warning` →
  `"warning"`, and both `information` and `hint` → `"note"`.
- **Structural verification**: SARIF 2.1.0 output is validated
  structurally by parsing with `serde_json` and pinning exact object
  field sets in `tests/crates/vlied-tests/tests/it/output_formats.rs`
  and `tests/crates/vlie-tests/tests/it/smoke.rs` (asserting on
  `$schema`, `version`, deduplicated `rules`, `ruleId`,
  `partialFingerprints`, `level`, `message`, `tags`, `module`,
  `relatedLocations`, and 1-indexed `locations`) rather than validating
  against a vendored SARIF JSON Schema via a `jsonschema` crate,
  avoiding an extra workspace dependency solely for tests. The
  structural tests guard only the fields they assert, so they do not
  cover the schema outside them.

### `agent` (NDJSON, schema version 1)

One compact JSON object per line (`format_agent` in
`crates/app/vlied-output/src/agent.rs`, `REQ-3230`, `REQ-3218`). Context
extraction runs strictly inside `format_agent` by re-parsing
`FileDiagnostic::source` for files with complete reports once per call
(cached by path, language, and live source allocation) with
`ParseMode::Full`. Each source allocation shares a line index, and each
parsed tree shares a preorder recovery-span index across its
diagnostics, imposing zero runtime or memory cost when other formats are
requested (`REQ-8879`).

When a Maven or Gradle build has no model and the workspace is
untrusted, stderr carries one JSON record with `schema_version` (`1`),
`kind` (`"unsynced_build"`), `build_tool` (`"Maven"` or `"Gradle"`), and
`message` (the sync hint in `SPC-0750`).

When an automatic sync runs before answering in `--format agent`, stderr
carries structured JSON records for the sync lifecycle (`SPC-0750`):

- Sync start (suppressed by `--quiet`): `schema_version` (`1`), `kind`
  (`"sync_started"`), `build_tool` (`"Maven"` or `"Gradle"`),
  `first_sync` (boolean), and `message`.
- Sync end on success (suppressed by `--quiet`): `schema_version` (`1`),
  `kind` (`"sync_finished"`), `status` (`"ok"`), `first_sync` (boolean),
  `modules` (module count), and `message`.
- Sync end on failure (emitted even under `--quiet`): `schema_version`
  (`1`), `kind` (`"sync_finished"`), `status` (`"failed"`), `error`
  (plain-text failure reason), and `message`.

When a sibling worktree's template is reused without invoking a build
tool, stderr carries `sync_finished` (`status: "ok"`) without a
preceding `sync_started` record. A cached failure from an earlier sync
does not launch a build tool and emits its plain-text warning on stderr.

Each diagnostic line includes `schema_version` (`1`), `file`, `range`
(0-indexed), `severity`, `code`, `message`, `codeActions`, optional
`module`, and four agent-context fields (all CST byte ranges encoded as
`[start, end]`). `partial_ast`, `enclosing_scope` and `recovery` are
null when the diagnostic range lies outside the tree:

- `partial_ast`: CST subtree rooted at the parent of
  `root.covering_element(range)` using `{ kind, range, children, text }`
  (`text` populated on leaf tokens, `null` on interior nodes), capped at
  depth 8 with `"truncated": true` and `children: []` (`REQ-3219`).
  `null` for languages the parser cannot re-parse (Java, Kotlin, and
  KotlinScript are parsed; Groovy, Scala, Clojure, and Unknown yield
  `null`).
- `enclosing_scope`: `{ name, kind, range }` of the nearest enclosing
  named declaration ancestor among `METHOD_DECL`, `CLASS_DECL`,
  `INTERFACE_DECL`, `RECORD_DECL`, `ENUM_DECL`, `CONSTRUCTOR_DECL`,
  `ANNOTATION_DECL`, `KT_FUN_DECL`, `KT_CLASS_DECL`, `KT_OBJECT_DECL`,
  `KT_PROPERTY_DECL`, `KT_PRIMARY_CONSTRUCTOR`, and
  `KT_SECONDARY_CONSTRUCTOR`, or `null` when none encloses `range`.
  `KT_PRIMARY_CONSTRUCTOR` and `KT_SECONDARY_CONSTRUCTOR` report the
  name `"constructor"`; an unnamed `companion` `KT_OBJECT_DECL` reports
  `"Companion"`; any other scope node without a name (such as a
  destructuring `KT_PROPERTY_DECL`) is skipped so the walk continues to
  the next enclosing scope.
- `expected_tokens`: array of `SyntaxKind` names from
  `diagnostic.context.expected_tokens`; populated at four Kotlin
  prefix-expression parser sites
  (`crates/syntax/vlie-parser-kotlin/src/expressions/03_prefix_parsing.rs`)
  and `[]` for all other diagnostics.
- `recovery`: `{ range: [start, end] }` of the first `ERROR` node
  overlapping or immediately adjacent to `range`, or `null`.

`codeActions` is the same list as in `json`, `[]` when no fix applies
(`REQ-9801`). `vlie check` computes fixes for `text`, `json`, and
`agent`, and keeps every fix of each diagnostic it reports (`text`
displays up to three per diagnostic with an overflow summary). A watch
computes none, so the `codeActions` of its batches are `[]`.

`format_agent` omits `tags`, `relatedInformation`, `reportedAt`, and
`rule`.

### `github` (GitHub Actions workflow commands)

```text
::error file=src/Foo.java,line=12,endLine=12,col=5,endColumn=8,title=J06004::Cannot find symbol 'bar'
::error file=pom.xml,title=J33002::Warnings found and -Werror specified [module :app]
```

One workflow command per diagnostic in `locate_all` order
(`format_github` in `crates/app/vlied-output/src/output.rs`,
`REQ-8857`):

- **Level mapping**: `error` → `error`, `warning` → `warning`, and both
  `information` and `hint` → `notice`.
- **Source diagnostics**:
  `::<level> file=<path>,line=<l>,endLine=<l>,col=<c>,endColumn=<c>,title=<code>::<message>`,
  with 1-indexed line and UTF-16 column positions and `/` path
  separators.
- **Compilation-level diagnostics (`REQ-9996`)**: omit `line`,
  `endLine`, `col`, and `endColumn` (emitting `file=` and `title=` only)
  and append ` [module <name>]` to the message.
- **Escaping**: property values percent-encode `%` (`%25`), `\r`
  (`%0D`), `\n` (`%0A`), `:` (`%3A`), and `,` (`%2C`); messages
  percent-encode `%` (`%25`), `\r` (`%0D`), and `\n` (`%0A`) so paths
  and multiline messages cannot inject workflow commands.

### `gitlab` (GitLab Code Quality)

One deterministic JSON array (`output::format_gitlab`, implemented in
`crates/app/vlied-output/src/output/gitlab.rs`, `REQ-8857`), emitting
`[]` when there are no diagnostics or provenance records. The
single-pass check and `--output` use pretty-printed JSON:

```json
[
  {
    "description": "Cannot find symbol 'bar'",
    "check_name": "J06004",
    "fingerprint": "153e8d044d6ce681",
    "severity": "major",
    "location": {
      "path": "src/Foo.java",
      "lines": {
        "begin": 12
      }
    }
  }
]
```

- `description`: formatted message, with ` [module <name>]` appended for
  compilation-level diagnostics (`REQ-9996`).
- `check_name`: diagnostic code string (e.g., `"J06004"`).
- `fingerprint`: 16 lowercase hex digits computed by
  `diagnostic_fingerprint` (the same stable xxHash3 helper as SARIF
  `partialFingerprints["vlie/v1"]`, `REQ-3216`) for the first occurrence
  of a `(path, range, code)` tuple; any subsequent diagnostic with the
  same base fingerprint derives a distinct stable 16-hex-digit xxHash3
  digest from the base fingerprint, `description`, and occurrence
  ordinal so every element in the report has a unique, order-independent
  fingerprint.
- `severity`: `error` → `"major"`, `warning` → `"minor"`, and both
  `information` and `hint` → `"info"`.
- `location`: `{ path, lines: { begin } }` with `/` path separators and
  1-indexed `begin` (`1` for compilation-level diagnostics).
- In `--watch` mode on stdout, each batch emits one compact JSON array
  followed by a newline, including `[]` for an empty batch.

## Failure paths

Invalid CLI arguments, unreadable configuration or workspace source
files or directories, missing toolchains, or unavailable external tools
return structured non-zero exit statuses and actionable error messages
rather than panicking. When any compilation view of a source file has a
partial diagnostic report, every output format appends
`[partial analysis]` to the file’s diagnostic messages. This applies to
regular checks and watch batches. Partial files omit the `quickfix` code
actions of `text`, `json`, and `agent` and use `null` for the agent
format’s CST-derived fields. Those enrichments can revisit a failed
dependency.
