---
artifact: requirements
topic: formatter
revised: 2026-12-20
---

# Formatter requirements

## REQ-1420

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-formatter-tests/tests/it/formatting.rs,
  tests/crates/vlie-formatter-tests/tests/it/frontend_decisions.rs,
  tests/crates/vlie-formatter-tests/tests/it/properties.rs]

Formatting MUST be idempotent: `format(format(x))` equals `format(x)`
for every input.

## REQ-1421

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-format-document-tests/tests/it/ir_contract.rs,
  tests/crates/vlie-format-document-tests/tests/it/printer.rs,
  tests/crates/vlie-format-document-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/comment_attachment.rs,
  tests/crates/vlie-formatter-tests/tests/it/formatting.rs,
  tests/crates/vlie-formatter-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/splice.rs,
  tests/crates/vlie-formatter-tests/tests/it/range.rs]

The formatter MUST NOT drop or reorder a comment, including when range
formatting moves punctuation before a trailing comment.

## REQ-1422

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-format-document-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/comment_attachment.rs,
  tests/crates/vlie-formatter-tests/tests/it/formatting.rs,
  tests/crates/vlie-formatter-tests/tests/it/frontend_decisions.rs,
  tests/crates/vlie-formatter-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/range.rs,
  tests/crates/vlie-formatter-tests/tests/it/splice.rs]

The formatter MUST reproduce the text of every `ERROR` node region
verbatim.

## REQ-1424

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-format-document-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/formatting.rs,
  tests/crates/vlie-formatter-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/range.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_formatting.rs]

Range formatting MUST NOT return edits outside the requested syntactic
container unless expanding the range keeps a comment attached.

## REQ-1425

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-lsp-tests/tests/it/session.rs]

The LSP server MUST NOT use the CLI format cache.

## REQ-8200

- class: non-functional
- status: approved
- revised: 2026-12-20
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

The formatter SHOULD format one file in under 100 ms.

## REQ-8201

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a file's content hash and format-config hash match a cache entry
marked formatted, `vlie fmt` MUST skip formatting the file.

## REQ-8202

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/fmt_formats_recursively_respects_gitignore_and_supports_check_and_diff.json,
  tests/crates/vlie-ide-tests/tests/it/sweep.rs,
  tests/crates/vlied-tests/tests/it/fmt_engine.rs,
  tests/crates/vlied-tests/tests/it/format_cli_options_contract.rs]

`vlie fmt` MUST offer a `--check` mode and a `--diff` mode. A source
rewrite MUST use the atomic workspace writer with the expected content
hash and recovery, and refuse a file with unsaved editor changes.

## REQ-8203

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-format-document-tests/tests/it/ir_contract.rs,
  tests/crates/vlie-format-document-tests/tests/it/printer.rs,
  tests/crates/vlie-formatter-tests/tests/it/comment_attachment.rs,
  tests/crates/vlie-formatter-tests/tests/it/formatting.rs,
  tests/crates/vlie-formatter-tests/tests/it/properties.rs]

The formatter MUST preserve every comment, attaching each as a leading,
trailing, or dangling comment of its nearest meaningful node. Dangling
comments inside an empty delimiter pair MUST remain inside that pair.
Consecutive line comments MUST remain separate tokens, including when a
separator moves before a trailing comment.

## REQ-8206

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-formatter-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/range.rs,
  tests/crates/vlie-ide-tests/tests/it/edit_formatting.rs]

When asked to format a range, the formatter MUST expand the range to the
enclosing statement boundaries and return edits only for the expanded
range.

## REQ-8207

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-format-document-tests/tests/it/ir_contract.rs,
  tests/crates/vlie-format-document-tests/tests/it/printer.rs,
  tests/crates/vlie-format-document-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/formatting.rs]

When a group's flat width exceeds the remaining line width, the printer
MUST print the group in break mode.

## REQ-8208

- class: functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-formatter-tests/tests/it/formatting.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-project-tests/tests/it/project_format_cache_contract.rs,
  tests/crates/vlie-project-tests/tests/it/model_api/format.rs,
  tests/crates/vlied-tests/tests/it/fmt_engine.rs]

The formatter MUST read an indent style (tabs or spaces), an indent
width defaulting to 4, and a line width defaulting to 120 from the
`[format]` section of the project configuration. Whole-document
formatting MUST honor the resolved trailing-whitespace, final-newline
insertion and final-newline trimming properties, each defaulting to
true. Literal and recovery text MUST remain verbatim.

## REQ-8209

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The formatter MUST sort Java imports into the groups `java.*` and
`javax.*`, third-party, and project, separated by blank lines,
alphabetical within each group and with duplicates removed.

## REQ-8210

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The Java import group order MUST be configurable in the project
configuration.

## REQ-8211

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-formatter-tests/tests/it/formatting.rs,
  tests/crates/vlie-formatter-tests/tests/it/frontend_decisions.rs]

When a chained call does not fit on one line, the Java and Kotlin
formatters MUST break before each `.`.

## REQ-8212

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The formatter MUST sort Kotlin imports into the groups `kotlin.*` and
`kotlinx.*`, `java.*` and `javax.*`, third-party, and project, separated
by blank lines, alphabetical within each group with alias imports last.

## REQ-8213

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The Kotlin formatter MUST decide whether to use a star import from a
configurable threshold.

## REQ-8214

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation

A second `vlie fmt --check` run on an unchanged project of 10,000 files
SHOULD finish in under 500 ms.

## REQ-8215

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When the format configuration changes, the format cache MUST treat every
entry as stale.

## REQ-8216

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/commands/smoke/fmt_formats_recursively_respects_gitignore_and_supports_check_and_diff.json]

`vlie fmt --no-cache` MUST bypass the format cache.

## REQ-8217

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-format-document-tests/tests/it/ir_contract.rs,
  tests/crates/vlie-format-document-tests/tests/it/printer.rs,
  tests/crates/vlie-format-document-tests/tests/it/properties.rs,
  tests/crates/vlie-formatter-tests/tests/it/formatting.rs]

For a best-fitting element, the printer MUST try the variants from most
flat to least flat and print the first one that fits, counting queued
line suffixes at breaks, boundaries and end of file.
