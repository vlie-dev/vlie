---
id: SPC-0340
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-9972,
    REQ-9981,
    REQ-1420,
    REQ-1421,
    REQ-1422,
    REQ-1424,
    REQ-1425,
    REQ-3902,
    REQ-8142,
    REQ-8200,
    REQ-8201,
    REQ-8202,
    REQ-8203,
    REQ-8206,
    REQ-8207,
    REQ-8208,
    REQ-8209,
    REQ-8210,
    REQ-8211,
    REQ-8212,
    REQ-8213,
    REQ-8214,
    REQ-8215,
    REQ-8216,
    REQ-8217,
    REQ-9831,
    REQ-9859,
    REQ-9860,
    REQ-3313,
    REQ-3314,
    REQ-8872,
  ]
---

# Formatter (`vlie-formatter`)

## Status

| Aspect        | Current state                                                                                                                                                                                                                                                                                                                                                                                 |
| ------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Owning crates | `crates/syntax/vlie-format-document` (`ir.rs`, `printer.rs`, `lib.rs`), `crates/syntax/vlie-formatter` (`comments.rs`, `range.rs`, `splice.rs`, `imports.rs`, `cst.rs`, `cst/sequence.rs`, `cst/lists.rs`, `cst/chains.rs`, `java/`, `kotlin/`), `crates/ide/vlie-ide-edit`, `crates/app/vlie-lsp`, `crates/workspace/vlie-project-model/src/format.rs`, `crates/app/vlied-format/src/lib.rs` |

`vlie-formatter` implements per-file Java and Kotlin formatting outside
Salsa using a Biome-style `FormatElement` IR, lossless CST comment
attachment, and a language-agnostic greedy Wadler-Lindig printer. It
drives `vlie fmt`, `vlie-ide-edit` formatting and on-type indentation
wrappers, `vlie-lsp` formatting endpoints, and the normalization of
generated code-action edits and override stubs.

## Scope

LSP 3.18 wire definitions:
[textDocument/formatting](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_formatting),
[range and multiple-range formatting](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_rangeFormatting),
[textDocument/onTypeFormatting](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_onTypeFormatting),
[textDocument/willSaveWaitUntil](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_willSaveWaitUntil).

This specification defines Vlie's formatter architecture: the
`FormatElement` intermediate representation, lossless comment
attachment, the language-agnostic Wadler-Lindig printer, the Java and
Kotlin CST frontends, source-map range formatting, shared import-layout
ordering, `vlie-ide-edit` wrappers, `vlie fmt` CLI behavior, and
`vlie-lsp` formatting endpoints.

## Boundary

In a confined daemon worker, the formatter reads each resolved file for
editing through `Vfs::read_for_edit`, which authorizes the opened file
handle under the workspace grant (SPC-0140). The formatter sends each
workspace's changed files to `vlie-workspace-writes` with their original
decoded hashes and encodings. Its atomic transaction refuses a stale
file, an unsaved editor buffer, a symlink or a special file before
replacing sources, and records recovery data and rolls back on failure.
Explicit formatting is allowed on an uncommitted file. File, directory
and glob operands are examined and walked through authorized handles, so
a linked operand or glob prefix is refused. Configuration discovery,
owning-project discovery, `.gitignore` and `.editorconfig` traversal
stop at the attached workspace root. Confined workers refuse
`--changed-since` because it executes Git (`SPC-0755`).

- **Strictly outside Salsa (`SPC-0110`)**:
  `crates/syntax/vlie-formatter` depends only on `vlie-core`,
  `vlie-format-document`, `vlie-lexing`, `vlie-parser-java`,
  `vlie-parser-kotlin`, `vlie-syntax`, `vlie-syntax-kind`, `rowan`,
  `rustc-hash`, `smol_str`, `text-size`, and `thiserror`. It defines no
  Salsa queries and never stores `rowan` nodes across query boundaries.
- **CST input from a snapshot**: `vlie-ide-edit` builds the root from
  the tracked `vlie_parse_queries::queries::full_cst` result of a
  database snapshot and passes it to the formatter, a plain function.
  Formatting is not memoized as a tracked query, so `vlie lsp` formats
  the file again on each request and keeps no formatting cache in Salsa
  (`REQ-1425`). Formatting has no semantic information, so it makes no
  type-aware layout choices.
- **Language-agnostic printer
  (`crates/syntax/vlie-format-document/src/printer.rs`)**: The printer
  module contains no `SyntaxKind`, `Language::Java`, or
  `Language::Kotlin` imports or branches. It consumes only
  `FormatElement` trees and `LayoutOptions`, containing only indentation
  style, indentation width, and line width. The formatter derives these
  from its `FormatOptions`.
- **Rust-only formatter rules (`SPC-0330`)**: Starlark extensions do not
  drive the printer; syntax-specific rules live in `vlie-formatter` and
  document layout rules live in `vlie-format-document`.
- **Protocol-agnostic service boundary (`SPC-0220`, `REQ-8751`)**:
  `crates/ide/vlie-ide-edit/src/formatting.rs` wraps `vlie-formatter`
  over `SyntaxDocument` and byte ranges with zero LSP or CLI types.
  `vlie-lsp` never reads or writes any CLI format cache (`REQ-1425`).

## Behavior

### Document IR (`crates/syntax/vlie-format-document/src/ir.rs`)

Java and Kotlin frontends lower a lossless `rowan` CST into a tree of
`FormatElement` nodes (`size_of::<FormatElement>() <= 48`):

| Variant              | Semantics                                                                                                                                                                                |
| -------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `SourceText`         | Source token or comment text paired with its original byte `TextRange` for source-map emission                                                                                           |
| `Space`              | Single ASCII space suppressed before line breaks                                                                                                                                         |
| `Line(LineMode)`     | `Soft` (empty flat / newline broken), `SoftOrSpace` (space flat / newline broken), `Hard`, or `Empty`                                                                                    |
| `Group`              | Prints flat when flat width fits remaining line width, else breaks (`REQ-8207`); supports `expand`                                                                                       |
| `Indent`             | Increases indentation depth by one level for line breaks inside its content                                                                                                              |
| `BestFitting`        | Ordered variants from flattest to least flat; prints the first variant that fits (`REQ-8217`)                                                                                            |
| `LineSuffix`         | Deferred trailing comment, flushed immediately before the next hard/empty break. A line comment ends its line; an `inline` block comment takes its width in the line and forces no break |
| `LineSuffixBoundary` | Flushes queued `LineSuffix` elements onto a line break when non-empty; no-op otherwise                                                                                                   |
| `NoBreak`            | Drops the space or line break before the next text                                                                                                                                       |
| `Verbatim`           | Source slice reproduced byte-for-byte without reflowing whitespace (`ERROR`, multi-line literals)                                                                                        |
| `List`               | Ordered sequence of child elements                                                                                                                                                       |

### Language-agnostic Wadler-Lindig printer (`crates/syntax/vlie-format-document/src/printer.rs`)

`printer::print(root: &FormatElement, options: &LayoutOptions) -> Printed`
renders the IR iteratively on an explicit work stack without recursion
limits:

- `LayoutOptions` configures `indent_style` (`IndentStyle::Spaces` or
  `IndentStyle::Tabs`), `indent_width` (default `4`), and `line_width`
  (default `120`). Whole-document boolean settings in the formatter
  `FormatOptions` control `trim_trailing_whitespace`,
  `insert_final_newline`, and `trim_final_newlines` (all default true).
- Greedy flat-width measurement (`fits`) checks each `Group` against
  remaining line width together with its same-line continuation
  (`REQ-8207`).
- `BestFitting` tries variants from flattest to least flat. It measures
  each line of a candidate and the same-line continuation after it,
  including queued suffixes, and falls back to the final variant
  (`REQ-8217`). A choice inside a layout that fits takes its first
  variant without another measurement.
- A space goes between two source texts that would read as another token
  when the layout puts nothing between them: two words, two equal
  operator characters, a quote after a quote, `/` before `*`. Texts that
  touch in the source stay together, except two signs. The space counts
  in the width.
- Printing takes time linear in the document: each element is written
  once, a group is measured up to the line width, and whether an element
  holds a hard break is looked up once. Only a `BestFitting` whose first
  variant doesn't fit is measured again inside, once per level of
  nesting.
- Parent layouts share nested `BestFitting` alternatives through an
  immutable `Arc<[FormatElement]>`. Reusing an argument in multiple
  layouts avoids copying its nested choices recursively.
- `LineSuffix` entries queue in FIFO order and flush right before the
  next real break (`Hard`, `Empty`, broken `Soft`/`SoftOrSpace`,
  `LineSuffixBoundary`, or EOF). Each additional suffix starts a new
  line at its own indentation. A `BestFitting` candidate that would
  print text other than `,` or `;` ahead of an unflushed suffix does not
  fit. The printer measures the queued text, including its leading
  space, against the line width at each flush (`REQ-8217`).
- Each emitted `SourceText` or `Verbatim` element contributes a pair of
  `SourceMapEntry` points for its start and end. `Printed::source_map`
  orders the pairs by source offset. Output offsets can decrease when a
  queued comment prints after a comma or semicolon that followed it in
  the source.

### Lossless comment attachment (`crates/syntax/vlie-formatter/src/comments.rs`)

`Comments::from_root` walks the CST token stream once, records where the
tokens stand, and uses token ancestry to attach each `LINE_COMMENT`,
`BLOCK_COMMENT`, and `DOC_COMMENT` outside verbatim subtrees. Comments
can be leading, trailing (`LineSuffix` for end-of-line comments,
`Inline`, or `OwnLine`), or dangling in empty containers (`{}`, `()`,
`[]`, `<>`, or comment-only files) (`REQ-1421`, `REQ-8203`). Each empty
delimiter pair anchors its own run of dangling comments to its closing
token, even when multiple pairs share a node.

- Comments stay in exact original relative order across all positions.
- Nodes and tokens without leading or trailing comments emit their IR
  element directly. Only attached comments require a surrounding list.
- A comment on its own line keeps a line break on each side, even
  between tokens of one declaration. An inline block comment stays
  beside its following token when a list wraps before the comment.
- A block comment before `,`, `;`, `)` or `]` belongs to what the
  punctuation follows, so the punctuation prints after it.
- Commas and semicolons can print before a pending suffix. A semicolon
  with a comment of its own on its line stays behind the suffix. A
  comment that belongs to the next statement isn't its own. Binary
  expressions and call chains emit their final trailing comments outside
  the group so that moving a separator leaves the group's layout
  unchanged. Operators, member access dots and negated Kotlin keywords
  keep trailing line comments before the following token. A trailing
  comment on an opening parenthesis keeps a single block-like argument
  on the next line.
- A final line break already present in a verbatim slice satisfies the
  document's final break. A file whose last token would take in a line
  break after it keeps its original ending, without a newline. The lexer
  of the language decides this: an unclosed comment, nested ones in
  Kotlin included, a text block that ends in an escaped quote, or an
  unclosed Kotlin string.
- Intentional single blank lines between declarations, statements, and
  comment blocks are preserved while collapsing excess blank lines.

### Java and Kotlin frontends (`crates/syntax/vlie-formatter/src/java/`, `kotlin/`)

The document IR and printer are public components of
`vlie-format-document`, a dependency of the formatter, which uses them
to render each lowered CST. The comment attachment index, CST token
traversal, parser selection, and lowering helpers are internal to the
formatter. Both frontends implement the `Frontend` trait
(`cst/sequence.rs`) and lay out every list of siblings through one of
its two functions: `push_sequence` puts elements beside each other and
`push_items` one per line. `cst/lists.rs` builds brace bodies, delimited
lists and argument lists on them, and `cst/chains.rs` operator chains,
call chains and `else if` ladders. A frontend supplies the gap between
two siblings.

A leading byte order mark stays at byte zero, outside declaration
spacing and comment attachment. The formatter retains its source span
even when the parser wraps it in an `ERROR` node.

- **Idempotency (`REQ-1420`)**: Both frontends produce canonical layouts
  so `format(format(x)) == format(x)`.
- The printer keeps tokens separate when removing whitespace would
  change tokenization. For example, `- -x` retains the space between the
  two negations, `1.0.. .5` the space after the range operator, and
  `@[First Second]` the space between the annotations. Two texts that
  the source keeps apart also stay apart where an operator of either
  language could be split between them, as in `a(); ;`, because Kotlin
  reads `;;` as one token, or `String? .orEmpty()`. A stray `>` stays
  apart from the `>` before it, because Java reads `>>` as one token.
  Texts that touch in the source, as in `for (;;)`, stay together.
- Explicit type arguments stay against the name after them, as in
  `String.<T>valueOf(1)` and `new <T>A()`. A Kotlin `super<A>` holds no
  spaces, and `catch` stands apart from its parenthesis.
- Java keeps the three tokens of the contextual modifier `non-sealed`
  adjacent. Array dimension annotations are separated from both their
  preceding type or dimension and their following brackets by spaces, in
  declared array types, declarator suffixes and array creation
  expressions. Unannotated adjacent dimensions remain tight.
- Kotlin spaces the colon on both sides in supertype and constructor
  delegation lists and only after the colon in type annotations.
  Destructuring declarations keep their original parentheses or brackets
  and break inside them when the list wraps.
- Kotlin preserves line breaks between expression annotations and their
  targets. A newline lets the annotation cover the whole expression,
  while an inline annotation binds to the postfix expression. The
  annotations and the `suspend` of a type stay on its line, in front of
  its parenthesis and one space apart from it, because `@A(T) -> S`
  would read `(T)` as the arguments of `@A`. Unbound callable references
  keep a space after an assignment or arrow (`val c = ::println`,
  `1 -> ::foo`). Bound references such as `String::length` stay tight.
- Java and Kotlin enum entries share a line when they fit. Entries with
  comments or class bodies and lists that exceed the available width
  break after each comma. A blank line separates the entries from
  subsequent members. Kotlin entries can own their trailing comma or
  semicolon. An entry list with an `ERROR` region prints as the source
  has it, from its first entry to its last comma or semicolon.
- The Kotlin frontend accepts both `Language::Kotlin` and
  `Language::KotlinScript`.
- Neighboring recovery nodes print as one verbatim span at every level
  of a file, including intervening comments and whitespace. This keeps
  script expressions intact when the declaration parser recovers one
  token at a time (`SPC-0215`), and no line break can split a malformed
  string.
- A Kotlin parameter list with an error at the list or parameter level
  prints as its source text. Reflowing that text can change which
  declarations belong to an unfinished parameter list.
- **Verbatim recovery (`REQ-1422`)**: Every `SyntaxKind::ERROR` region
  in Java, Kotlin, and Kotlin script prints byte-identical. A region
  that recovery places inside a brace body ahead of its `{` stays ahead
  of it. Beside its neighbors a region keeps what the source has there:
  nothing, a space or a line break. In a Kotlin body a line break would
  otherwise make it a statement of its own. Among Java statements and
  members a region starts on its own line unless it touches the text
  before it. A `when` entry without its `->` keeps the line break
  between its condition and the code below. Code after a syntax error is
  laid out as parser recovery shapes it. `SyntaxKind::ERROR` subtrees,
  Java text blocks (`TEXT_BLOCK`), multi-line string literals, and
  Kotlin string templates (`KT_STRING_TEMPLATE_EXPR`) emit via
  `FormatElement::Verbatim` with internal whitespace untouched.
- **Unfinished code**: A list or condition without its closing `)`, `]`
  or `>` prints as the source has it, because where it ends depends on
  its line breaks. This also holds for a link of an operator chain, a
  call chain or an `else if` ladder: the layout of the chain stops
  there. A body without its `}` is laid out as far as it goes, and what
  recovery puts behind a closing `}` prints behind it. A `do` without
  its `while` or its braces keeps the line breaks between the statements
  that it takes in. A string or character literal without its closing
  quote ends its line, so no later token moves into it. What follows a
  text block opener on its line stays there.
- Left-nested binary chains, call/member chains, and `if`/`else if`
  ladders lower iteratively with a bounded depth fallback
  (`MAX_FORMAT_DEPTH = 256`). The 100 ms budget for a 1,000-line Java or
  Kotlin file covers parsing, lowering and printing.
  `cargo run --release -p vlie-bench -- bench format` measures it
  locally, including a range request at the middle of the file; the
  nightly LSP gate measures full-document formatting on a corpus file of
  up to 1,000 lines (`REQ-3902`, `REQ-8200`, `SPC-0830`).
- **Chained calls (`REQ-8211`)**: Multi-dot call chains (`a.b().c()`,
  `a.b()?.c()`) wrap suffixes in a group that breaks before each `.` or
  `?.` when exceeding line width.
- **Kotlin ASI safety**: Kotlin binary chains break before newline-safe
  operators (`&&`, `||`, `?:`, `as`, `as?`) and after
  arithmetic/comparison operators so newlines never split one expression
  into two statements; labels (`name@`, `return@foo`) keep `@` adjacency
  intact.
- **Shared import layout
  (`crates/syntax/vlie-formatter/src/imports.rs`)**: Defines
  `ImportKind` (`Module`, `Type`, `Static`), `ImportKey`, and
  `ImportLayout`, which `FormatOptions::imports` carries and the
  `static_imports` and `alias_imports` settings set (`SPC-0770`). Java
  orders `[Module, Type, Static]` sections by default and
  `[Module, Static, Type]` under `static_imports = "first"`; Kotlin
  sorts all imports in one path-ordered section by default and puts
  aliased imports in a trailing section under `alias_imports = "last"`.
  Sections are separated by a blank line, and paths and aliases order
  imports within a section.
  `crates/ide/vlie-ide-edit/src/imports.rs::ImportBlock` delegates
  comparison, section boundaries, and statement rendering to
  `ImportLayout`. The formatter prints imports in source order and only
  keeps or normalizes the blank lines between them, so it never reorders
  a block that organize imports ordered.

### Settings resolution (`crates/workspace/vlie-project-model/src/format.rs`, `REQ-3313`, `REQ-3314`, `REQ-8872`)

`vlie-formatter` receives plain `FormatOptions` and reads no
configuration.
`vlie_sync_dispatch::FormatConfigs::resolve(language, path, editor)`
produces them for one file from the built-in defaults, the editor's
request options, `.editorconfig`, `.vlie.toml` `[format]`, and the
file's language table, in that increasing order of precedence
(`SPC-0770` defines the layers and keys). `vlie fmt` and `vlie-lsp` both
call it, so `vlie fmt`, `textDocument/formatting`,
`textDocument/rangeFormatting`, `textDocument/rangesFormatting`,
`textDocument/onTypeFormatting`, and `textDocument/willSaveWaitUntil`
give a file the same settings whenever the project sets them: the
nearest `.vlie.toml` is found per file (after `.` and `..` components
are removed), with user configuration fallback.
`vlie fmt --config <PATH>` selects one file for all targets.
`vlie check`, `vlie fix`, and `vlie refactor` with `--config <PATH>` use
the same explicit selection for generated edits. In any workspace folder
and before indexing ends, resolution runs on the LSP request worker.
`.kts` scripts take the Kotlin settings. The import placements travel in
the same options, so every import edit orders a file's imports by the
layout its selected configuration sets, including the files a file move
edits: `vlie-lsp` captures a `FormatConfigs` clone and resolves a layout
on the worker and only for a file whose imports the move edits. The
script host obtains these options from its embedding `Analysis` and uses
`ImportBlock` for the transform edit set, including its consolidated
import edits (SPC-0350). `tx.format` formats the staged source through
`vlie_ide_edit::formatting::format_text`, using the same resolved
options, and returns it in the merged edit set. Generated code-action
edits (`quickfix` code actions, add-import, organize imports, Fix all,
and completion imports) follow the same resolved settings: `vlie-lsp`
resolves them for the target file and passes them to
`compute_code_action` and `import_transaction`, which keep formatting
configuration file reads in `vlie-lsp`.

Whole-document formatting applies the three common whitespace settings
after canonical layout. All default to true. False
`trim_trailing_whitespace` retains source spaces and tabs at retained
line endings, including whitespace-only lines. Gaps after mapped texts
pair logical source and printed line endings from left to right. Gaps
containing anything beyond spaces, tabs, CR, and LF supply no retained
trivia. When blank lines collapse, the first retained blank line
supplies its trivia. Leading and EOF trivia, including files with no
mapped text, follow the same policy. EOF uses the greatest mapped source
and output offsets independently, including a comment moved past the
final source token. True `insert_final_newline` supplies the final
newline for a nonempty complete document; false preserves its absence.
False `trim_final_newlines` preserves the count of existing final
newlines; true keeps at most one. CRLF, CR and LF each count as one
logical line ending; layout line endings print as LF, including retained
EOF endings. These settings are independent. Literal, comment and
recovery spans remain byte-identical, and EOF inside an unfinished token
is preserved. The source map accounts for retained trivia. Range and
on-type formatting and generated replacement edits use canonical scoped
layout; whole-file formatting, including explicitly formatted staged
source and created files, applies the whitespace policy.

The project cache publishes parsed sections per configuration path only
after verifying their file generation, with file reads and parsing
outside cache locks and observers invoked after publication. Unrelated
paths can load concurrently. The LSP warning registry uses the
publication observation order to discard callbacks delivered after a
newer observation of the same path; the CLI collects warnings for
current entries (`SPC-0770`).

### Range formatting and line indentation (`crates/syntax/vlie-formatter/src/range.rs`)

- **`format_range` (`REQ-1424`, `REQ-8206`)** formats the full CST and
  expands the selection to enclosing statement or declaration
  boundaries, including attached leading and same-line trailing comments
  and leading indentation. Inside a block or body, it selects only the
  covered siblings. Neighboring recovery nodes are one sibling. A
  request in blank space selects the declaration after it, and after the
  last declaration nothing. At a token boundary, a cursor selects the
  token on its right, or the sole token at the end of the file. A
  request for the whole file, or in a file that holds only comments,
  formats the file. The replacement spans the earliest output start
  through the latest output end of all selected tokens and comments. If
  punctuation moves before a trailing comment, the edit includes the
  original punctuation and keeps following code outside the comment. An
  unchanged selection returns `None`, as does one with text that has no
  entry of its own in the source map, a missing covering node, or a
  replacement boundary inside a UTF-8 character: an edit never drops
  source text. A range request pays whole-file print time; the edit is
  trimmed through the source map and reaches past the expanded span only
  to replace punctuation that moves before a trailing comment
  (`tests/crates/vlie-formatter-tests/tests/it/range.rs`,
  `tests/crates/vlie-formatter-tests/tests/fixtures/range/`).
- **`splice::format_splices` (`REQ-8359`, `REQ-1442`)** prints a spliced
  tree once and returns one edit per `SplicedRegion`. An edit for an
  inserted or replaced region covers exactly its text: the layout inside
  it, with each line rebased from the printed indentation onto the
  indentation the file has there, blank lines left empty, and the
  separator on a side of an insertion that had no whitespace. Existing
  whitespace beside a region stays. An edit for a deletion keeps one of
  the two whitespace runs the deletion brought together, or takes the
  printed separator when neither breaks a line. A deletion inside an
  `ERROR` subtree or a Kotlin string template has no edit, as has one
  the source map can't separate from its neighbors. Inserted line breaks
  follow the file's line endings. Mapped source text is copied in
  printed order with its original bytes, so mixed line endings in
  literals, comments, and recovery regions survive the splice. A region
  whose tokens the source map can't isolate, as inside verbatim output,
  has no edit, nor has a range that lies outside the text or starts or
  ends inside a character.
- **`line_indentation` (`REQ-9860`, `REQ-9972`)**: Computes the
  formatter's target indentation string for the line containing `offset`
  (formatting directly for non-empty lines and using an in-memory
  line-comment probe for blank lines), returning `None` inside `ERROR`
  recovery regions so `vlie_ide_edit::on_type::indent_edit` falls back
  cleanly to open-bracket depth. It looks up the first non-whitespace
  source offset in the source map, using the next mapped endpoint when
  that offset falls within a multiline span. The on-type caller leaves
  lines starting inside literals or comments untouched.

### CLI (`vlie fmt`) and service/LSP integration

- **`vlie fmt` (`crates/app/vlied-format/src/lib.rs`,
  `crates/app/vlied/src/command.rs`)**: Resolves each file's settings
  from the nearest `.vlie.toml` or user configuration (or the explicit
  `--config` file for the run) and `.editorconfig`, resolves standard
  input against `--stdin-filepath` when given (the path need not exist,
  and its extension names the language) and otherwise as a file of the
  `--language` in the working directory, and formats files, directories
  or quoted globs (default `.`, `REQ-8852`, `REQ-8861`) with the source
  encoding registered by each project's workspace bootstrap (`REQ-8723`,
  `SPC-0140`, `SPC-0750`), or reads stdin with `--stdin` and
  `--language <java|kotlin>` or `--stdin-filepath <PATH>` (`REQ-8851`).
  Supports `--check`, `--diff` (unified diff output with three lines of
  context, `REQ-8202`), `--no-cache` (`vlie fmt` keeps no format cache,
  so every run formats every target, `REQ-8216`),
  `--changed-since <REF>` (trusted workspace Git scope from the merge
  base to HEAD, `SPC-0150`, `REQ-8854`), and `--organize-imports`, which
  organizes each file's imports before formatting it and so loads the
  classpath and analyzes each file (`SPC-0750`, `SPC-0370`, `REQ-9931`).
  It leaves a file with partial or capped analysis unchanged. The
  command exits `0` (clean/formatted), `1` (`--check` found unformatted
  files), or `2` (usage, I/O, or git error, `REQ-3203`).
- **Service layer (`crates/ide/vlie-ide-edit/src/formatting.rs`,
  `on_type.rs`, `fixes.rs`)**: Exposes `format` and `format_range` over
  `SyntaxDocument` (`REQ-8751`), backs `on_type::indent_edit` with
  `vlie_formatter::line_indentation` (`REQ-9860`, keeping `REQ-9972`
  guards inside literals/comments and non-leading `}`), and normalizes
  generated code-action edits (`SPC-0370`) and completion's override
  stubs (`SPC-0300`) through `vlie-formatter`. On-type and full
  formatting use the same `FormatOptions`, including the client's
  `tabSize` when measuring lines indented with tabs.
- **LSP server (`crates/app/vlie-lsp/src/formatting.rs`,
  `registration.rs`, `server.rs`, `workspace.rs`)**:

| LSP request                      | Advertised capability                                                                  | Behavior                                                                                                                                                                                                                                                                        |
| -------------------------------- | -------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `textDocument/formatting`        | Advertised at `Lexical` (`documentFormattingProvider: true`)                           | Formats workspace documents via `vlie_ide_edit::format` using the resolved per-file settings, with LSP `FormattingOptions` (`tabSize`, `insertSpaces`, optional whitespace fields) filling what neither `.vlie.toml` nor `.editorconfig` sets; returns `null` for library files |
| `textDocument/rangeFormatting`   | Advertised at `Lexical` (`documentRangeFormattingProvider: {"rangesSupport": true}`)   | Formats the enclosing container via `vlie_ide_edit::format_range`; returns `null` for library files                                                                                                                                                                             |
| `textDocument/rangesFormatting`  | Advertised via `documentRangeFormattingProvider.rangesSupport: true` (`REQ-9859`)      | `vlie_ide_edit::formatting::format_ranges` prints once and merges overlapping statement spans before slicing disjoint edits                                                                                                                                                     |
| `textDocument/onTypeFormatting`  | Advertised at `Lexical` (`firstTriggerCharacter: "\n"`, `moreTriggerCharacter: ["}"]`) | Runs `vlie_ide_edit::on_type::indent_edit` backed by `vlie_formatter::line_indentation` (`REQ-9860`, `REQ-9972`); returns `null` for library files                                                                                                                              |
| `textDocument/willSaveWaitUntil` | Advertised (`textDocumentSync.willSaveWaitUntil: true`)                                | Formats workspace documents via `vlie_ide_edit::format` with the resolved per-file settings and no editor options when `vlie.formatOnSave` is `true` (`REQ-9831`); returns `null` when `false` (default)                                                                        |

## Testing

The document companion `tests/crates/vlie-format-document-tests/` tests
construction and rendering in memory. Generated document encoder
properties compare exact text, byte spans, width boundaries, and
source-order mappings after suffix movement. The formatter companion
`tests/crates/vlie-formatter-tests/` tests the public source, import,
range, splice and indentation APIs, including the output and source maps
of comment attachment. Pairwise import comparisons check section
precedence and path order under every placement policy. Document tests
check restoration of break indentation after suffixes at different
depths, in both indentation styles. Generated-source properties guard
idempotence, tokens and comment preservation, disjoint range isolation,
and exact splice boundaries. Small exact-layout and range tests exercise
individual decisions, including mixed CRLF and bare CR member separators
and multiline variants with an empty first line. Fixture pairs guard
full-file and range rendering. The formatter reads no project
configuration or disk state.

## Failure paths

`vlie fmt` reports a warning once for each workspace configuration file
it reads that contains a user-only `[daemon]` table (`SPC-0770`). The
language server gives the same warning for per-document formatting and
import layout, sharing the notice with root configuration loading.

- Unsupported languages return `FormatError::UnsupportedLanguage`, whose
  message names the language and the supported ones.
- Malformed syntax trees keep every `ERROR` subtree verbatim
  (`REQ-1422`). Code after a syntax error is laid out as parser recovery
  shapes it.
- Read-only library documents return `None` (`null` in LSP) across all
  formatting endpoints.
- A malformed `.vlie.toml` (including an invalid `[format]` value) makes
  `vlie fmt` exit `2` before it writes that file; `vlie lsp` logs a
  warning and formats that file as if `.vlie.toml` set nothing until the
  file is fixed.
- Invalid `vlie fmt` arguments, missing paths, unreadable files, or
  failed `git` lookups print an error on stderr and exit with status `2`
  (`REQ-3203`). The CLI prints the error context and each underlying
  cause once.
