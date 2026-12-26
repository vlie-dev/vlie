---
id: SPC-0350
artifact: spec
status: live
revised: 2026-12-26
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

# Refactoring transactions (`vlie_service::transaction`)

## Status

| Aspect         | Current state                                                                                                                                                                                                                                                                                                                        |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation | **Implemented** — `RefactoringTransaction`, syntax-only validation, the origin check `admit` (`AdmitError`, `RefusedOrigin`), and `vlie_lsp::edits::to_workspace_edit` serve rename, quick fixes, import edits, file moves, and completion imports. The script host merges and validates its edit sets in the same transaction type. |
| Owning crates  | `crates/vlie-service/src/transaction.rs` (transaction data model, builder, validation, `admit`, `apply`), `crates/vlie-service/src/transaction/splice.rs` (`Splice`, `splice`, `create`), `crates/vlie-lsp/src/edits.rs` (`EditContext`, `to_workspace_edit`), `crates/vlie-script/src/edits/merge.rs` (script edit-set union)       |

## Scope

This specification defines `RefactoringTransaction`: the single,
protocol-agnostic atomic edit unit returned by every code-modifying
service operation (rename, quick fixes, source actions, file moves, and
completion auto-imports) and script edit set, its syntax-only validation
contract, the `admit` check a writer on disk passes, and its conversion
to LSP `WorkspaceEdit`. Semantic conflict checks belong to each
refactoring producer (such as rename in `SPC-0360`). Transform
file-selection preconditions belong to the script host (`SPC-0330`).

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `crates/vlie-testsuite/tests/layers.rs`.

## Behaviour

### Pipeline

```mermaid
flowchart LR
 Prod["Producer (rename, fixes, imports, file_moves, completion)"] --> Tx["RefactoringTransaction (FileId + ContentHash, Salsa-free)"]
 Script["Script edit set"] --> Tx
 Tx --> Val["RefactoringTransaction::validate(db)"]
 Val -->|"Ok(validated)"| Lsp["vlie_lsp::edits::to_workspace_edit(db, tx, cx)"]
 Val -->|"Ok(validated)"| Host["Script host transaction"]
 Val -->|"Err(TransactionError)"| Err["Refuse whole edit (no partial edits)"]
 Lsp --> Client["LSP client applies WorkspaceEdit & sends didChange"]
```

### Script edit-set merge

The Starlark host (`vlie-script`) stages the transaction of each
primitive against one snapshot and retains its producing call's name.
Contained edits of one primitive are absorbed by the enclosing edit.
Edits from separate calls are unioned per file. Any overlap, including
identical ranges or insertions at the same offset, refuses the entire
set with both call names and the file and line. Competing moves of one
file are also refused. Insertions at either boundary of a replacement
are allowed.

Disjoint edits in an existing import block are consolidated into a
single replacement and ordered with `ImportBlock::organize` using the
file's format settings, preserving the service's comment handling. The
host validates the resulting transaction with
`RefactoringTransaction::validate` and checks file origins with `admit`.
Each primitive's semantic checks consult the original snapshot. A
dependent pass uses the staged output of the preceding pass (SPC-0330).

### Core types and builder API (`crates/vlie-service/src/transaction.rs`)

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
pub struct RefactoringTransaction {
 pub label: SmolStr,
 pub file_edits: Vec<FileEdit>,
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
 InvalidTarget(String),
 InvalidOption { key: SmolStr, reason: String },
}
```

`RefactoringTransaction` identifies files by `FileId` rather than
`SourceFile` and holds no Salsa references, so it can cross threads and
outlive the database snapshot it was built on. `ContentHash` is
`vlie_common::ContentHash` (128-bit xxHash3), matching the hash carried
by `vlie-vfs` and `SourceFile`.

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
- `move_file(file, new_name)` records a same-directory file rename (used
  when renaming a top-level Java/Kotlin type).
- `placeholder(option, file, edit, span)` marks the part of an edit's
  new text that holds the value of a refactoring option. Validation
  refuses with `InvalidTarget` a mark that names no edit or lies outside
  its new text, two marks of one edit that overlap, and marks of one
  option that hold different values.
- A transaction may depend on the answers to its action's options
  (`SPC-0370`): `compute_fix` refuses a missing or unsuitable answer
  with `InvalidOption` before the producer builds any edit.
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
(`vlie_parser::ast::{java, kotlin}::make`) or reused from a file. It
applies the changes to the green tree, prints the new tree once with the
file's `FormatOptions` (`vlie_formatter::splice::format_splices`,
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

`validate(self, db)` checks syntax only (`REQ-1438`) and performs these
checks in order:

1. **Existence and freshness**: looks up every `FileEdit.file` in `db`
   (`MissingFile`) and verifies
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
4. The error count in `vlie_parser::queries::full_cst(db, source)` is
   the baseline. The service parses the patched text in full mode and
   returns `BreaksSyntax` if the error count increases (`REQ-1438`).
5. Delete and move sources must exist. `InvalidTarget` covers invalid
   paths, duplicate move sources, moving a deleted file, and
   destinations occupied by any workspace file or another operation. A
   move keeps the directory and extension. A create requires a Java,
   Kotlin or Kotlin script path without traversal and initial text with
   no parse errors.

Keeping transaction validation syntax-only keeps
`vlie_service::transaction` simple and decoupled from semantic queries
while guaranteeing edits never regress syntax. The trade-off is that a
validated transaction can still introduce semantic errors unless
prevented by the refactoring producer, so semantic conflict detection
(shadowing, name collisions, invalid identifiers) stays in each
refactoring producer before edit computation (`REQ-1440`, for example
rename conflict and shadowing checks in `SPC-0360`).

Standalone validation re-parses every edited file. For a syntax-clean
file, the eager quick-fix service also validates groups of independent
edits with one patched parse per successful group (`SPC-0370`). Every
action retains its own edits and the original file hash.

### Admission contract (`admit`)

`admit(db, &RefactoringTransaction) -> Result<(), AdmitError>` is the
check a writer on disk of a transaction must pass before it writes
(`REQ-0651`). It is separate from `validate`: an origin is a fact about
the workspace, not about syntax, so `validate` stays syntax-only.

`admit` refuses the transaction when an edit, delete or move names a
file, or a create targets a path, that is:

- a copy of a library document under the extracted-library root
  (`vlie_service::library::extracted_root`, shared with the language
  server), refused as `Library` for a library class's source or
  `Decompiled` for a stub rendered from bytecode; or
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

### LSP `WorkspaceEdit` conversion (`crates/vlie-lsp/src/edits.rs`)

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
  `changes: HashMap<Uri, Vec<TextEdit>>` otherwise.
- **Operation ordering**: emits `CreateFile` + initial
  `TextDocumentEdit`, then each non-empty `FileEdit` converted through
  `Converter`, then `RenameFile` for `moves` (only when the client
  declares `"rename"`, omitted otherwise so text edits still apply under
  `SPC-0360`), and finally `DeleteFile` for `deletes`.

A placeholder of an option the server answered with its default becomes
a `SnippetTextEdit` for a client that takes one (`SPC-0370`); every
other edit is a plain `TextEdit`.

## Failure paths

| Condition                                                             | Returned error / behavior                                                                       |
| --------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------- |
| Target file absent from database                                      | `TransactionError::MissingFile(file)`                                                           |
| Two edits of one file overlap (or two distinct inserts at one offset) | `TransactionError::Overlap { file, first, second }` (`REQ-1436`)                                |
| File content hash changed or range out of bounds                      | `TransactionError::StaleContent(file)`; caller retries on fresh revision (`REQ-1437`)           |
| Patched file has more parse errors than original                      | `TransactionError::BreaksSyntax(file)` (`REQ-1438`)                                             |
| Transaction touches a generated, library or decompiled file           | `AdmitError::NotWritten { path, origin }` (`REQ-0651`)                                          |
| Missing or unsuitable answer to a refactoring option                  | `TransactionError::InvalidOption { key, reason }` (`REQ-1440`)                                  |
| Client lacks `"create"` or `"delete"` resource op                     | `to_workspace_edit` returns `REQUEST_FAILED` and sends no partial edit (`REQ-6047`, `REQ-6048`) |
