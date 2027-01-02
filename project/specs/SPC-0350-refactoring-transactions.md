---
id: SPC-0350
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-1435,
    REQ-1436,
    REQ-1437,
    REQ-1438,
    REQ-1439,
    REQ-1440,
    REQ-1441,
    REQ-1442,
    REQ-8359,
    REQ-8755,
    REQ-8761,
    REQ-6047,
    REQ-6048,
    REQ-0640,
    REQ-0641,
    REQ-0642,
    REQ-0643,
    REQ-0644,
    REQ-0645,
    REQ-0646,
    REQ-0647,
    REQ-0648,
    REQ-0649,
    REQ-0650,
    REQ-0651,
    REQ-0652,
    REQ-0653,
    REQ-0654,
    REQ-0655,
    REQ-0656,
    REQ-0657,
    REQ-0667,
    REQ-0677,
  ]
---

# Refactoring transactions (`vlie_ide_edit::transaction`)

## Status

| Aspect         | Current state                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| -------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | **Implemented** — `RefactoringTransaction`, syntax-only validation, `admit` (`AdmitError`, `RefusedOrigin`), `vlie_lsp_session::edits::to_workspace_edit`, the shared atomic disk writer (`vlie_workspace_writes::write`), host-layer conversion and unified-diff preview (`vlied_edit_commands::transaction`), and `vlied_edit_commands::refactor` (`vlie refactor`) serve rename, `quickfix` code actions, import edits, file moves, completion imports, and CLI range refactorings. The script host merges and validates its edit sets in the same transaction type, runs the semantic gate (`SemanticGate::validate_for_write_with_trial` and `SemanticGate::check_delta_with_trial`) for returned transform edit sets and `verify = "no_new_errors"` staging evaluations in the workspace write turn, and coordinates split editor/disk staging commits (`vlied_script_commands::script::transaction`, `vlie_lsp::session`).                                                                                                                                 |
| Owning crates  | `crates/ide/vlie-ide-edit/src/transaction.rs` (transaction data model, builder, validation, `admit`, `apply`), `crates/ide/vlie-ide-edit/src/transaction/file_edits.rs` (`FileEdits`), `crates/ide/vlie-ide-edit/src/transaction/splice.rs` (`Splice`, `splice`, `create`), `crates/app/vlie-lsp-session/src/edits.rs` (`EditContext`, `to_workspace_edit`), `crates/ext/vlie-script-execution/src/{merge,semantic}.rs` (script edit-set union and semantic gate), `crates/workspace/vlie-workspace-writes/src/write.rs` (atomic disk writer, git dirty query, `restore`, `discard`), `crates/app/vlied-edit-commands/src/transaction.rs` (`write_batch`, `to_write_batch_with_reader`, `render_unified_diff`), `crates/app/vlied-edit-commands/src/editor_session.rs` (the unsaved-buffer query), `crates/app/vlied-edit-commands/src/refactor.rs` (`vlie refactor` preview and `--apply`), `crates/app/vlied-script-commands/src/script/transaction/editor.rs` (split commits), `crates/app/vlie-lsp-session/src/session/commit.rs` (versioned editor requests) |

## Scope

This specification defines `RefactoringTransaction`: the single,
protocol-agnostic atomic edit unit returned by every code-modifying
service operation (rename, `quickfix` code actions, source actions, file
moves, and completion auto-imports) and script edit set, its syntax-only
validation contract, the `admit` check a writer on disk passes, its
conversion to LSP `WorkspaceEdit`, the shared atomic disk writer
(`vlie_workspace_writes::write`) with backup/restore recovery, and the
host-layer conversion and unified-diff preview
(`vlied_edit_commands::transaction`), and split editor/disk commits
(`vlied_script_commands::script::transaction`, `vlie_lsp::session`).
Semantic conflict checks belong to each refactoring producer (such as
rename in `SPC-0360`). The script host validates the semantics of merged
edits in the workspace's write turn. Transform file-selection
preconditions belong to the script host (`SPC-0330`).

The CLI consumer `vlie rename` renders the validated transaction as a
unified diff by default. With `--apply`, it validates and admits the
transaction, converts it with the workspace disk reader's source
encodings, and submits the owned batch through
`vlied_edit_commands::transaction::write_batch`, including the
unsaved-buffer check.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Pipeline

```mermaid
flowchart LR
 Prod["Producer (rename, fixes, imports, file_moves, completion)"] --> Tx["RefactoringTransaction (FileId + ContentHash, Salsa-free)"]
 Script["Script edit set"] --> Tx
 Tx --> Val["RefactoringTransaction::validate(db)"]
 Val -->|"Ok(validated)"| Lsp["vlie_lsp::edits::to_workspace_edit(db, tx, cx)"]
 Val -->|"Ok(validated)"| Host["Script host transaction"]
 Host -->|"Returned transform or verify=no_new_errors: write turn of CLI, retained session, editor or copy"| Gate["SemanticGate (validate_for_write_with_trial / check_delta_with_trial)"]
 Host -->|"Staging (parse_ok / none): selected verification and admission"| Preview
 Gate -->|"Admitted physical transaction / zero introduced errors"| Preview["CLI diff or atomic writer"]
 Gate -->|"New error"| Err
 Val -->|"Ok(validated)"| Admit["vlie_ide_edit::transaction::admit(db, tx)"]
 Val -->|"Err(TransactionError)"| Err["Refuse whole edit (no partial edits)"]
 Lsp --> Client["LSP client applies WorkspaceEdit & sends didChange"]
 Admit -->|"Ok(())"| Cli["vlied_edit_commands::transaction::write_batch (rename, refactor and fix --apply)"]
 Admit -->|"Err(AdmitError)"| Err
```

### Script edit-set merge

The Starlark host (`vlie-script`) stages the transaction of each
primitive against one snapshot and retains its producing call's name.
Contained edits of one primitive are absorbed by the enclosing edit.
Edits from separate calls are unioned per file. Any overlap, including
identical ranges or insertions at the same offset, refuses the entire
set with both call names and the file and line. Competing moves of one
file are also refused. Creates and deletes join the same edit set, and
validation rejects duplicate or conflicting file operations. Insertions
at either boundary of a replacement are allowed.

Disjoint edits in an existing import block are consolidated into a
single replacement and ordered with `ImportBlock::organize` using the
file's format settings, preserving the service's comment handling and
the file's CRLF or LF line endings. The host organizes and formats
selected files after unioning other staged edits, preserving CRLF line
endings across edits, imports, and formatting. The original, staged, and
semantic-gate analyses share the script's formatter configuration
resolver, including an explicit configuration passed to the command. It
validates the resulting transaction with
`RefactoringTransaction::validate_with_syntax` and checks file origins
with `admit`. The default `validate` enables the syntax check. Each
primitive's semantic checks consult the original snapshot. Staged
evaluations and the CLI refuse requests for another pass (SPC-0330).

### Script semantic gate

The script host's `SemanticGate` (`validate_for_write_with_trial` for
returned transform edit sets and `check_delta_with_trial` for
`verify = "no_new_errors"` staging evaluations) checks for error-level
diagnostics introduced in edited, created, or dependent source files
(`REQ-0643`, `REQ-0652`, `REQ-6221`). The gate validates and reads
before-state diagnostics from the immutable workspace revision the
script read, using its warm query memos. Only its changed trial inputs
use an `AnalysisDraft`. An empty, unchanged, or inadmissible transaction
creates none. The run finishes evaluation and releases its snapshot
before the writer validates admission at that revision:

- **A script's own workspace** (`run` and `eval`). The writer validates
  the revision under the lock used to apply disk changes. A disk change
  between evaluation and admission retries a returned transform on the
  current revision, or ends a staging evaluation with `conflict`.
- **The daemon's retained command session** (`vlie_eval`). The call
  holds the session from its disk refresh until the gate ends. Changes
  on disk are applied before the next call, and calls on the same root
  wait for the turn.
- **An attached editor's workspace** (`vlie_eval`).
  `ServerState::gate_turn` validates that the workspace still stands at
  the script's revision (`SPC-0260`). Otherwise a returned transform
  starts again on an independent copy, and a staging evaluation ends
  with `conflict`.
- **An independent copy of the editor's workspace**, which a run reads
  after its first snapshot was cancelled and for the text on disk. The
  gate constructs its trial inputs in the same manner.

Admission turns on one workspace are serialized. The gate uses at most
one draft of the trial state. The trial texts never enter the editor or
command workspace's database. Other live snapshots retain their input
revision and warm query answers. A panic or cancellation discards the
draft with its proposed texts. The command may commit only after the
actual transaction is admitted and validated against the current
sources.

A gate analyzes on its own thread and on the batch workers that are free
(SPC-0755).

A read or `tx.check` after `tx` staging (SPC-0330) takes the same
revision-validated turn for one call at a time. The staged texts belong
to an independent draft, and the script retains that draft for all reads
of the same proposed source state. An unchanged transaction reads the
workspace itself. The draft is replaced when the proposed source texts
change and can pass to the final semantic gate (`REQ-0668`, `REQ-6221`).
Explicit overlays that describe the same source state reuse it. Distinct
overlays retain their own isolated state for repeated diagnostics while
the underlying staged state remains the same.
`ServerState::staged_read_turn` admits that read on an attached editor's
workspace. A staging evaluation whose revision moved before the turn
ends with `conflict`. Other work keeps its original revision and runs
without interruption.

A host call that reads staged state takes one turn, and so do completing
the diagnostics of a result and showing each returned declaration
(SPC-0330). The staged edits stay until the result is rendered and
completed. The file table gives an id out once, so each draft of a run
gives a created or renamed file the id its first draft gave it, and the
run's handles on that file resolve in later turns. The turn records and
looks up those ids by native filesystem paths, converting the logical
paths of temporary sources before looking them up in the VFS.

Staging evaluations use the selected `verify` option described in
SPC-0330; under `verify = "no_new_errors"`,
`SemanticGate::check_delta_with_trial` runs before `dry_run` returns or
`commit` writes, returning `diagnostics_delta: {fixed, introduced}` in
CLI JSON shape and rolling back with status `rolled_back` and zero
writes when any new error-level diagnostic appears. A packaged
transform's returned edit set passes this gate as well. Its diff and
write batch are made from the admitted transaction inside the turn, and
`commit` calls the writer after the turn, which refuses a target that
changed on disk. A change of the workspace before the turn ends it with
a conflict in place of the retries above.

The gate validates the transaction and its origins again, verifies that
every created path's canonicalized target stays inside the canonical
workspace root (blocking symlink escapes), normalizes compilation views
to their physical files, and computes each resulting text from the
original text and the merged edits. It calls `dependent_files`
(SPC-0220) with each file's before and after text, including added and
removed declarations. A move supplies a deletion and an addition at the
new path. When the search reports a reason it cannot bound the
dependents, the checked set includes every workspace file. Otherwise the
set includes its result and every touched file, including every
compilation view.

The gate analyzes that set in the warm workspace before the edit and in
an independent draft with the proposed texts installed as temporary VFS
overlays via `stage_temporary_sources`. When the final staged read
already holds exactly those physical source inputs, the gate reuses its
private draft and query memos. Created files join the draft's workspace
with the source-root placement and compilation views of their paths; a
proposed file outside the scanned roots is included in the trial as
well, placed beside the nearest built source (SPC-0150). The gate
analyzes every created file, and excludes deleted files from the second
analysis. The trial database, source placement, membership, and private
file table are dropped on return or unwind (SPC-0150). The on-disk files
and any original overlays retain their text.

Both analyses use the configured diagnostic levels and the normal source
diagnostic pipeline. A partial or capped analysis refuses the
transaction because the gate cannot establish its validity. Diagnostics
of severity `Error` match only within the same file and compilation view
when their code, message, enclosing declaration, and ordinal among equal
code/message pairs in that declaration match. The enclosing declaration
comes from the full Java or Kotlin CST. Its name token, or first
non-trivia token for an unnamed declaration, is mapped through the edits
so changes to preceding text and renames preserve its identity. If a
replacement consumes the anchor, the gate matches the path of
declaration kinds, names, parameter lists, intervening syntax scopes,
and equal sibling ordinals. Diagnostics outside declarations belong to
the file. The diagnostic's own range is used for ordering and reporting.
Each baseline identity matches at most one finding.

Unmatched baseline errors (deduplicated across compilation views of the
same physical file) give the `fixed` count, and unmatched post-edit
errors are rendered while the trial revision is active in the CLI's JSON
diagnostic shape (merging compilation views and attaching `quickfix`
code actions) to form `diagnostics_delta: {fixed, introduced}`. For a
returned transform, `SemanticGate::validate` refuses the entire
transaction when any unmatched error appears, listing the new errors
with their paths, positions, codes and messages. For
`verify = "no_new_errors"`, any introduced error sets `tx.status` to
`rolled_back` with `ok: false` and prevents `commit` from writing any
file; when `introduced` is empty, `dry_run` returns `dry_run` and
`commit` proceeds to the atomic disk writer with `diagnostics_delta`
attached. The gate accepts a transaction whose errors all match baseline
errors, including a clean transaction in a workspace with existing
errors. The caller's cancellation or the attempt's wall-clock deadline
stops the analysis and discards the private trial state. The original
workspace revision remains valid.

### Core types and builder API (`crates/ide/vlie-ide-edit/src/transaction.rs`)

```rust
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextEdit {
 pub range: TextRange, // byte range in original file text
 pub new_text: SmolStr,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEdit {
 pub file: FileId,
 pub content_hash: ContentHash, // 128-bit xxHash3 of text when edits were computed
 pub edits: Vec<TextEdit>, // sorted and deduped by validate
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct FileEdits { /* the entries, and where each file's entry is */ }

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RefactoringTransaction {
 pub label: SmolStr,
 pub file_edits: FileEdits, // reads as a slice of FileEdit
 pub creates: Vec<(String, String)>, // (path, initial_text)
 pub deletes: Vec<FileId>,
 pub moves: Vec<(FileId, String)>, // (file, new_filename_in_same_dir)
 pub placeholders: Vec<Placeholder>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placeholder {
 pub option: SmolStr,
 pub file: FileId,
 pub edit: TextRange, // the range of the edit it marks
 pub span: TextRange, // within that edit's new_text
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TransactionError {
 MissingFile(FileId),
 Overlap { file: FileId, first: TextRange, second: TextRange },
 StaleContent(FileId),
 BreaksSyntax(FileId),
 Refused(change_signature::Refusal),
 InvalidTarget(String),
 InvalidOption { key: SmolStr, reason: String },
}
```

`RefactoringTransaction` identifies files by `FileId` rather than
`SourceFile` and holds no Salsa references, so it can cross threads and
outlive the database snapshot it was built on. `ContentHash` is
`vlie_core::ContentHash` (128-bit xxHash3), matching the hash carried by
`vlie-vfs` and `SourceFile`.

Builder and utility methods:

- `RefactoringTransaction::new(label)` creates an empty transaction.
- `edit(db, file, range, new_text)`, `insert(db, file, offset, text)`,
  `replace_node(db, file, node, new_text)`, and
  `delete_node(db, file, node)` append edits to `file`, stamping
  `content_hash` from `db.lookup_file(file)` the first time `file` is
  touched (or returning `TransactionError::MissingFile`). Because node
  ranges come from Vlie's lossless Rowan CST—which retains trivia and
  `ERROR` regions verbatim—unchanged source, comments, and formatting
  outside edited ranges reproduce byte-for-byte (`REQ-1442`).
- `FileEdits` owns the entries and the position of each file's entry, so
  an edit costs the same however many files the transaction edits. The
  entries can be read in place, but an entry's file changes only through
  `map_files` or by collecting the entries into a new list. The
  positions therefore always follow from the entries, and two lists are
  equal exactly when their entries are. `push` adds an entry, and `join`
  adds the edits to the entry that the file already has. Joining another
  entry for a file requires identical content hashes; a mismatch returns
  `TransactionError::StaleContent` before appending any edits. The
  script host combines the edits of several compilation views of one
  source with `join`.
- `move_file(file, new_name)` records a same-directory file rename (used
  when renaming a top-level Java/Kotlin type).
- `placeholder(option, file, edit, span)` marks the part of an edit's
  new text that holds the value of a refactoring option. Validation
  refuses with `InvalidTarget` a mark that names no edit or lies outside
  its new text, two marks of one edit that overlap, and marks of one
  option that hold different values.
- A transaction may depend on the answers to its action's options
  (`SPC-0370`): `compute_code_action` refuses a missing or unsuitable
  answer with `InvalidOption` before the producer builds any edit.
- `is_empty` returns `true` when all `file_edits`, `creates`, `deletes`,
  and `moves` are empty.
- `TextEdit::overlaps` checks two original ranges in either order. An
  insertion conflicts with another insertion at the same offset or with
  the interior of a replacement. It may touch either boundary.
  Validation uses this check after deduplication. Fix All uses it before
  accepting a candidate's edits so a conflict skips that candidate as a
  unit (`SPC-0370`).
- `apply(text, edits) -> String` applies sorted, non-overlapping edits
  to `text`.

### Splicing constructed nodes

A structural refactoring edits the tree rather than text (`REQ-8359`).

```rust
pub enum Splice {
 Replace(SyntaxNode, SyntaxNode),          // old node, new node
 InsertBefore(SyntaxElement, SyntaxNode),  // anchor, new node
 InsertAfter(SyntaxElement, SyntaxNode),   // anchor, new node
 Delete(SyntaxNode),
}

pub enum Layout { Formatted, Unformatted }
```

`splice(db, file, splices, options) -> Result<Layout, TransactionError>`
takes old nodes and anchors from the file's `full_cst` tree, and new
nodes from the construction modules
(`vlie_parse_queries::ast::{java, kotlin}::make`) or reused from a file.
It applies the changes to the green tree, prints the new tree once with
the file's `FormatOptions` (`vlie_formatter::splice::format_splices`,
`SPC-0340`) and records one text edit per spliced region against the
original ranges. Every byte outside the regions stays, including
neighboring comments and badly formatted code (`REQ-1442`). The same
splices give the same edits (`REQ-1441`).

- `InsertBefore` an anchoring statement or declaration goes above the
  comments attached to it, and `InsertAfter` one goes after the comments
  on its last line.
- `Replace` of a node without tokens, such as an empty modifier list,
  puts the new node before the next token, after any comments there.
- `Delete` keeps the comments around the node, including those between a
  list element and its comma. Deletions with only whitespace between
  them form one region. Deleting a Kotlin supertype removes its `by`
  delegate, and inserting after one goes after the delegate.
- In a parameter, argument, type or supertype list, an insertion beside
  an element adds a comma. A deletion removes the comma after the
  element, separator or trailing, or for a last element without one the
  comma after the closest element that stays.
- Two splices of the same text are `Overlap`. A node from another tree
  is `StaleContent`.

`Layout::Unformatted` reports that the formatter couldn't isolate a
region, which is then recorded as written, with a space wherever it
would join two words. An edit never reaches past its region, apart from
the whitespace around a deletion.

`create(path, root, options) -> Layout` adds a new file to `creates`. It
formats the constructed `root`, a whole file or a single declaration, as
a file of the language of `path`.

### Validation contract (`RefactoringTransaction::validate`)

Every producer validates its transaction before returning it,
guaranteeing all-or-nothing delivery with no partial edits (`REQ-1435`,
`REQ-6047`, `REQ-6048`), deterministic output (`REQ-1441`), and
preservation of comments and formatting outside edited ranges
(`REQ-1442`).

`validate(self, db)` checks syntax (`REQ-1438`) alongside structural
validation and performs these checks in order:

1. **Existence and freshness**: looks up every `FileEdit.file` in `db`
   (`MissingFile`), refuses a second entry for one file
   (`InvalidTarget`) and verifies
   `ContentHash::of(current_text) == file_edit.content_hash`
   (`StaleContent`, `REQ-1437`). Staleness is checked by 128-bit content
   hash rather than a version counter so out-of-order or disk-originated
   edits are still caught; any edit anywhere in a touched file rejects
   the whole transaction so the caller retries from scratch on the fresh
   revision instead of rebasing byte ranges.
2. **Sorting, deduplication, and overlap detection**: sorts each file's
   edits by `(range.start, range.end)`, removes exact duplicate edits
   (`dedup`), and rejects any adjacent pair where
   `second.start < first.end` or two distinct insertions share the same
   empty range (`Overlap`, `REQ-1436`).
3. Each range starts and ends on UTF-8 character boundaries in the
   input, including empty insertions. Out-of-bounds or split-character
   ranges produce `StaleContent`.
4. `vlie_parse_queries::queries::file_error_count(db, source)`, the
   errors of the lexer and of the full parse, is the baseline. The
   service lexes and parses the patched text (`text_error_count`) and
   returns `BreaksSyntax` if the count increases (`REQ-1438`). It takes
   both, since the parser reports nothing where the lexer reported a
   fault.
5. Delete and move sources must exist. Duplicate deletions and edits
   combined with deletion of that file are refused. `InvalidTarget`
   covers invalid paths, duplicate move sources, moving a deleted file,
   and destinations occupied by any workspace file or another operation.
   Target reservation unifies Windows verbatim (`\\?\C:\...`,
   `\\?\C:/...`, `\\?\UNC\...`), ordinary (`C:\...`, `c:/...`,
   `\\server\share\...`), and slash/case spellings into one collision
   identity while keeping relative and Unix paths distinct. The path of
   a moved file is free to that file, so a move can change the case of
   its name alone. A move keeps the directory and extension. A create
   requires a Java, Kotlin or Kotlin script path without traversal and
   initial text with no parse errors.

The evaluation mode `verify = none` omits the parse error comparison for
changed and created source, while retaining structural and freshness
checks. Keeping transaction validation syntax-only keeps
`vlie_ide_edit::transaction` simple and decoupled from semantic queries
while guaranteeing edits never regress syntax. The trade-off is that a
validated transaction can still introduce semantic errors unless
prevented by the refactoring producer, so semantic conflict detection
(shadowing, name collisions, invalid identifiers) stays in each
refactoring producer before edit computation (`REQ-1440`, for example
rename conflict and shadowing checks in `SPC-0360`). The script semantic
gate checks the merged transaction separately.

Standalone validation re-parses every edited file. For a syntax-clean
file, the eager `quickfix` code action service also validates groups of
independent edits with one patched parse per successful group
(`SPC-0370`). Every action retains its own edits and the original file
hash.

### Admission contract (`admit`)

`admit(db, &RefactoringTransaction) -> Result<(), AdmitError>` is the
check a writer on disk of a transaction must pass before it writes
(`REQ-0651`). It is separate from `validate`: an origin is a fact about
the workspace, not about syntax, so `validate` stays syntax-only.

`admit` refuses the transaction when an edit, delete or move names a
file, or a create targets a path, that is:

- a copy of a library document under the extracted-library root
  (`vlie_ide_declaration_rendering::library::extracted_root`, shared
  with the language server), refused as `Library` for a library class's
  source or `Decompiled` for a stub rendered from bytecode; or
- generated, as `vlie_salsa::is_generated_path` decides it: under a
  source root the project model declares generated, or under a
  conventional generated-source directory below the workspace root. An
  existing file and a path to create follow the same rule.

`AdmitError::NotWritten { path, origin }` names the first such file and
its origin (`RefusedOrigin::Generated`, `Library` or `Decompiled`). A
file the workspace doesn't have fails closed as
`AdmitError::MissingFile`. A transaction that touches written source
only is admitted. The check costs one origin query per touched file.

An LSP code action returns its edit to the client for the client to
apply, so it doesn't call `admit`.

### LSP `WorkspaceEdit` conversion (`crates/app/vlie-lsp-session/src/edits.rs`)

LSP-triggered refactorings return a `WorkspaceEdit` and never mutate the
server's VFS directly (`REQ-1439`). Because the LSP client applies every
returned `WorkspaceEdit` and handles undo natively, undo management is
out of scope for `RefactoringTransaction`. The server never assumes a
returned edit was applied; it learns the outcome from subsequent
`textDocument/didChange` notifications, the client's or its own
watcher's file events, or the background scanner's next pass over the
disk (`SPC-0140`), and remains consistent if a client rejects or
partially applies an edit.

`vlie_lsp::edits::to_workspace_edit(db, transaction, cx)` and
`WorkspaceEditConverter` use the same conversion. The converter shares
each file's URI and line index across a batch.

- **Capability negotiation**: checks `EditContext` (captured on the main
  loop with negotiated capabilities, open document versions,
  `UriMapper`, and position encoding). Refuses the transaction with
  `REQUEST_FAILED` if `creates` is non-empty and the client does not
  support `"create"`, or if `deletes` is non-empty and the client does
  not support `"delete"`. This asymmetry with `moves` is intentional:
  omitting an unsupported file move degrades gracefully by leaving the
  renamed class in place while text edits still apply, whereas omitting
  an unsupported `create` or `delete` would leave the workspace
  inconsistent, so those must refuse the whole transaction.
- **Versioned `documentChanges` vs. `changes`**: emits `documentChanges`
  with each open document's version
  (`OptionalVersionedTextDocumentIdentifier`, `REQ-8761`) when the
  client declares `documentChanges`, and falls back to
  `changes: HashMap<Uri, Vec<TextEdit>>` otherwise. Every compilation
  view of an open source uses that document's version and client URI.
  File moves merge compilation-view edits by physical source path before
  conversion. Import actions from every compilation view join one
  physical import-block edit, including package insertions sharing its
  anchor. Equivalent replacements are deduplicated and disjoint
  replacements are combined. Conflicting replacements or differing view
  content refuse the transaction. Every affected view validates the
  merged edits, so a client receives one versioned document change per
  physical source.
- **Operation ordering**: emits `CreateFile` + initial
  `TextDocumentEdit` (mapping each created path through
  `UriMapper::path_uri` after `vlie_core::path_from_logical`), then each
  non-empty `FileEdit` converted through `Converter`, then `RenameFile`
  for `moves` (only when the client declares `"rename"`, omitted
  otherwise so text edits still apply under `SPC-0360`), and finally
  `DeleteFile` for `deletes`.

A placeholder of an option the server answered with its default becomes
a `SnippetTextEdit` for a client that takes one (`SPC-0370`); every
other edit is a plain `TextEdit`.

### Atomic disk writer (`crates/workspace/vlie-workspace-writes/src/write.rs`)

`vlie_workspace_writes::write` provides the shared atomic disk writer
API. Because the writer does not depend on the IDE owner crates, it
accepts owned filesystem operations in a `WriteBatch`:

- `replacements: Vec<FileReplacement>` —
  `(path, expected_hash, new_text, encoding)` for existing files;
- `creates: Vec<FileCreate>` — `(path, text, encoding)` for new files;
- `deletes: Vec<FileDelete>` — `(path, expected_hash, encoding)` for
  existing files to remove;
- `moves: Vec<FileMove>` — `(from, to, expected_hash, encoding)` for
  existing files to move to unoccupied destinations.

`write_batch`, `restore`, and `discard` serialize against each other
within a workspace using an exclusive OS lock at
`.vlie/transactions/.lock`. Its guard explicitly unlocks on release,
including while a child awaits exec. In a confined worker, the lock,
backup, manifest, and source files open through the common workspace
grant (SPC-0140). Directory creation, enumeration, rename, and removal
use directory handles. A missing target is created relative to an
authorized parent with exclusive creation for a new file. Preflight
observations do not authorize subsequent opens or mutations.

#### Pre-flight refusals

Before modifying any file,
`write_batch(workspace_root, batch, options, unsaved_buffers)` refuses
the entire batch (changing nothing on disk) when:

- an unfinished transaction run exists under `.vlie/transactions/`
  (`WriteError::UnfinishedRun`, naming `restore` and `discard`);
- any touched path is a symbolic link (`WriteError::Symlink`, naming the
  link's target in a standalone process); a confined worker also refuses
  linked path components and Windows reparse points as filesystem
  errors;
- operations in the batch conflict with each other (duplicate targets,
  moving or replacing a deleted file, or colliding destinations:
  `WriteError::InvalidBatch`);
- any create target, move destination, or sibling `.vlie-tmp` path
  already exists on disk (`WriteError::TargetExists`, `REQ-0677`);
- any existing touched file (replacement, move source, or delete target)
  does not hash to its `expected_hash` when decoded with its
  `SourceEncoding` (`WriteError::HashMismatch`, `REQ-0649`), or cannot
  losslessly round-trip through its `SourceEncoding`;
- `options.allow_dirty` is false and any touched file has uncommitted
  changes (`REQ-0656`);
- an editor session holds any touched file with unsaved changes
  (`WriteError::UnsavedBuffers`, naming each file and session,
  `REQ-0650`), or that can't be ruled out (`WriteError::UnsavedQuery`).
  `allow_dirty` doesn't lift this refusal.

#### Unsaved editor buffers

`write_batch` takes the open-buffer query as a callback, so
`vlie-workspace` depends on no daemon. It calls it once, after every
other pre-flight check, with every replaced, created, deleted, and moved
path and every move destination, and gets back an `UnsavedBuffer`
(`path`, `session`) for each buffer in the way.

`vlied_edit_commands::transaction::write_batch` is the host's writer: it
answers the callback from the daemon of this user and build
(`SPC-0755`). A buffer is unsaved when its text differs from the file on
disk, which includes a buffer of a file that doesn't exist yet. Every
connection's buffer counts, whatever folders its session has open. With
no daemon serving the endpoint, the check passes. A daemon that serves
it and can't be asked, or has a session that doesn't answer, refuses the
write.

The query sees the language server sessions of that daemon. It doesn't
see an editor that doesn't run `vlie lsp`, a server started with
`--no-daemon` or with the daemon disabled, or a daemon of another build
or runtime directory. For those, the expected hash is the safeguard.
`restore` and `discard` don't ask.

#### Commits with an attached editor

The host prepares the edit batch, diff, and connection-owned open-buffer
versions on the evaluation's snapshot, and releases the snapshot before
sending editor requests. Commit coordination is serialized per workspace
actor outside its writer turn. A daemon-hosted `commit` partitions text
replacements by the connections that hold their files open. Each
connection's part is one `workspace/applyEdit`, using `documentChanges`
with the pinned `OptionalVersionedTextDocumentIdentifier.version` and
the client's position encoding. All open buffers count, including saved
ones. If several connections hold a file, their text must match the
snapshot. The host indexes touched buffers by connection and canonical
path for the comparison with the latest publication, verifying their
stamp, version, and text before sending edits. Changed, closed, or newly
opened buffers refuse the transaction. A client must declare both
`workspace.applyEdit` and versioned document changes. An unsupported
client with unsaved text, resource operations on open paths, and unsaved
buffers in independent sessions refuse the transaction before editor
requests are sent. A saved buffer of an unsupported client stays on the
ordinary disk path. The workspace trust and Git dirty-file policies
apply to both parts. The host runs the atomic writer's preflight on the
disk part before sending editor requests, including unfinished runs,
path and target checks, expected hashes, encoding, and Git cleanliness.
It reports the writer's normal refusal or conflict. The writer repeats
its preflight under its lock after editor acceptance to catch
intervening disk changes.

The host sends the editor requests first, one per connection. A
rejection or a five-second timeout returns `conflict`, names the
session, and writes no source files to disk. Accepted earlier requests
are reversed; when an aborting client reports a failed change index, its
preceding applied edits are reversed too. An unanswered request, a
transport failure, or a rejection without the applied prefix from an
aborting client names the session and warns that edits may still land or
remain. After all connections accept, the host submits only the
remaining files to `write_batch`. The original disk files of editor
replacements are not written, and the editor keeps the applied edits in
its buffers until saved. The disk writer still queries unsaved buffers
and refuses paths newly opened in the attached workspace.

If the disk writer fails after an editor accepts, the writer restores
any disk changes and the host sends inverse versioned edits in reverse
connection order. It waits up to five seconds per connection for the
applied text and newer versions to arrive through `didChange`, and uses
those versions on the inverse request. A successful restoration returns
`rolled_back`. An inverse edit that cannot be confirmed or is rejected,
or an incomplete disk restoration, returns `restore_incomplete` with
recovery information; some edits may remain. Later user edits are
guarded by the same version and text checks. A disk cleanup failure
after successful writes retains `committed`.

Dirty status is queried through
`vlie_workspace_writes::write::git_dirty_files_with_trust_dir`, which
checks `vlie_sync_dispatch::discover_git_dirs` and
`vlie_sync_dispatch::is_workspace_trusted`:

- outside a Git repository, returns
  `GitDirtyStatus::NotVersionControlled` and every file counts as
  uncommitted (`WriteError::NotVersionControlled`);
- in an untrusted Git repository, `git` is not invoked and the writer
  refuses (`WriteError::UntrustedWorkspace`);
- in a trusted Git repository, runs `git status --porcelain=v1 -z -uall`
  through the `ProcessRunner` port with `GIT_OPTIONAL_LOCKS=0`, bound to
  the discovered worktree with inherited repository selectors removed,
  and refuses if any touched path is dirty (`WriteError::DirtyFiles`).

#### Four-step write protocol

1. **Durable backup and manifest**: creates `.vlie/transactions/` (with
   a synced `.gitignore` containing `*`; the VFS also excludes `.vlie/`)
   and `.vlie/transactions/<run>/`. Run initialization validates the ID
   as a single normal path component distinct from `.lock` and
   `.gitignore` (case-insensitive) before creating directories. Run IDs
   and backup names reject trailing dots or spaces and colons on every
   platform to prevent Windows path aliases. Initialization, restore,
   and discard validate the ID before acquiring the workspace lock. The
   lock protects `.gitignore` initialization and cleanup. A run
   directory is created exclusively, so a partially failed
   initialization can remove its own directory without touching a
   preexisting journal. The writer copies every file to be replaced,
   deleted, or moved into `<run>/files/` with `sync_all`, atomically
   writes `<run>/manifest.json`, with the permissions the system gives a
   new file, recording each path, encoding, original hash, and intended
   written hash, and flushes `<run>/files/`, `<run>/`,
   `.vlie/transactions/`, and `.vlie/` before any source file is
   mutated. `TransactionStorage` supplies exclusive creation, durable
   file writes, renames, file and directory removal, directory creation,
   and directory flushes. Apply, rollback, restore, discard, and journal
   cleanup use these same operations with `NativeTransactionStorage`
   using authorized workspace handles. The writer owns sequencing and
   rollback, recording deleted files by their canonical manifest path.
2. **Exclusive sibling temporaries**: opens each replacement's sibling
   `.<name>.vlie-tmp` with `create_new(true)`, tracks ownership
   immediately upon creation, writes the encoded bytes preserving the
   file's original encoding/BOM and permissions, and calls `sync_all`.
3. **Commit**: renames each temporary into place, creates new files with
   `create_new(true)` (`REQ-0677`) while tracking ownership immediately
   upon opening, creates parent directories needed by creates and moves,
   moves files without replacing an existing destination (returning
   `WriteError::TargetExists` if one appeared concurrently), and deletes
   files last. On Unix, flushes every touched directory including newly
   created directories and their pre-existing parent directories.
   Confined Unix renames use `renameat` (and `linkat` plus `unlinkat`
   for non-replacing moves) with authorized parent handles. On Linux and
   macOS, both confined and standalone non-replacing moves use the
   native exclusive rename if hard links are unsupported. If the
   filesystem cannot perform an exclusive move, the move fails. Confined
   Windows renames use native handle-relative rename information and
   open the source for write-through. Standalone Windows renames use
   `MoveFileExW` with
   `MOVEFILE_REPLACE_EXISTING | MOVEFILE_WRITE_THROUGH` (while new moves
   omit `MOVEFILE_REPLACE_EXISTING`) and retry `ERROR_SHARING_VIOLATION`
   for up to two seconds.
4. **Cleanup**: removes `.vlie/transactions/<run>/` on success. The
   durable commit retains the workspace lock through cleanup. A caller
   may explicitly interrupt cleanup at this boundary, leaving the
   committed journal available for recovery. Within a confined worker,
   directory-relative removal unlinks special entries and symbolic links
   without opening their targets. Windows removal opens reparse points
   themselves for deletion and uses disposition flags that permit
   deleting read-only backup files. If removing `<run>/` fails after
   edits are already committed, returns `WriteError::CleanupFailed`
   naming `discard <run>` without rolling back the committed edits.

#### Rollback and recovery

- **Rollback** (`REQ-0648`): on any failure during steps 2–3, the writer
  restores deleted files from their copies, moves moved files back,
  removes created files (including partially written ones), restores
  replaced files from their copies, removes sibling temporaries and
  newly created empty directories, flushes touched directories, and
  deletes `<run>/`.
- **Incomplete restore**: if any rollback or recovery restore, temp
  cleanup, empty-directory cleanup, or directory flush fails, the writer
  stops immediately, preserves `.vlie/transactions/<run>/`, and returns
  `WriteError::RestoreIncomplete` formatted as
  `restore incomplete: <path> still holds the new text; run vlie fix --restore <run>`.
- **Recovery API**: `restore(workspace_root, run_id)` validates
  workspace confinement, symbolic links, and backup file names for every
  manifest entry before touching disk, then restores only files whose
  on-disk state matches what the run wrote, sparing and listing in
  `RestoreOutcome::skipped` any post-stop edit, missing replacement
  file, partial/edited create, or move whose original source was
  recreated. It removes `<run>/` when `skipped` is empty (leaving any
  directories created by `Create` or `Move` in place) and preserves
  `<run>/` until `discard(workspace_root, run_id)` when conflicts
  remain. Recovery reads, restores, and removes through the same
  filesystem boundary as apply. `list_unfinished_runs(workspace_root)`
  lists pending run directories.

Every writer preflight resolves each touched path under the canonical
workspace root, independently of any daemon worker authorization scope.
Recovery path checks preserve parent components until filesystem
resolution, including for Windows verbatim paths, and refuse a parent of
a missing directory. A successful restoration after a write failure
returns `RolledBack` with the underlying error; an incomplete
restoration retains the recovery run. Script evaluation uses these
distinct outcomes to report its transaction status (SPC-0750).

### Host-layer conversion and unified-diff preview (`crates/app/vlied-edit-commands/src/transaction.rs`)

`vlied_edit_commands::transaction::to_write_batch_with_reader(db, tx, reader)`
converts a validated `RefactoringTransaction` into a `WriteBatch` for
Java and Kotlin edits, verifying each edited file's `ContentHash`
against `db` (`ConvertError::MissingFile`,
`ConvertError::StaleContent`), stamping expected hashes on every
replacement, move, and delete, and propagating per-file `SourceEncoding`
from the workspace's `DiskReader`, including for a single
`vlie fix --apply` operation. The conversion restores native paths from
logical transaction paths using `vlie_core::path_from_logical` (matching
`vlie-script`'s staged preview and rename paths), including the
backslash separators required by Windows verbatim paths. The preview and
the range-refactoring preview use the same native path conversion to
compute relative labels and render slash-separated logical paths.

`vlied_edit_commands::transaction::render_unified_diff(db, tx, base_dir)`
renders a unified-diff preview without writing to disk (`REQ-8755`),
reusing `vlied_format::write_unified_diff` and `similar` for text hunks
alongside rename, `/dev/null` create, and `/dev/null` delete headers
(including for empty created or deleted files). `vlie run` passes the
physical transaction returned by the semantic gate to these host
functions, then calls the writer only on an explicit `--apply`
invocation. The gate admits the physical transaction before staging any
trial text.

## Failure paths

| Condition                                                             | Returned error / behavior                                                                                                  |
| --------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- |
| Target file absent from database                                      | `TransactionError::MissingFile(file)` / `ConvertError::MissingFile(file)`                                                  |
| Two edits of one file overlap (or two distinct inserts at one offset) | `TransactionError::Overlap { file, first, second }` (`REQ-1436`)                                                           |
| File content hash changed or range out of bounds                      | `TransactionError::StaleContent(file)` / `ConvertError::StaleContent(file)`; caller retries on fresh revision (`REQ-1437`) |
| Patched file has more lexer and parser errors than original           | `TransactionError::BreaksSyntax(file)` (`REQ-1438`)                                                                        |
| A change of a signature can't keep what the program does              | `TransactionError::Refused(reason)`, whose text names the reason (`SPC-0370`, `REQ-1440`)                                  |
| A transform adds an error-level diagnostic to its workspace           | The script gate returns `ScriptError::Raised` listing the new errors (`REQ-0643`, `REQ-0652`)                              |
| A `verify = "no_new_errors"` transaction introduces an error          | Returns `rolled_back` with `diagnostics_delta: {fixed, introduced}` in CLI JSON shape; nothing written (`REQ-6221`)        |
| Transaction touches a generated, library or decompiled file           | `AdmitError::NotWritten { path, origin }` (`REQ-0651`)                                                                     |
| Missing or unsuitable answer to a refactoring option                  | `TransactionError::InvalidOption { key, reason }` (`REQ-1440`)                                                             |
| Client lacks `"create"` or `"delete"` resource op                     | `to_workspace_edit` returns `REQUEST_FAILED` and sends no partial edit (`REQ-6047`, `REQ-6048`)                            |
| Existing touched file does not match `expected_hash`                  | `WriteError::HashMismatch { path, expected, actual }`; nothing written (`REQ-0649`)                                        |
| Touched file is dirty, workspace has no VCS, or workspace untrusted   | `WriteError::DirtyFiles` / `NotVersionControlled` / `UntrustedWorkspace`; nothing written (`REQ-0656`)                     |
| An editor session holds a touched file with unsaved changes           | `WriteError::UnsavedBuffers { buffers }`; names each file and session, nothing written (`REQ-0650`)                        |
| The daemon can't say whether a buffer is unsaved                      | `WriteError::UnsavedQuery { source }`; nothing written                                                                     |
| Touched path is a symbolic link                                       | `WriteError::Symlink { path, target }`; names target, nothing written                                                      |
| Create target, move destination, or sibling temp already exists       | `WriteError::TargetExists { path }`; nothing written (`REQ-0677`)                                                          |
| Incompatible or duplicate operations in one batch                     | `WriteError::InvalidBatch { path, reason }`; nothing written                                                               |
| Unfinished run exists under `.vlie/transactions/`                     | `WriteError::UnfinishedRun { runs }`; names `restore` and `discard`, nothing written                                       |
| Failure after first write/rename                                      | `WriteError::RolledBack`; all prior changes restored from `.vlie/transactions/<run>/` (`REQ-0648`)                         |
| Rollback or `restore` cannot restore, clean up, or flush              | `WriteError::RestoreIncomplete { path, run_id, source }`; copies preserved under `.vlie/transactions/<run>/`               |
| Post-commit removal of `.vlie/transactions/<run>/` fails              | `WriteError::CleanupFailed { path, run_id, source }`; edits stay committed, names `discard <run>`                          |
| A `vlie refactor` operand is a symbolic link                          | `vlied_edit_commands::refactor` refuses before loading the workspace and exits `2`                                         |
