---
id: SPC-0370
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-1440,
    REQ-1442,
    REQ-1460,
    REQ-1461,
    REQ-1462,
    REQ-1463,
    REQ-1464,
    REQ-1465,
    REQ-1466,
    REQ-1467,
    REQ-3429,
    REQ-8411,
    REQ-9921,
    REQ-8756,
    REQ-8770,
    REQ-8771,
    REQ-8772,
    REQ-9800,
    REQ-9801,
    REQ-9802,
    REQ-9803,
    REQ-9804,
    REQ-9805,
    REQ-9806,
    REQ-9807,
    REQ-9872,
    REQ-9873,
    REQ-9876,
    REQ-9925,
    REQ-9931,
    REQ-9932,
    REQ-9933,
    REQ-9940,
    REQ-9941,
    REQ-9334,
    REQ-9336,
    REQ-6220,
  ]
---

# Code Actions

## Status

| Property      | Value                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| ------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| State         | Implemented (provider registry, `ImportBlock`, twelve built-in providers, and LSP delivery, resolve, command fallback, and kind documentation)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                             |
| Owning crates | `vlie-ide-code-actions` (`crates/ide/vlie-ide-code-actions/src/code_actions.rs`, `crates/ide/vlie-ide-code-actions/src/code_actions/batch.rs`, `crates/ide/vlie-ide-edit/src/diagnostic_correspondence.rs`, `crates/ide/vlie-ide-code-actions/src/code_actions/import.rs`, `crates/ide/vlie-ide-code-actions/src/code_actions/qualify.rs`, `crates/ide/vlie-ide-code-actions/src/code_actions/diagnostic.rs`, `crates/ide/vlie-ide-symbol-queries/src/cursor_scope/meaning.rs`, `crates/ide/vlie-ide-edit/src/add_override.rs`, `crates/ide/vlie-ide-edit/src/imports.rs`, `crates/ide/vlie-ide-source-generation/src/imports/organize.rs`, `crates/ide/vlie-ide-source-generation/src/imports/resolution.rs`, `crates/ide/vlie-ide-edit/src/imports/expand.rs`, `crates/ide/vlie-ide-symbol-search/src/importable.rs`, `crates/analysis/vlie-analysis-symbols/src/callables.rs`, `crates/ide/vlie-ide-source-generation/src/types.rs`, `crates/ide/vlie-ide-extract/src/refactor/extract.rs`, `crates/ide/vlie-ide-parameter-edits/src/change_signature.rs`, `crates/ide/vlie-ide-signature/src/lib.rs`), `vlie-lsp` (`actions.rs`, `commands.rs`, `resolve.rs`), `vlie-lsp-protocol` (`capabilities.rs`) |

## Scope

LSP 3.18 wire definitions:
[code actions](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_codeAction),
[codeAction/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#codeAction_resolve),
[workspace edit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspaceEdit).

A code action is the operation offered by the server, including a
refactoring. Its kind identifies its purpose: `quickfix` repairs a
diagnostic, `refactor.*` offers a refactoring, and `source.*` acts on
the source file. Vlie uses these LSP 3.18 terms in its names and text.

This specification defines the code action engine: the
`CodeActionProvider` registry in `vlie-ide-code-actions`, the shared
`ImportBlock` model for Java and Kotlin import edits, the writing of
semantic types as Java and Kotlin type nodes, built-in `quickfix` code
actions and source actions, the options a refactoring declares, and LSP
`textDocument/codeAction`, `codeAction/resolve`, fallback command
delivery and `vlie.refactorWithOptions`.

Transaction validation and `WorkspaceEdit` encoding are specified in
`SPC-0350`. Symbol rename is specified in `SPC-0360`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Service API (`vlie_ide_code_actions::code_actions`)

Analysis emits diagnostics. Providers in
`vlie_ide_code_actions::code_actions` own the edits. The LSP adapter
reads the same `file_diagnostics` report as push and pull delivery, so
configured severity, suppression and range agree across requests.

The static `PROVIDERS` registry separates applicability checks in
`code_actions` (target under 1 ms per `REQ-1461`) from validated
transaction computation in `compute_code_action`.

```rust
pub enum CodeActionKind {
 QuickFix,
 OrganizeImports,
 FixAll,
 Extract,
 Inline,
 Rewrite,
 Move,
}

#[derive(serde::Serialize, serde::Deserialize)]
#[serde(tag = "codeAction", rename_all = "camelCase")]
pub enum CodeActionData {
 AddImport { fqn: SmolStr },
 QualifyName { fqn: SmolStr, start: u32, end: u32 },
 AddOverride { method: SymbolId },
 Refactoring { action: SmolStr, kind: CodeActionKind, start: u32, end: u32, options: Answers },
 ExtractLocal { start: u32, end: u32, expression_hash: ContentHash, replace_all_occurrences: bool },
 RemoveParameter { function: SymbolId, index: u32, name: SmolStr },
 MoveParameter { function: SymbolId, index: u32, name: SmolStr, direction: MoveDirection },
 ChangeSignature { target: SymbolId, options: BTreeMap<SmolStr, SmolStr> },
 RemoveImport { start: u32, end: u32 },
 ReplaceText { start: u32, end: u32, text: SmolStr, import: Option<SmolStr> },
 OrganizeImports { remove: Vec<(u32, u32)>, add: Vec<SmolStr>, thresholds: bool },
 ExpandOnDemandImport { start: u32, end: u32 },
 ExpandStaticImport { start: u32, end: u32 },
 FixAll { fixes: Vec<CodeActionData> },
}

pub struct CodeAction {
 pub id: SmolStr,
 pub title: String,
 pub kind: CodeActionKind,
 pub diagnostic: Option<usize>,
 pub preferred: bool,
 pub data: CodeActionData,
}

pub enum LanguageLevel {
 Java(JavaVersion),
 Kotlin(KotlinVersion),
}

pub trait CodeActionProvider: Sync {
 fn kind(&self) -> CodeActionKind { CodeActionKind::QuickFix }
 fn codes(&self) -> &'static [DiagnosticKind] { &[] }
 fn languages(&self) -> &'static [Language];
 fn id(&self, data: &CodeActionData) -> SmolStr;
 fn min_level(&self) -> Option<LanguageLevel> { None }
 fn max_level(&self) -> Option<LanguageLevel> { None }
 fn handles_diagnostic_code_action(&self, data: &CodeActionData) -> bool { false }
 fn offer(&self, context: &mut CodeActionContext<'_>, diagnostic: &Diagnostic)
 -> Vec<(String, CodeActionData)>;
 fn offer_file(&self, registry: &[&dyn CodeActionProvider], db: &VlieDatabase, file: SourceFile, shown: &[Diagnostic],
 layout: &dyn Fn() -> ImportLayout) -> Vec<(String, CodeActionData)>;
 fn offer_range(&self, db: &VlieDatabase, file: SourceFile, range: TextRange)
 -> Vec<(String, CodeActionData)>;
 fn options(&self, db: &VlieDatabase, file: SourceFile, data: &CodeActionData)
 -> Vec<RefactoringOption>;
 fn cli_option_keys(&self, db: &VlieDatabase, file: SourceFile,
                    data: &CodeActionData) -> Vec<SmolStr>;
 fn compute(&self, registry: &[&dyn CodeActionProvider], db: &VlieDatabase, file: SourceFile, data: &CodeActionData, options: &FormatOptions)
 -> Option<Result<RefactoringTransaction, TransactionError>>;
 fn compute_with_options(&self, registry: &[&dyn CodeActionProvider], db: &VlieDatabase, file: SourceFile, data: &CodeActionData, options: &FormatOptions, refactor_options: &[(String, String)])
 -> Option<Result<RefactoringTransaction, TransactionError>>;
}

pub type Answers = BTreeMap<SmolStr, SmolStr>;

pub struct RefactoringOption {
 pub key: SmolStr,
 pub label: String,
 pub kind: OptionKind,
 pub default: Option<SmolStr>,
}

pub enum OptionKind { Text, Choice(Vec<SmolStr>), TypeName, PackageName, ClassName }

pub fn check_identifier(key: &str, value: &str, language: Language)
 -> Result<(), TransactionError>;

pub struct CodeActionRegistry; // Default: PROVIDERS
// CodeActionRegistry::{new(providers), code_actions(db, file, &Listing), options(db, file, data),
//               cli_option_keys(db, file, data),
//               compute_code_action(db, file, data, options), offered_kinds()}

pub fn code_actions(
 db: &VlieDatabase,
 file: SourceFile,
 range: Option<TextRange>,
 diagnostics: &[Diagnostic],
 shown: &[Diagnostic],
 wanted: &dyn Fn(CodeActionKind) -> bool,
 layout: &dyn Fn() -> ImportLayout,
) -> Vec<CodeAction>;
pub fn compute_code_action(
 db: &VlieDatabase,
 file: SourceFile,
 data: &CodeActionData,
 options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError>;
pub fn compute_code_action_with_options(
 db: &VlieDatabase,
 file: SourceFile,
 data: &CodeActionData,
 options: &FormatOptions,
 refactor_options: &[(String, String)],
) -> Result<RefactoringTransaction, TransactionError>;
```

A client hands `CodeActionData` back unchanged to resolve or apply an
action, and filters actions by the names of `CodeActionKind`, so both
are part of the editor protocol (`SPC-0260`), and a change to them
raises `EDITOR_PROTOCOL`.

`CodeActionKind::as_str` returns the canonical LSP/CLI kind string
(`quickfix`, `source.organizeImports`, `source.fixAll`,
`refactor.extract`, `refactor.inline`, `refactor.rewrite`,
`refactor.move`). `compute_code_action_with_options` forwards stringly
typed `key=value` options to the owning provider's
`compute_with_options`; providers that accept no options return
`TransactionError::InvalidOption` when options are passed.
`ExtractLocal` accepts `name` and `replace_all_occurrences` for Java and
Kotlin, plus `declare_final` and `use_var` for Java. It validates
identifier syntax, rejects names that conflict with existing or visible
names in scope, rejects duplicate option keys and options inapplicable
to the file's language, and returns `TransactionError::InvalidOption`
when `use_var=false` prevents extracting an unrepresentable Java type.

Providers declare optional inclusive minimum and maximum source language
levels. An absent bound imposes no restriction. The registry resolves
the file's compilation target through
`vlie_salsa::resolve_target_versions` (SPC-0180), using the Java source
release or Kotlin language version (including scripts). A bound for
another language does not match. Listing and batched `quickfix` code
action delivery check the bounds before offering an action (REQ-9803).
Resolve checks the current level again and returns
`TransactionError::StaleContent` when the action is no longer
applicable, even if the file text is unchanged. Each `quickfix` code
action data variant has one registered owning provider, independent of
language or level. Listing and resolve reject data with missing or
ambiguous ownership. Fix All uses the same registry for collecting sole
fixes and checking each member's eligibility before combining edits.

Collection in `code_actions`:

- Does not run analysis itself; callers pass the file's `diagnostics`
  (overlapping the requested range) and `shown` (all diagnostics
  reported to the client for the file, `REQ-9925`).
- Built-in providers are stateless `Sync` singletons in `PROVIDERS`
  executed sequentially on the caller's single Salsa snapshot rather
  than in parallel on rayon, avoiding database cloning and snapshot
  contention; total listing cost therefore scales linearly with provider
  count and assumes built-in providers stay modest (~20 or fewer) with
  sub-1 ms `offer*` checks (`REQ-1461`).
- Filters providers up front by `wanted(provider.kind)` (`REQ-1464`,
  `REQ-9804`), supported language, and inclusive language bounds
  (`REQ-9803`).
- Collects actions in three phases:

1. **`quickfix` code actions** (`CodeActionKind::QuickFix`): iterates
   `diagnostics` in caller order and invokes providers whose `codes`
   contain `diagnostic.kind`. If a diagnostic yields **exactly one**
   `quickfix` code action, that action is marked `preferred: true`
   (`REQ-9933`).
2. **Source actions** (source kind): invokes
   `offer_file(db, file, shown, layout)` for each matching provider,
   where `layout` lazily gives the file's import layout.
3. **Refactorings** (`CodeActionKind::is_refactoring`): when `range` is
   `Some`, invokes `offer_range(db, file, range)` for each matching
   provider.

- Wraps every provider's `offer`, `offer_file`, and `offer_range` call
  in `std::panic::catch_unwind` (`REQ-1460`): a `salsa::Cancelled`
  unwind propagates to cancel the request, while any other panic is
  logged via `tracing::warn!` and skipped so remaining providers still
  answer.
- `CodeActionContext` lazily reads the import block and syntax tree once
  per compilation file view and reuses the candidate list and conflict
  check for each repeated simple name on codes whose candidates depend
  only on code and name (`J06001`, `J06004`, `J06007`, `K06001`). For
  `K06004` in Kotlin and Kotlin script files, candidates are computed
  per diagnostic site so explicit and implicit receivers filter
  extension candidates accurately. The provider attaches the name's
  current range to each qualification offer.
- `compute_code_action` prepares and validates one `quickfix` code
  action or dispatches a source action or refactoring to its provider.
  Stale ranges return `TransactionError::StaleContent`. An import
  addition that requires no edit returns an empty transaction. The
  caller supplies the file's `FormatOptions`. Import additions and
  organized import blocks use the supplied layout and normalize
  generated text. Qualifications replace the name with its full spelling
  directly. Removals delete the import and its line when possible. A
  library-call replacement inserts its supplied text directly and
  normalizes any import it adds. `AddOverride` splices a constructed
  annotation into the method's modifier list with
  `RefactoringTransaction::splice` (`SPC-0350`), so the formatter
  separates it from what follows and the method keeps its indentation
  and line endings.
- `resolve_diagnostic_code_actions` lists and resolves the `quickfix`
  code actions of one compilation file view. It shares the listing
  context, the original text's hash and parse, and preparation and
  rendering of identical fixes. It places independent edited ranges in
  validation groups, adding any shared import edit once per group.
  Overlapping alternatives use separate groups. A failed group is split
  and retried down to individual validation as needed. Files with
  existing parse errors validate fixes individually. Each accepted
  `quickfix` code action contains only its own transaction's edits.

### Refactoring options

A refactoring that needs a value from the user declares it with
`CodeActionProvider::options`, which returns one `RefactoringOption` per
value: a stable `key`, the `label` to ask with, its `kind` and an
optional `default`. Data a provider didn't offer, and an action that
needs no value, give an empty list. The editor server and every other
caller read this one list, through `CodeActionRegistry::options`.

The answers travel in the data, as `CodeActionData::Refactoring`'s or
`CodeActionData::ChangeSignature`'s `options` map, which
`CodeActionData::set_answers` fills. `CodeActionData::answers` is `None`
for a variant that takes no options. Before `compute` runs,
`compute_code_action` completes the answers with the defaults and checks
them when options are declared, refusing with
`TransactionError::InvalidOption { key, reason }` (`REQ-1440`):

- an answer whose key no option declares;
- an option with neither an answer nor a default;
- a `Choice` answer outside its values;
- a `TypeName` that, apart from surrounding whitespace, isn't exactly
  one type of the file's language, or that names a class or annotation
  that doesn't resolve from the top level of the file. `void` and a
  wildcard outside type arguments are no type. Java primitives need no
  resolution, and a type parameter or a nested class named without its
  outer class doesn't resolve;
- a `PackageName` that is no package of the workspace or classpath,
  apart from the empty default package;
- a `ClassName` that is no class resolving from the top level of the
  file, by simple or qualified name.

A `Text` answer is the provider's to check before it builds any edit,
such as with `check_identifier` for a new name. `compute` marks where a
value stands in the new text with `RefactoringTransaction::placeholder`
(`SPC-0350`).

`CodeActionRegistry` is the set of providers a caller lists and computes
with. Its default holds `PROVIDERS`, and
`ServerState::set_code_action_registry` gives a language server session
another set.

### Fix identifiers

Each offered action carries a stable identifier (`REQ-0732`), which its
provider gives through `CodeActionProvider::id` and `CodeAction::id`
holds. It is `<provider>` for a provider that offers one fix per
diagnostic, and `<provider>:<variant>` otherwise. The identifier names
the kind of fix, and the diagnostic's position says where it applies. A
variant names its edit in full. `vlie-ide-code-actions` owns the
identifiers. `vlie check` reports them (`SPC-0760`), `vlie fix` selects
and previews or applies an action by its identifier (`SPC-0750`), and
renaming one breaks its callers.

| Identifier                   | Action                                                                 |
| ---------------------------- | ---------------------------------------------------------------------- |
| `add-import:<fqn>`           | Import the type or callable `<fqn>`.                                   |
| `add-import:qualify:<fqn>`   | Write the name in full as `<fqn>`.                                     |
| `remove-import`              | Remove an unused import.                                               |
| `replace-text`               | Apply the diagnostic's own rewrite.                                    |
| `add-override`               | Add `@Override`.                                                       |
| `remove-unused-parameter`    | Remove an unused parameter and its arguments.                          |
| `move-parameter:left`        | Swap a parameter with its left neighbor.                               |
| `move-parameter:right`       | Swap a parameter with its right neighbor.                              |
| `change-signature`           | Change a Java method or constructor signature across family and calls. |
| `organize-imports`           | Organize the import block.                                             |
| `fix-all`                    | Apply every sole `quickfix` code action of the file.                   |
| `expand-on-demand-import`    | Spell out an on-demand import.                                         |
| `expand-static-import`       | Qualify a static import's uses.                                        |
| `extract-local-variable`     | Extract an expression into a local variable.                           |
| `extract-local-variable:all` | Extract and replace safe occurrences in the block.                     |

### Built-in providers

Twelve providers are registered in `PROVIDERS` in this order.

| Provider               | Kind                     | Languages                   | Trigger                                                                                                                                    | Behavior                                                                                                                                                                                                                                                                                                        |
| ---------------------- | ------------------------ | --------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `AddImport`            | `quickfix`               | Java, Kotlin, Kotlin script | J06004 UnresolvedName, J06007 UnresolvedTypeRef, J06001 UnresolvedQualifierSegment, K06001 KUnresolvedTypeRef, K06004 KUnresolvedReference | Offers one import or qualification per candidate in qualified name order.                                                                                                                                                                                                                                       |
| `RemoveImport`         | `quickfix`               | Java, Kotlin, Kotlin script | J50001 UnusedImport, K50001 KUnusedImport                                                                                                  | Offers `Remove unused import '<path>'` and deletes the whole line when nothing shares it (`REQ-8771`, `REQ-9930`).                                                                                                                                                                                              |
| `OrganizeImports`      | `source.organizeImports` | Java, Kotlin, Kotlin script | Whole file                                                                                                                                 | Offers `Organize imports` when removing shown unused imports and duplicates, adding the missing imports, applying the on-demand thresholds and sorting changes the block; a file with a shown diagnostic of an unresolved name, type, qualifier, method, field or import keeps its unused imports (`REQ-9931`). |
| `FixAll`               | `source.fixAll`          | Java, Kotlin, Kotlin script | Whole file                                                                                                                                 | Offers `Fix all` for sole `quickfix` code actions and combines them in one transaction (`REQ-9932`).                                                                                                                                                                                                            |
| `AddOverride`          | `refactor.rewrite`       | Java                        | Cursor or selection in a method header                                                                                                     | Offers `Add '@Override'` for an unannotated override (`REQ-8772`).                                                                                                                                                                                                                                              |
| `ReplaceText`          | `quickfix`               | Java                        | J54001 to J54006 (`SPC-1854`)                                                                                                              | Offers the diagnostic's own rewrite under the title it carries, replacing its range with its text and importing the type it names.                                                                                                                                                                              |
| `ExpandOnDemandImport` | `refactor.rewrite`       | Java                        | Cursor or selection in an on-demand import                                                                                                 | Offers `Replace '<path>' with single imports`, or `Remove unused import '<path>'` when the file uses nothing from it.                                                                                                                                                                                           |
| `ExpandStaticImport`   | `refactor.rewrite`       | Java                        | Cursor or selection in a static import or on a use of a statically imported name                                                           | Offers `Qualify the uses of '<path or name>'`.                                                                                                                                                                                                                                                                  |
| `ExtractLocal`         | `refactor.extract`       | Java, Kotlin, Kotlin script | Complete expression or cursor                                                                                                              | Offers `Extract to local variable` when inference knows the expression type and moving it to a local declaration is safe.                                                                                                                                                                                       |
| `RemoveParameter`      | `refactor.rewrite`       | Java, Kotlin, Kotlin script | Cursor or selection in a parameter of a method or function                                                                                 | Offers `Remove unused parameter '<name>'` when nothing in the function uses the parameter.                                                                                                                                                                                                                      |
| `MoveParameter`        | `refactor.rewrite`       | Java, Kotlin, Kotlin script | Cursor or selection in a parameter of a method or function                                                                                 | Offers `Move parameter '<name>' left` and `Move parameter '<name>' right` for each neighbor.                                                                                                                                                                                                                    |
| `ChangeSignature`      | `refactor.rewrite`       | Java                        | Cursor or selection on a Java method or constructor declaration or call                                                                    | Offers `Change signature of '<name>'` to edit name, return type, access, parameters, and `throws` across the override family and all Java and Kotlin calls.                                                                                                                                                     |

For a partial file report, the LSP adapter withholds Organize Imports,
unused-import removal `quickfix` code actions, and Fix All offers that
remove imports. An import-removing action requires a complete current
report when resolved or applied, even if the document text hash still
matches. Organize Imports removes duplicates as well as unused
declarations, so this check applies even to a cached Organize Imports
action with no unused-import ranges.

#### Import choice and batch edits

For an unqualified simple name, `AddImport` searches accessible
workspace, JDK and classpath types, including member types, in the
file's compilation. It excludes top-level types of the file's package
and, in Java, the types of the unnamed package and their members, which
no Java import names (JLS 7.5.1), and types available only through
`.kotlin_builtins` (`REQ-1465`, `REQ-8770`, `REQ-9334`, `REQ-9336`).

In Kotlin and Kotlin script files, `AddImport` also queries the Kotlin
callable index (`vlie_ide_symbol_queries::callables::kotlin_callables`)
by simple name, excluding the file's own package. A declaration of the
unnamed package is imported by its simple name and never written
qualified. The candidates are chosen by diagnostic code (`REQ-8411`,
`REQ-9807`):

- `K06001` (type position) offers accessible types and top-level
  typealiases only, and never functions or properties.
- `K06004` (use site) filters callable candidates by use-site shape
  (call, value/property access, or callable reference) and callable
  applicability (`vlie_inference_bodies::callables_applicable_to_call`
  for calls, `vlie_inference_bodies::extensions_accepting` for
  value/reference extensions):
  - At a call site, functions must fit the call's arguments and
    properties must be invokable; at a value/property read site, plain
    functions are excluded; at a callable reference site (`::`), both
    functions and properties are eligible.
  - With an explicit receiver (`recv.name`, `recv?.name`, infix, binary
    operator, index, or callable reference), `AddImport` offers only
    top-level extension functions and properties whose receiver accepts
    the inferred receiver type (unwrapping top-level nullability for
    safe access `?.`). When the explicit receiver is a type name,
    `super`, or has an unknown type, it offers no candidates.
  - At a bare use site without an explicit receiver, it offers types,
    top-level typealiases, eligible top-level non-extension functions
    and properties, and eligible top-level extensions accepted by an
    enclosing implicit receiver from
    `vlie_inference_bodies::implicit_receivers_at` (enclosing lambda
    receivers, enclosing extension receiver, enclosing `inner` classes
    with their identity type arguments and companions, and receivers
    around local or anonymous classes; plain nested classes do not
    receive outer class instances).

`Import '<fqn>'` inserts in sorted order through `ImportBlock`.
`ImportBlock::conflicting` checks single type imports for a different
path bound to that simple name, using the alias of a Kotlin import when
present. Wildcards, Java static imports and module imports do not
reserve a type name in this check. A conflict or a top-level type
declaration of that name in the file yields `Qualify as '<fqn>'` for
qualifiable candidates (`REQ-1466`); Kotlin extensions cannot be
qualified at the call site and are omitted when another import already
binds the simple name. Resolve verifies that the original byte range
still spells the simple name and replaces just that range. A sole
qualification is preferred like a sole import.

`NameUse`
(`crates/ide/vlie-ide-code-actions/src/code_actions/qualify.rs`) finds
the name in the diagnostic's range, such as the type in a cast, and
spells the qualified name for its place: a short string template `$name`
becomes `${p.name}`, and a segment that is a Kotlin keyword takes
backticks. It offers no qualification:

- after `.`, `?.` or `::`, where Kotlin takes no package;
- where the first segment of `<fqn>` doesn't mean a package: a type of
  that name is in scope, a class that a body declares included, or,
  outside a type position, a variable or property is (JLS §6.4.2). In
  Java a type parameter of a declaration around the name is a type in
  scope too, also in the declaration's modifiers and in a static member,
  which can't use it. In Kotlin a type parameter obscures no package.

`NamePlace`
(`crates/ide/vlie-ide-symbol-queries/src/cursor_scope/meaning.rs`)
answers what a name means at a place for this fix, `ExpandStaticImport`
and `ReplaceText`.

`FixAll` coalesces additions and removals through one
`ImportBlock::edit`, so simultaneous imports share one insertion. It
takes the other sole `quickfix` code actions in diagnostic order, each
with the import it needs, unless either edit overlaps an accepted one.
The imports that the batch leaves decide what an edit needs: an import
that the batch would remove stays when it alone binds a type that an
edit names, the import of the type itself before one of its package. An
edit is left out when an import that stays, or the batch itself, gives
the simple name of its type to another type. A member that the file no
longer has or that would break its syntax is left out, and the others
still apply. A batch with no edit left returns
`TransactionError::StaleContent`, and so does one with a member that no
registered provider serves at the file's language level. It validates
the combined transaction before delivery. Source actions and range
refactorings cannot be batch members. The fixpoint loop combines each
pass the same way.

`run_fixpoint`
(`crates/ide/vlie-ide-code-actions/src/code_actions/batch.rs`) reads the
before-state diagnostics from the workspace's warm query memos. It
creates an `AnalysisDraft` with independent Salsa storage at the first
proposed change and reuses it for every subsequent pass. It drives the
shared multi-pass fixpoint loop over one or more `FixpointTarget` files
with `FixpointOptions { max_rounds }` (default `max_rounds = 8`) and a
caller-supplied analysis callback returning `AnalyzedDiagnostics`. It
skips generated-source files (`vlie_salsa::is_generated`), files with
error-level syntax diagnostics
(`vlie_parse_queries::queries::syntax_diagnostics`), and files with
partial analysis. Each pass sorts eligible diagnostics in source order,
collects sole safe `quickfix` code actions, coalesces import changes and
drops overlapping site edits in source order, applies accepted edits to
all compilation views via `set_overlay`, and re-analyzes. If a pass
introduces any new error-level diagnostic or parse error
(`correspond::introduced`, `REQ-9802`), that file's pass edits are
rolled back and further passes on that file halt. A rollback changes
what the other files see, so each file found sound before it is analyzed
again, and one analyzed after it is not. After a pass that another one
can follow, the files it left unchanged are analyzed again too. The loop
stops when a pass changes nothing or `max_rounds` is reached, returning
`FixpointResult` (`changed_files`, `fixed_count`, `rounds`). A check
without a proposed change creates no draft. Trial text never changes
workspace inputs. Dropping the draft, including on panic or
cancellation, releases its inputs and memos. The CLI writes accepted
changes through the atomic workspace writer before publishing them.

#### Missing imports

In a Java file, `OrganizeImports` reads the shown J06007
`UnresolvedTypeRef` and J06001 `UnresolvedQualifierSegment` diagnostics
and adds a single-type import for each simple name with exactly one
candidate among those `AddImport` offers. A name with several
candidates, a name another single import binds and a name the file
declares at top level get none. A file with no import receives its first
ones. A block that holds a comment or code besides its imports takes the
added imports in place and is otherwise left as it is.

#### On-demand thresholds

`[format.java]` sets `on_demand_threshold` for type imports and
`static_on_demand_threshold` for static imports (`SPC-0770`); both are
unset by default, and unset they change nothing. A qualifier is the
package or type an import reads from.

- The single imports of one qualifier that the file uses collapse into
  `<qualifier>.*` when they number at least the threshold. An import
  that doesn't resolve blocks the collapse of its qualifier.
- An on-demand import expands into the single imports of the names the
  file uses from it, or goes when it supplies none, when those names and
  the used single imports of the qualifier number fewer than the
  threshold. An import of a package or type that doesn't exist stays.

The names of the imports organize imports adds count as used in the same
run. Otherwise a name is used when the analysis resolves an unqualified
occurrence of it (`vlie_analysis::references::file_references`) or a
documentation comment links to it (`{@link}`, `{@value}`, `@see`,
`@throws`, `@exception` and Markdown `[reference]`), whose names are
read with Java's identifier rules. An annotation of the package
declaration is an occurrence like any other. The thresholds apply only
when no shown unresolved-name diagnostic is left after the missing
imports, and never to a block that holds a comment or code besides its
imports.

#### Keeping names' meaning

A collapse or an expansion is made only when every unqualified name of
the file, the linked documentation names included, means the same in the
type and value namespaces under the new imports as under the old ones.
`vlie_resolve::import_map_with` resolves the hypothetical import list
and `vlie_resolve::java_file_scope` gives a name's file-scope meaning:
its single imports, then the types of the file's package, then every
on-demand import that offers it, then module imports. A collapse that
would make a name ambiguous, or would drop an import that shadows an
on-demand or `java.lang` type, is therefore refused and the old form
stays.

#### Expanding imports

`ExpandOnDemandImport` replaces one type or static on-demand import with
the single imports of the names the file uses from it, each at its
sorted position. It offers nothing when the package or type doesn't
exist or a name would change its meaning.

`ExpandStaticImport` qualifies the uses of a statically imported member
with its type's name. Offered on a static import, it covers every name
the import supplies; offered on a use, every use of that name. Each
spelling is resolved where the use stands. The type's simple name is
used when it reads there as that type and no variable or type parameter
takes it, adding the type import when the name is free. Otherwise the
qualified name is used when nothing at the use is a variable, type or
type parameter named as its first segment. When neither spelling reaches
the type from some use, the action is not offered. An enum constant in a
`case` label of a switch on its enum stays bare; every other `case`
expression is a use like any other. The static import is removed when no
use needs it any more.

#### Rewrites the analysis computed

`ReplaceText` reads `Diagnostic::replacement`, which the analysis fills
with the exact text that replaces the range, so offering the rewrite
needs no parse of the replacement. Resolve rejects a range that is
empty, past the end of the file or off a character boundary. The text is
applied as written, without a formatter pass, because the analysis
copies it from the source. When the rewrite names a type that needs an
import and no single-type import or on-demand import of its package
binds it, the same transaction adds the import through
`ImportBlock::edit`. The type is written in full where its simple name
means something else at the place, and the provider offers nothing where
the full name doesn't reach it either. As a sole `quickfix` code action
it is a `FixAll` member.

#### Java method annotations

The provider requires Java 5 or later for a superclass override and Java
6 or later for an interface-only implementation or override, including
annotation interfaces. Both listing and resolve check this condition
against the current compilation's release.

Omitting `@Override` is legal. Under `REQ-3429`, a Vlie-only diagnostic
defaults to off unless it almost always indicates a defect. The Java
provider uses `offer_range` independently of diagnostics. The cursor or
selection must lie between the first significant token (including
annotations and modifiers) and the end of the parameter list. A body,
constructor, static or private method, local or anonymous class and
record component accessor are ineligible.

The provider matches the method name range in its named class,
interface, enum or record to the member index in
`vlie_inference_bodies::overridden_methods`. A nonempty match identifies
a superclass override or interface implementation. An existing
annotation ending in `Override` blocks the action if it resolves to
`java.lang.Override` or is unresolved.

Resolve looks up the method's `SymbolId` in the current document and
repeats the checks. It inserts the annotation after documentation and
before the first declaration token, followed by the file's line ending
and the declaration's indentation. The annotation is `@Override` where
the simple name means `java.lang.Override` or nothing at the method, by
the scope check of "Writing types", else `@java.lang.Override` where no
type is named `java` there. The action is not offered where neither
spelling resolves.

### Extract local variable

`ExtractLocal` selects a complete expression from the full CST at the
range or cursor. Its `CodeActionData` records the significant byte range
and a hash of the expression text. Resolve checks the hash, expression
and movement constraints against the current CST and inferred type. A
changed selection is refused as `StaleContent` (`ContentModified` in
LSP). The action generates a Java local declaration or Kotlin `val` with
the language's CST constructors. It derives a name from the call or type
and avoids existing identifiers. Its insertion is immediately before the
enclosing block statement. The generated insertion is normalized using
the file's formatter settings and the expression is replaced separately,
preserving bytes outside the edits. The declaration insertion starts at
its line's indentation when the statement begins a line. When a new
import and declaration share an insertion offset, they form one edit
with the imports first.

The provider refuses assignment targets, incomplete expressions, field
initializers, annotation values, constructor delegation, and moves out
of conditional or repeated evaluation contexts. Expression bodies
without a block insertion point are refused. So is an argument whose
evaluation can change the value it is passed to, as in `h(n())` where
`n` assigns the property `h`. Replace all occurrences shares only
expressions built from primitive operations, literals and resolved
non-null local reads when intervening writes can be excluded. A
delegated variable and one that a lambda or a local class writes aren't
shared. The first evaluation supplies the initializer in the narrowest
common block that dominates all replaced occurrences. Nested conditional
blocks can reuse an earlier dominating evaluation, and bare blocks can
share an initializer when its evaluation is reached before any
intervening statement. Conditional sibling branches, loops, deferred
bodies, and exception boundaries cannot supply an outer initializer. A
write completing at an occurrence's end is a barrier to replacing a
later occurrence. The settings in `[refactor.extract_local_variable]`
control default occurrence replacement, Java `final`, and Java `var`
fallback. Kotlin declarations carry an explicit type when the place of
the expression can determine the type of the initializer: a numeric
constant, a call with inferred type arguments, a lambda, or a branch of
an `if`, `when`, `try` or `?:` that is one of these. An operand of
constant arithmetic has the type of the whole, as `1` in `1 + 2` where a
`Long` is expected. A Java constant that an assignment or a `return`
narrows (JLS 5.2) gets a variable of the narrower type. A constant
expression (JLS 15.29) that something else depends on gets a `final`
variable whatever the settings say, and `declare_final` set to `false`
is an `InvalidOption` for it. The elements of an array initializer
aren't offered.

A Java constant is depended on when it is one of these:

- an operand of a narrowed constant, the condition of a conditional
  expression included, or a constant of type `byte`, `short`, `char` or
  `int` that a lambda returns;
- the condition of a loop, which decides what is reachable (JLS 14.22),
  or a condition in a body that assigns a variable after its declaration
  (JLS 16);
- an `int` operand that gives a conditional expression the narrower type
  of the other operand (JLS 15.25);
- an operand of a string constant that `==` or `!=` compares (JLS
  3.10.5);
- the initializer of a field of a local or anonymous class;
- an operand of the initializer of a `final` local variable with one of
  these uses, or with one in a `case` label or an annotation, in a local
  or anonymous class too.

The extract-local conditions are exercised by
`tests/crates/vlie-ide-extract-tests/tests/it/extract_local.rs`,
`tests/crates/vlie-ide-extract-tests/tests/it/extract_local/constants.rs`
and
`tests/crates/vlie-ide-extract-tests/tests/it/extract_local/movement.rs`,
the provider fixtures in
`tests/crates/vlie-ide-tests/tests/it/code_action_harness/fixtures.rs`,
and the session checks in
`tests/crates/vlie-lsp-tests/tests/it/session/diagnostic_code_actions.rs`.

| Condition   | Selection and expected behavior                                                                                               |
| ----------- | ----------------------------------------------------------------------------------------------------------------------------- |
| repairs     | A Java or Kotlin expression in a block is moved into a local with a nonconflicting name.                                      |
| repairs     | Equivalent literal arithmetic or primitive local reads in a common block can share one binding.                               |
| not-offered | Incomplete expressions, assignment targets, field initializers, short-circuit operands and expression bodies are refused.     |
| keeps       | A write to a read local prevents sharing its next evaluation; the original comments and whitespace survive outside the edits. |
| gate        | An anonymous Java type uses `var` only at a release that supports it with that option enabled.                                |
| keeps       | An action whose expression changes before resolve is refused, and a command-applied edit carries refactoring metadata.        |

### Change signature (`vlie_ide_parameter_edits::change_signature`)

`RemoveParameter` and `MoveParameter` edit the parameter list of a Java
method or a Kotlin function and every call of it in Java and Kotlin
files, as one transaction. Constructors, lambdas, local functions,
members of local and anonymous classes and the top-level functions of a
script offer neither. The service also exposes
`change_signature::add_default_parameter`, which takes a Kotlin
function's `SymbolId`, the insertion index, and a complete typed
parameter declaration with its default. It returns a validated
transaction. The script call `tx.add_parameter` (`SPC-0330`) runs it.
Insertion checks its input before computing edits:

| `Refusal`             | Invalid insertion input                                                                    |
| --------------------- | ------------------------------------------------------------------------------------------ |
| `NotKotlin`           | A Java method.                                                                             |
| `ParameterPosition`   | An index past the end of the parameter list.                                               |
| `DuplicateParameter`  | A name already declared by a parameter of the function.                                    |
| `SyntaxError`         | Malformed parameter source, a missing type, or a `vararg`, `val` or `var` parameter.       |
| `MissingDefault`      | A typed parameter without a default expression.                                            |
| `DefaultDependency`   | A default that can read the inserted parameter or one after it.                            |
| `UnrepresentableType` | A type with a name that doesn't resolve in the function's scope, type parameters included. |
| `InvalidDefault`      | A default that Kotlin rejects at the parameter's place, or whose type isn't known.         |

`InvalidDefault` doesn't depend on who calls the function. The default
is inferred as the initializer of a variable of the parameter's type, in
a body of the function that binds the parameters before it. So
`b: Byte = 1`, a member and a smart cast are accepted, and a value of
another type, `null` for a type that isn't nullable, `null` or `1` for a
type parameter and an unresolved name are refused. These rules hold for
a default value alone:

- A `return`, `break` or `continue` stays inside the value.
- A suspending function is called only in a suspending lambda, also in a
  default of a suspending function.
- In a public `inline` function the value names public declarations and
  those with `@PublishedApi`, and no protected one. A parameter that is
  inlined takes a lambda, an anonymous function or a callable reference,
  isn't nullable, and is only called where it is inlined.

A default that declares a class or a `var` is refused too, because only
a body that a file holds has the types of such a declaration. A use of a
deprecated declaration or one that needs an opt-in isn't checked.

An offer reads the declaration and its override relation. It searches
for no calls. Resolve finds the function by its `SymbolId`, checks that
the parameter at the recorded index still has the recorded name, repeats
the checks of the offer, and then reads each use that
`references::find_references` gives and each that names the function by
an import alias. A file that several compilations read is edited once. A
missing function or another name at the index is `StaleContent`. Any
other obstacle is a `change_signature::Refusal`, which the transaction
error `TransactionError::Refused` carries and whose text the client gets
with `REQUEST_FAILED`. A refusal leaves every file unchanged
(`REQ-1440`).

#### Eligible declarations

Neither action is offered when something besides the calls fixes the
parameters. Resolve refuses for the same reasons.

| `Refusal`          | Condition                                                                                                                                                                       |
| ------------------ | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `SyntaxError`      | The declaration has a syntax error.                                                                                                                                             |
| `Generated`        | The file is generated, or a plugin declares the method.                                                                                                                         |
| `EntryPoint`       | The function is named `main`, or is a private `readObject` or `writeObject` with one parameter.                                                                                 |
| `Native`           | The function is `native` or `external`.                                                                                                                                         |
| `ExpectActual`     | The function or its class is `expect` or `actual`.                                                                                                                              |
| `Convention`       | The Kotlin function is `operator` or `infix`.                                                                                                                                   |
| `ContextParameter` | The Kotlin function has a context parameter.                                                                                                                                    |
| `Overrides`        | The function overrides or implements a member, a member overrides it, it has `override` or `@Override`, or a subclass inherits it as the implementation of an interface method. |
| `UnknownSupertype` | A supertype of the class of an overridable function doesn't resolve.                                                                                                            |
| `Lambda`           | The function is abstract, and a lambda can implement its interface or a subtype of it.                                                                                          |

`RemoveParameter` also needs a body (`NoBody`) in which nothing uses the
parameter (`Used`). A write, a use in a nested class or lambda, and a
name that spells the parameter and resolves to nothing count as uses.
The label of a named argument doesn't. A parameter whose type names a
type parameter of the function stays (`TypeArgument`), because its
argument can decide the type argument. `MoveParameter` doesn't move a
`vararg` parameter or a neighbor of one past the other (`Vararg`). A
Java receiver parameter, `A this`, stays first and is no neighbor.

#### Calls

Each use other than an import must be a call, or the rewrite is refused:
`NotACall` for a method or callable reference, an operator call or a
Kotlin property access of a Java accessor, `GeneratedCall` for a call in
a generated file, `SyntaxError` for a call with a syntax error, and
`ArgumentMismatch` for arguments that don't fit the parameters.
Arguments map to parameters by the rules of the calling language, with
the receiver of an extension and the continuation of a suspending
function that a Java call passes left alone. The Kotlin argument mapper
accounts for omitted defaulted parameters. Java overloads of
`@JvmOverloads` functions omit defaulted parameters from right to left,
including defaults before a required parameter. The Java references of
these generated methods map to the source function.

- **Add a defaulted parameter** keeps Kotlin callers as written when
  their arguments still map to the same parameters, including named
  arguments and trailing lambdas. The insertion is refused with
  `ArgumentMismatch` if it would change a Kotlin caller's argument
  mapping. Java callers retain the shortest available generated overload
  that accepts their existing arguments. Where an argument is needed for
  a defaulted parameter, the default is evaluated in the Kotlin
  declaration's scope and its Java literal is inserted. An
  unrepresentable or nonconstant default needed by Java refuses with
  `DefaultValue`. Java variable-arity calls are refused when an
  insertion would move their variable-arity parameter out of the last
  position.

Calls inside an argument are rewritten together with the call around
them. An argument moves with the comments before it and with the comment
that ends its line.

- **Remove** deletes each argument of the parameter, all of them for a
  `vararg` parameter, and a trailing lambda. An argument whose
  evaluation can run code, write a variable or throw is kept as a
  statement before the statement that holds the call. Removing an
  omitted default whose evaluation has effects is refused with
  `DefaultEffect`.
- **Move** swaps the two arguments. When the order of their evaluation
  can be told apart, or Kotlin reads a name in the second by a type that
  the first proves, as in `f(x!!, x.size)`, a Kotlin call of a Kotlin
  function names them and keeps their order, and any other call is
  refused with `EvaluationOrder`. Named arguments keep their place. A
  positional argument beside a named one, or after one that gets a name,
  takes the name of its parameter. A trailing lambda moves into the
  parentheses when its parameter stops being the last one. If one
  parameter is omitted, positional Kotlin arguments whose bindings would
  change take their parameter names. A Java overload that no longer
  accepts the same arguments receives a constant for the newly required
  default. The action refuses when swapping would change the order of
  effectful omitted defaults (`EvaluationOrder`) or put a parameter
  after a default that reads it (`DefaultDependency`).

A form that isn't known to be free of side effects counts as running
code. These are free of them: literals, lambdas, local variables,
fields, Kotlin properties with a backing field and no accessor of their
own that nothing can override, operators on primitive values, and a Java
`==` of two references. Reading a Java field through a value, array
access, casts, `!!`, unboxing, and division by anything but a nonzero
literal can throw. A Java argument for a Kotlin parameter that the JVM
passes as a primitive value, such as `Int`, is unboxed as for a Java
one. A kept statement would not unbox its value, so removing an argument
that is unboxed is refused with `NoStatement`. An operand of `==`, `&&`,
`||`, `?:`, a Kotlin `if` or an assignment counts as unboxed where the
language converts it to a primitive value. A string that takes in an
object, by `+`, `+=` or a template, runs its `toString`, and Kotlin's
`++` and `--` on an object run its `inc` and `dec`. Class initialization
isn't counted, and neither is which of two arguments throws first.

| `Refusal`           | Condition for a kept argument                                                                                                                                                                                                                                              |
| ------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `NoStatement`       | Java doesn't take the expression as a statement (JLS 14.8), it declares a pattern variable, the call unboxes it, or only the parameter gives a Kotlin lambda or a type argument of a Kotlin call its type, also in a branch that gives the value.                          |
| `NoStatementBefore` | The call isn't evaluated exactly once with a statement of a block: in a branch without braces, a loop header, a lambda or function with an expression body, the right side of `&&`, `\|\|` or `?:`, a safe call, a field initializer, or a `this(..)` or `super(..)` call. |
| `EvaluationOrder`   | Something evaluated before the argument in that statement depends on it, or it depends on that, also for the type of a name.                                                                                                                                               |

#### Conflicts

- `Shadowing`: the inserted Kotlin parameter may capture an existing
  name in the function body or a following default expression.
- `SignatureTaken`: another function of the class, or of the package for
  a top-level function, has the new erased parameters of the full
  signature or a generated overload, or the function would have the name
  and parameters of a record component's accessor or of a Kotlin
  property's accessor. A Kotlin function that isn't an extension also
  conflicts with a constructor that isn't private of a class of its name
  in the same package and module or the same class. An inserted type
  variable erases to its leftmost bound or `Object` in the declaration's
  scope.
- `WouldOverride`: a supertype, a workspace subtype or another supertype
  of one declares a method that the changed one would override or be
  overridden by, or that one class can't have beside it because the two
  have one erasure (JLS 8.4.8.3). The override relation of `SPC-0280`
  compares the new parameters, those of a generated overload included,
  as members of the class that has both methods. There a type variable
  stands for the argument the class gives it, and for its erasure
  through a raw supertype, so `f(Integer)` is free below `B<String>`
  with `f(T)`. A type that decides it and doesn't resolve refuses the
  change. In a Kotlin class a suspending function also conflicts with
  one of the same declared parameters that isn't. `kotlin.Any` is a
  supertype of a Kotlin interface here, so `equals(Any?)` and
  `hashCode()` are taken there too.
- `OtherOverload`: another overload in scope at a call takes the new
  number of arguments. Each change also checks the calls of other
  overloads in the declaring package, class, and related classes that
  take a number of arguments the changed function takes. When the
  changed function is in the overload scope of such a call and its
  argument shapes fit the new parameter list or Java projection, the
  change is refused. This search is limited to overloads from those
  declarations; calls of independently imported overloads outside them
  can change their binding. Types aren't compared, so this can refuse a
  call that would keep its target.
- `UnresolvedCall`: the overloads in scope at a call aren't known.
- `Unnameable`: a positional argument that needs a name is for a
  `vararg` parameter.

`RemoveParameter` also deletes the parameter's `@param` tag from the
function's Javadoc or KDoc comment. A documentation link that writes the
parameter types, such as `{@link Box#size(int, int)}`, stays as written.

The conditions are exercised by
`tests/crates/vlie-ide-parameter-edits-tests/tests/it/`, the provider
fixtures in
`tests/crates/vlie-ide-tests/tests/it/code_action_harness/fixtures.rs`,
and the session checks in
`tests/crates/vlie-lsp-tests/tests/it/session/diagnostic_code_actions.rs`.

| Condition   | Selection and expected behavior                                                                                                                                                          |
| ----------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| repairs     | The cursor in an unused parameter removes it from the declaration and from every Java and Kotlin call.                                                                                   |
| repairs     | The cursor in a parameter with a neighbor swaps the two in the declaration and in every Java and Kotlin call.                                                                            |
| not-offered | A used parameter isn't removed, and a function in an override relation or with fixed parameters offers neither action.                                                                   |
| keeps       | An argument with side effects becomes a statement, or the action is refused where that would change the evaluation order. Named Kotlin arguments keep their order.                       |
| keeps       | Comments, line breaks and trailing commas of the other parameters and arguments stay (`REQ-1442`).                                                                                       |
| repairs     | A defaulted Kotlin parameter is inserted without changing the existing Kotlin argument bindings. Java calls keep a matching generated overload or receive the evaluated default literal. |
| keeps       | Named Kotlin arguments and omitted defaults keep their bindings when parameters move or are removed. Java calls use the corresponding generated overload.                                |
| gate        | Both actions are offered at every language level and need no import.                                                                                                                     |

### Java change signature (`vlie_ide_change_signature::refactor_signature`)

`ChangeSignature` (`refactor.rewrite`, identifier `change-signature`)
edits a Java method or constructor across its workspace override family
and every Java and Kotlin call site in one validated transaction. It is
offered when the cursor or selection lies on a workspace Java method or
constructor declaration header or on a Java call (`CALL_EXPR`,
`NEW_EXPR`, `this(...)`, or `super(...)`) to one.

#### Options

`ChangeSignature::options` exposes the seven options of `option_specs`
(five for constructors, omitting `name` and `return_type`) as
`RefactoringOption`s, each with the current declaration value as its
default (`access`, `keep_delegating_overload`, and `keep_side_effects`
as `OptionKind::Choice`; `name`, `return_type`, `parameters`, and
`throws` as `OptionKind::Text`).
`ChangeSignature::requires_input_prompt` returns `true`, so editors
without `experimental.vlieInputRequest` are not offered the action.
Answers are stored in `CodeActionData::ChangeSignature::options`
(`BTreeMap<SmolStr, SmolStr>`) and parsed by
`ChangeSignatureOptions::from_answers`.
`ChangeSignature::compute_with_options` merges CLI `key=value` options
into the action's answers before calling `change_signature_with_answers`
(the shared entry point of the provider and of the script call
`tx.change_signature`, `SPC-0330`), refusing duplicate keys, unknown
keys (naming the key), and malformed values (naming `parameters` for
malformed parameter lists):

| Key                        | Meaning and syntax                                                                                                                                                                                                                                                                                                                                                                                             |
| -------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`                     | New Java method identifier (cannot change on a constructor).                                                                                                                                                                                                                                                                                                                                                   |
| `return_type`              | New Java return type or `void` (methods only; refused on a constructor).                                                                                                                                                                                                                                                                                                                                       |
| `access`                   | One of `public`, `protected`, `package`, or `private`.                                                                                                                                                                                                                                                                                                                                                         |
| `parameters`               | Top-level comma-separated list (commas inside `<...>`, `(...)`, `[...]`, `{...}`, strings, and char literals do not split entries; empty means zero parameters). Entries are `#<index>` (keep), `#<index> :<name>` (rename), `#<index> <type> <name>` (retype/rename, with optional `...`), `<type> <name>` matching an existing parameter, or `<type> <name> = <default>` (add). Omitted indices are removed. |
| `throws`                   | Top-level comma-separated list of exception types (empty removes the `throws` clause).                                                                                                                                                                                                                                                                                                                         |
| `keep_delegating_overload` | `"true"` or `"false"` (default `"false"`). Keeps the old signature as a delegating method or constructor and leaves callers and method/callable references untouched.                                                                                                                                                                                                                                          |
| `keep_side_effects`        | `"true"` (default: hoist side-effecting removed arguments as statements), `"false"` / `"drop"` (drop), or `"refuse"` (refuse with `EvaluationOrder`).                                                                                                                                                                                                                                                          |

#### Override family, clash, and body checks

- `override_family(db, view, symbol)` resolves the connected override
  family across workspace sources: overridden methods above, workspace
  overriders below (including anonymous classes, local classes, and
  workspace Kotlin overriders), sibling overrides, and interface methods
  implemented through workspace subtypes. Constructors and `private` or
  `static` methods form a singleton family. Any member outside workspace
  sources refuses with `Refusal::LibraryMember` (`REQ-1440`). Generated
  declarations, syntax errors, `native`/`external`, `expect`/`actual`,
  entry points (`main`, private serialization hooks), Kotlin default
  values or `@JvmOverloads`, and unresolved supertypes on overridable
  members also refuse before any edit. A method that may belong to the
  family and may not, because a type of its parameters doesn't resolve,
  refuses with `Refusal::InvalidOption`.
- A new name has to be one that the Java release of each file with a
  declaration, call, reference or import of the method takes there. From
  Java 14 on, no call without a qualifier can name `yield` (JLS 3.9), so
  it refuses with `Refusal::InvalidOption`, and so does a kept overload
  that would call the changed method by that name.
- Java's rules for the declarations come first. Changing the functional
  shape of an abstract method that a lambda can implement, or removing a
  checked exception from it, refuses with `Refusal::Lambda` even with
  `keep_delegating_overload`. An access the declaration can't have
  refuses with `Refusal::InvalidAccess`: `public` or `protected` on an
  enum constructor, `protected` or package-private on an interface
  member, package-private on a method whose family spans packages,
  `private` on an abstract or overridden method, and less than its
  record's access on a canonical constructor. A record's canonical
  constructor keeps its parameters and has no `throws` clause, and a
  component's accessor keeps its whole signature.
- `signature_clash(db, family, sig)` compares each member of the family
  with the other methods of its own class by canonical parameter
  erasures (`vlie_inference_bodies::erased_parameter_names` and
  `parameter_erasure_name`), treating `T...` (including `int[]...`) as
  an additional array dimension. A clash with an existing overload or
  generic erasure in the same class, a record component accessor, or the
  old signature under `keep_delegating_overload` refuses with
  `Refusal::SignatureTaken`. Methods of supertypes, workspace subtypes
  and classes that a subtype joins to the member's are compared by
  `implementation::ChangedMethod`, as the class that has both reads
  them, with the arguments it gives type variables. One that would
  override the other or have its erasure, and one that a type that
  doesn't resolve decides, refuses with `Refusal::WouldOverride`, and so
  does the accessor of a Kotlin property there.
- A new name, a changed parameter list or a kept delegating overload
  gives callers another overload. Each Java and Kotlin call, constructor
  call and method reference that can see it is resolved again beside it,
  by the applicability and specificity rules that inference has for the
  caller's language. One that would mean the changed method, be
  ambiguous, or no longer find its method because a nearer class or
  import now has that name refuses with `Refusal::OtherOverload`. An
  overload that wins no call changes nothing. Such a call can find its
  method through the class around it, a static import, a Kotlin import
  with or without an alias, or a typealias of the class it creates. An
  import that names a method comes before the package of a Kotlin file,
  and that one before an import of a whole class.
- The calls of the changed method itself are resolved among the other
  overloads with their new arguments
  (`vlie_inference_bodies::moved_calls`), and refuse with
  `Refusal::OtherOverload` where another one takes them or none is the
  most specific. Where another overload takes as many arguments, a
  Kotlin call with named arguments, and one that gets a default whose
  type only the called method decides, such as `null` or an integer
  constant, refuse too.
- A method reference that means one of several methods tells the choice
  of the method around it less (JLS 15.13.1, 15.12.2.2). A body with a
  reference that a new overload can compete for is inferred with that
  overload, and a call around the reference that would mean another
  method, or that inference can't decide any more, refuses with
  `Refusal::OtherOverload`.
- A method reference through a class (`B::f`) can mean a method that
  takes every argument of its function type, or one that is called on
  the first and takes the rest. A Java reference refuses with
  `Refusal::OtherOverload` where the change gives it a static method of
  the first kind beside an instance method of the second (JLS 15.13.1).
  A Kotlin reference takes the static method then, so it refuses only
  where that isn't the one it means. An instance method of the first
  kind and a static one of the second don't compete.
- Every family member's body is checked before call rewriting: removing
  a parameter that is still referenced refuses with `Refusal::Used`.
  Adding or renaming a parameter refuses with `Refusal::InvalidOption`
  if an overrider's parameter or a local or pattern variable in the body
  has the name, or if the body uses the name for something else: a field
  or property, a local around the class, or a class or package that the
  parameter would obscure (JLS 6.4.2). Body parameter renames and the
  new declaration headers are recorded into each file's shared edit
  buffer before call rewriting, so recursive and `super.` calls inherit
  the renamed identifiers, and an overrider inside an argument moves
  with it.
- A parameter or result of another type has to fit the code around it,
  in Java and Kotlin: each argument that a call passes, each use of the
  result, each `return`, and each use of a retyped parameter in the
  body. A use whose requirement isn't known counts as one that doesn't
  fit, and a type variable fits only itself and the class types above
  it: what a call gives the variables of the class or method isn't read.
  A Kotlin integer constant has the type that its value and the new type
  give it, so `2147483648` fits `long` and not `int`. A constant that a
  Java method returns is narrowed to `byte`, `short`, `char` or its box
  by its value (JLS 5.2), that of a constant variable included. Java
  narrows no constant that is an argument.
- `vlie_inference_bodies::inference_with_changes` then infers each body
  that reads a changed type, and the bodies of the classes it declares,
  with the new types, a subtype of the old one included. A body refuses
  the change when it gets a new error, when a call, field, constructor,
  reference or operator resolves to another declaration, when a type is
  no longer known, or when a number becomes another text in a string, a
  division becomes a floating-point one, or `==` compares identity in
  place of numbers. A method that overrides the old target, or is
  overridden by it, is the same one, and so is a library's version for a
  wider integer, such as `println(long)` for `println(int)`. A Kotlin
  function or property without a written type keeps its type.
- The change refuses with `Refusal::InvalidOption`, which names the file
  and line. An argument that would become the whole array of a new
  `vararg` parameter refuses as well, and so does a call that passes
  other than one argument for a parameter that stops being one. A Kotlin
  overrider whose return type is inferred refuses a new result.
- A changed `throws` clause names subclasses of `Throwable`. Each body
  that throws a removed checked exception, and each caller's `catch`
  clause that would catch nothing without it, refuses with
  `Refusal::InvalidOption`. A caller that neither catches nor declares
  an added one refuses with `Refusal::UnhandledException`. The calls
  inside the family's own bodies count what those newly declare. A
  constructor that begins with neither `this(...)` nor `super(...)`, a
  default constructor included, calls the superclass constructor without
  arguments and throws what it throws, and so do the field initializers
  and initializer blocks that run in it. A method reference or lambda
  handles what the method of its functional interface throws.
- The checked exceptions that an added parameter's default expression
  throws count at each call that evaluates it as those of the call do.
  The delegating overload evaluates it in place of the callers and
  declares them.

#### Declarations, delegating overloads, and calls

- Java declarations are edited surgically: only changed access keywords,
  return types, names, parameter lists, and `throws` clauses are
  replaced, preserving annotations, comments, receiver parameters,
  C-style array dimensions on untouched parameters, and surrounding
  layout byte-for-byte (`REQ-1442`). Semantic types are resolved with
  both class and method type parameters in scope, adapted across generic
  subtypes and method type-parameter renamings via
  `vlie_inference_bodies::adapt_member_type`, and printed strictly
  through `vlie_ide_edit::types::TypeWriter` (refusing with
  `Refusal::UnrepresentableType` if out of scope rather than pasting raw
  text), adding required imports per file via `import_edit`. The
  `@param` tags of Javadoc and KDoc comments are removed or renamed to
  match parameter changes. An interface method gets `default` instead of
  `private`, and the reverse, where its access changes that way.
  Workspace Kotlin overriders update their signatures, visibility
  (widening `protected`/`internal`/`private` to `public` when the Java
  base widens to `public`), parameter annotations/modifiers/`vararg`
  toggles, and block or expression bodies in the same transaction.
- An added parameter's default expression is read in the declaring
  class: literals, unary, binary, conditional and cast expressions,
  static fields, static calls, constructor calls, and, for Java callers
  only, lambdas and method references.
  `vlie_inference_bodies::detached_java_argument` infers the whole
  expression there against the parameter's type, lambda bodies included,
  and an error in any part of it refuses the change. The expression has
  to fit the parameter as an argument does, which narrows no constant:
  `byte x = 1` needs a cast. An expression with a part whose type or
  declaration isn't known, an instance member, arguments that no
  overload or several take, `this`, a `switch` or a class body refuses,
  and so does one that nests more than 128 levels.
- Each caller gets the text that means the same there. A static member
  is qualified with its class and types are written by `TypeWriter` with
  their imports. Kotlin callers get Kotlin literals of the parameter's
  type (`010` is `8`, `0` for a `double` is `0.0`, a text block is a
  string), `T(...)` for `new T(...)`, and
  `java.lang.String.valueOf(...)` for a class that Kotlin maps to its
  own.
- A caller refuses a default that it can't have. The Java features of
  the expression are checked against the release of each file that gets
  it, so a text block isn't written into a Java 11 file, and a library
  class or member has to exist in the class library that the file
  compiles against. The caller has to have access to each member, and
  must have no variable with the name of one that the expression
  declares, as a lambda does with its parameters. A Kotlin caller also
  needs a Kotlin form. Each of these refuses with
  `Refusal::InvalidOption`.
- With `keep_delegating_overload`, the delegating overload checks return
  and parameter assignability to the new signature, strips only
  `@Override` / `java.lang.Override` (preserving other annotations),
  propagates newly added `throws` types, and leaves callers and
  method/callable references untouched (while still checking Java
  callers and method references for newly added checked exceptions). A
  call or reference through `super`, with type arguments or a class name
  before it as well, moves to the new signature, or is refused as a
  reference, since the delegating overload would call the overriding
  method again. A standalone method or base class emits a delegating
  method forwarding old parameter names and rendered defaults; an
  interface root on Java 8+ emits a `default` delegating method; a
  constructor emits a `this(...)` delegating constructor. An overload
  whose own call could mean itself, and one that a class would inherit
  from two interfaces, refuse with `Refusal::InvalidOption`.
- Without `keep_delegating_overload`, Java method references and Kotlin
  callable references whose functional shape changes refuse with
  `Refusal::MethodReference`, whatever else the new name means there;
  name-only changes update the referenced name. Renaming a method also
  updates static Java imports and Kotlin member imports: in place where
  the import brings nothing else, and with a second import beside it
  where another overload or a field of the old name remains. A call by
  simple name that would mean the method of a nearer class refuses with
  `Refusal::InvalidOption`.
- Java calls (`CALL_EXPR`, `NEW_EXPR`, `this(...)`, `super(...)`, and
  `ENUM_CONSTANT` constructor invocations) and Kotlin calls
  (`KT_CALL_EXPR`, positional and named arguments, trailing lambdas, and
  the superclass constructor calls of classes, object expressions and
  secondary constructors) are checked for caller access on access
  narrowing (`InvalidAccess`), enclosing `try`/`catch` or `throws`
  coverage for newly added checked exceptions (`UnhandledException`),
  and the other overloads that could take them (`OtherOverload`, or
  `UnresolvedCall` where those aren't known), then rewritten innermost
  first in one transaction. Parameter and argument lists keep their line
  breaks, and each comment stays with its item. A Kotlin superclass
  constructor call that several constructors of the class can take by
  its number of arguments refuses with `Refusal::UnresolvedCall`. When a
  constructor without parameters gains required ones, each explicit
  constructor of a direct workspace Java subclass that calls it without
  saying so gets a `super(...)` call; a class without a constructor to
  write it in, and a Kotlin secondary constructor without a delegation,
  refuse with `Refusal::InvalidOption`.
- Removed side-effecting arguments follow `keep_side_effects`. Reordered
  positional arguments with conflicting side effects introduce fresh
  locals before the enclosing statement in their original evaluation
  order (Java locals built with `make::local_variable` and typed through
  `TypeWriter`; Kotlin locals built with `kotlin::make::property`). The
  order also counts where Kotlin compiles one argument only after
  another, as `x.length` after `x!!`. An argument that can't stand as a
  statement, a removed one that the call unboxes, and a Kotlin one whose
  type comes from the parameter refuse with `Refusal::NoStatement`. A
  dropped argument that assigns a local or proves a type for other code
  refuses with `Refusal::EvaluationOrder`. Kotlin calls using named
  arguments keep their evaluation order in place, name each argument by
  the parameters of the override that they call, drop removed arguments,
  and append named defaults for added parameters. Kotlin names that are
  hard keywords are written in backticks.

Additional `change_signature::Refusal` variants for `ChangeSignature`:

| `Refusal`             | Condition                                                                                                   |
| --------------------- | ----------------------------------------------------------------------------------------------------------- |
| `LibraryMember`       | An overridden or overriding member in the family lives outside workspace sources.                           |
| `MethodReference`     | A Java method reference or Kotlin callable reference would change its functional shape.                     |
| `InvalidOption`       | An option is malformed, or code that the message names would not compile or would change its meaning.       |
| `InvalidAccess`       | The requested access modifier is not permitted for the declaration, override family, or an existing caller. |
| `UnrepresentableType` | A semantic type needed for a declaration, default expression, or hoisted local cannot be written in scope.  |
| `UnhandledException`  | A Java caller or method reference does not catch or declare a newly added checked exception.                |
| `NoChange`            | The requested signature is identical to the current signature.                                              |

The conditions are exercised by
`tests/crates/vlie-ide-change-signature-tests/tests/it/change_signature_public/typed_contract.rs`,
`tests/crates/vlie-ide-change-signature-tests/tests/it/change_signature_public/callers.rs`,
`tests/crates/vlie-ide-change-signature-tests/tests/it/change_signature_public/defaults.rs`,
`tests/crates/vlie-ide-change-signature-tests/tests/it/change_signature_public/typed_contract/edge_cases.rs`,
`tests/crates/vlie-ide-change-signature-tests/tests/it/change_signature_public/imports.rs`,
`tests/crates/vlie-ide-change-signature-tests/tests/it/change_signature_public/names.rs`,
`tests/crates/vlie-ide-change-signature-tests/tests/it/change_signature_public/overloads.rs`,
`tests/crates/vlie-ide-change-signature-tests/tests/it/change_signature_public/own_calls.rs`,
`tests/crates/vlie-ide-change-signature-tests/tests/it/change_signature_public/typed_contract/rewrites.rs`,
`tests/crates/vlie-ide-change-signature-tests/tests/it/change_signature_public/typed_contract/safety.rs`,
`tests/crates/vlie-ide-change-signature-tests/tests/it/change_signature_public/thrown.rs`,
`tests/crates/vlie-ide-change-signature-tests/tests/it/change_signature_public/types.rs`,
and the provider fixtures in
`tests/crates/vlie-ide-tests/tests/it/code_action_harness/fixtures.rs`.

| Condition   | Selection and expected behavior                                                                                                                                         |
| ----------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| repairs     | Adding a parameter with a default updates the declaration, overriders, cross-package imports, and every Java and Kotlin call (`REQ-9802`).                              |
| repairs     | Retyping, renaming, changing return type, widening access, and updating `throws` update the override family, body parameter references, Javadoc `@param`, and calls.    |
| repairs     | Reordering side-effecting arguments introduces locals in original evaluation order in Java and Kotlin positional calls; named Kotlin arguments preserve order in place. |
| repairs     | With `keep_delegating_overload`, the old signature delegates (including `default` on Java 8+ interfaces and `this(...)` on constructors) and callers stay untouched.    |
| not-offered | Library overrides, overload and erasure clashes, illegal access, and changed method or Kotlin callable references refuse before any edit (`REQ-1440`).                  |
| keeps       | Untouched code, comments, and leading annotations remain byte-identical (`REQ-1442`).                                                                                   |
| gate        | Interface delegating overloads require Java 8+; private interface methods require Java 9+.                                                                              |

### Writing types (`vlie_ide_edit::types`)

A refactoring starts from semantic types and writes source (`REQ-8359`).
`type_node(db, file, Scope { at, slot }, ty)` gives the type node of the
file's language, built with
`vlie_parse_queries::ast::{java,kotlin}::make`, and the qualified names
the edit has to import. `import_edit` turns those names into one
`ImportBlock::edit` laid out by the file's format options. `TypeWriter`
writes the several types of one edit at one place, so the imports of one
type are known to the next. `Slot::Local` is the type of a local
variable with an initializer; `Slot::Other` is any other type position.

#### Names and scope

A type that resolves to another class at its new place changes the
program's meaning (`REQ-1440`), so each class name is checked at `at`.
The innermost binding of a simple name wins (JLS 6.4.1): type
parameters, local classes declared before the place, the member types of
each enclosing class, then what the file's imports, package and default
imports give. For a named class its own member types come first, then a
Kotlin typealias that the class or a superclass declares, its
companion's classes and the member types it inherits. A name two
supertypes each give is ambiguous and counts as another binding, as does
any member of a supertype of a local or anonymous class. A type
parameter or local class is the one meant only where its own declaration
binds the name, not a namesake in a sibling block or method.

The name written starts at the outermost class that carries type
arguments or encloses an inner class, else at the class itself, and the
writer takes the first of these spellings that applies:

1. The simple name, where it means that class.
2. The simple name with an import, where the name is free: no binding at
   the place, no import or earlier written type under it, no earlier
   qualified name starting with it, no type of that name declared
   anywhere in the file, and nothing else it means at file level. A
   class of the unnamed package is never imported, and neither is one
   that only the code at the place can access.
3. The qualified name, where its first package segment names no type,
   one that an earlier written type imports included.

A source typealias of the name counts as another binding in Kotlin; a
standard library alias of a Java class names that class.

Access is checked for the class and each class around it from the place
(JLS 6.6). A private member class is visible inside its top-level class
in Java and inside its containing class in Kotlin. A protected member
class is visible inside a subclass of its containing class, and in Java
in its package. A type is refused with `Unrepresentable` when:

| Refusal        | Cause                                                                                                                           |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------- |
| `Shadowed`     | No spelling resolves to the class at the place                                                                                  |
| `Inaccessible` | The class or a class around it is not visible at the place                                                                      |
| `OutOfScope`   | A type parameter or local class the place doesn't see, static contexts included                                                 |
| `Anonymous`    | An anonymous class or object                                                                                                    |
| `Intersection` | An intersection, except Kotlin's `T & Any`                                                                                      |
| `NotDenotable` | The type of `null`, an unresolved type, an inference constant or variable, a Kotlin capture, or a type nested more than 64 deep |
| `Void`         | Java's `void`, which is a method result and no type node                                                                        |
| `InvalidName`  | A name that the language level reserves                                                                                         |

#### Java

Each node of the type is read as Java reads it when the writer reaches
it (`vlie_inference_bodies::type_node_for_java_source`), so
`kotlin.collections.List<Int>` is `java.util.List<Integer>` and
`IntArray` is `int[]`. A wildcard argument is `?`, `? extends B` or
`? super B`. A captured variable as a type argument is the wildcard with
its bound, `?` where the bound is `Object` or an intersection; anywhere
else it is the erasure of its upper bound. A capture met again inside
its own bound is `?` or `Object`. `Slot::Local` is `var` when the file's
release is 10 or later, which needs no names and has no depth bound. The
whole type is still checked, the bounds of captures, platform types and
aliases included: intersections, anonymous classes, `void`, unresolved
types, inference constants and variables and `null` are refused. An
intersection that bounds a captured variable is accepted, and its parts
are checked.

#### Kotlin

Each node of the type is read as Kotlin reads it when the writer reaches
it (`vlie_inference_bodies::type_node_for_kotlin_source`), so `int` is
`Int`, `java.lang.String` is `String` and `java.util.List` is
`MutableList`. Nullable and platform types take `?`; a platform type
takes the classifier of its lower bound. Arguments are written plain,
`out`, `in` or `*`, and a raw Java class takes `*` for each parameter.
Function types keep their receiver, parameters and `suspend`.

### Import block model (`vlie_ide_edit::imports::ImportBlock`)

`crates/ide/vlie-ide-edit/src/imports.rs` parses a file's import block
directly from its CST (`PACKAGE_DECL`/`KT_PACKAGE_DIRECTIVE`,
`IMPORT_DECL`/`IMPORT_MODULE_DECL`/`KT_IMPORT_DIRECTIVE`) and serves
completion auto-import, `AddImport`, `RemoveImport`, `OrganizeImports`,
`FixAll`, and `file_moves.rs`:

- **Ordering and idempotency**: `ImportBlock` delegates import
  comparison, section grouping, and statement rendering to
  `vlie_formatter::imports::ImportLayout` (`SPC-0340`). A single import
  insertion uses that rendered statement and section directly. The
  transaction validates the resulting source syntax. By default, Java
  places `ImportGroup::Module` first, followed by `ImportGroup::Type`
  (single-type and on-demand) and `ImportGroup::Static`, sorted by path
  within each group and separated by a blank line;
  `static_imports = "first"` puts the static group before the type
  group. Kotlin sorts all imports in path order (`ImportGroup::Type`,
  preserving `as` aliases); `alias_imports = "last"` moves aliased
  imports to a trailing section after the others, separated by a blank
  line. The caller passes the layout of the file being edited
  (`FormatOptions::imports`, from `[format.java]` or `[format.kotlin]`,
  `SPC-0770`; Kotlin scripts use `[format.kotlin]`) to `edit`,
  `edit_repathing`, and `organize`, so add-import, completion imports,
  Fix all, organize imports, and file-move rewrites order a block one
  way. Every added import is inserted at its exact sorted position
  (`REQ-9934`) so organizing a block immediately after an add changes no
  order under any layout (`REQ-3313`). With no on-demand threshold set,
  it is a no-op. A configured threshold is applied by organize imports
  alone, so organizing may then collapse or expand the imports once, and
  organizing again changes nothing. The `Organize imports` offer
  compares the block with the layout of its own file, so a block
  organized under that layout offers nothing; `code_actions` takes the
  layout lazily, and only a source action that orders imports reads it.
- For Kotlin imports with the same path, an unaliased import sorts
  before aliased imports. Insertion and organization use the same
  comparison and section rules.
- **Edit normalization (`crates/ide/vlie-ide-edit/src/formatting.rs`)**
  applies `format_range`, with the `FormatOptions` of the file the
  transaction edits, to a temporary Java, Kotlin, or Kotlin script
  document containing the replacement from `fixes::transaction_of`, the
  import rewrites, or the Fix all batch's import-block edit. The service
  incorporates the result only when the entire formatted range lies
  within the replacement. Deletions and all bytes outside the
  replacement stay untouched. The result ends its lines as the
  replacement does, and an import edit as the file does.
- **Minimal edits (`edit`, `edit_repathing`)**: Removes, repaths, and
  inserts imports as one non-overlapping spliced `(TextRange, String)`
  edit while preserving untouched lines and comments. Comments that
  start on the line of an import or of the package declaration after it
  belong to it, however many lines they cover, and so do those before
  the first import on its line. A documentation comment before another
  declaration belongs to that declaration. An added import goes below
  the comments after an import and above those before one, and never
  into a comment without an end. An import that gets a new path takes
  its comments along, those between its tokens included. Removing an
  import leaves them. Code that follows an added import on its line goes
  to the next line where it would continue a Kotlin import without a
  semicolon or fall into a line comment. When a file has no package
  declaration, inserts after `header_end` (shebang, Kotlin `@file:`
  annotations, and leading comments separated by a blank line). When
  deleting the last remaining import empties the block, removes the
  trailing blank line.
- **Kotlin names in backticks**: An import that Kotlin code gets is
  written with backticks around each name Kotlin reads only in them, as
  in ``import a.`in`.B`` for a type of the Java package `a.in`.
  `conflicting` and `imports_type` compare names without the backticks.
  A path with a name that backticks can't write either, such as one with
  a colon, breaks the file's syntax, and `import_transaction` refuses
  it.
- **Organized text (`fixes::organized_text`)**: Returns the file's text
  with its import block organized under the given `FormatOptions`, or
  `None` when the block is organized already or can't be organized.
  `vlie fmt --organize-imports` calls it with the file's diagnostics and
  `vlie_analysis::unresolved_name_diagnostics`, which the analysis hides
  for a file with an incomplete classpath or outside the default build,
  and skips a file whose lexing or parse reports a finding (`SPC-0750`).
- **Organize (`organize`)**: Takes the imports to remove and to add and
  rewrites from the first import declaration to the last (or deletes the
  full lines when empty), returning `None` if no change is needed. When
  a comment or code lies between two imports, or the first or last one
  has a comment on its line, it only inserts the added imports, because
  ordering the block would drop that text or hand it to another import.
  Kotlin reads an import below a declaration and reports it, so code can
  lie there. A comment on a line above the first import stays at the top
  of the block.

### LSP integration (`crates/app/vlie-lsp/src/actions.rs`)

```mermaid
flowchart LR
 Req["textDocument/codeAction"] --> Shown["Shown::report (server-side diagnostics)"]
 Shown --> Filter["Filter by range, context.only, Automatic trigger"]
 Filter --> Svc["vlie_ide_code_actions::code_actions::code_actions"]
 Svc --> D1["Delivery::Resolve (data only -> codeAction/resolve)"]
 Svc --> D2["Delivery::Command (vlie.applyCodeAction -> workspace/applyEdit)"]
 Svc --> D3["Delivery::Eager (inline WorkspaceEdit)"]
```

- **Server capabilities (`actions::options`)**: Advertises
  `codeActionKinds` derived from the session registry's `offered_kinds`
  (by default `quickfix`, `source.organizeImports`, `source.fixAll`,
  `refactor.rewrite`, `refactor.extract`), `resolveProvider: true`, and
  LSP 3.18 `documentation` entries invoking `vlie.explainActionKind`
  (registered in `crates/app/vlie-lsp/src/commands.rs`, `REQ-9876`) for
  clients declaring documentation support. Clients without code action
  literal support receive a boolean provider and command results.
- **Diagnostics source and filtering**:
- Library documents return an empty action list.
- Uses server-side `Shown::report(db)` (`file_diagnostics`) rather than
  trusting client-supplied `context.diagnostics` (`REQ-1467`), ensuring
  actions match configured, view-merged diagnostics shown to the client
  (`REQ-9925`).
- Passes only diagnostics intersecting the requested range to `quickfix`
  code action providers (`REQ-1462`), and passes all `shown` diagnostics
  to source actions.
- Filters kinds by `context.only` using whole dot-separated segment
  matching rather than raw string prefixes (`source` matches `source.*`,
  `refactor` matches `refactor.*`, `REQ-1464`, `REQ-9804`), so an
  invalid prefix such as `source.f` never matches `source.fixAll`.
- Suppresses `source.*` actions when `triggerKind == Automatic` and
  `context.only` is omitted (`REQ-9940`).
- **Three-tier edit delivery (`Delivery::of`, negotiated once at
  `initialize`)**: Deferring `CodeActionProvider::compute` to
  `codeAction/resolve` (or `vlie.applyCodeAction`) avoids paying
  edit-computation cost on every cursor move when the editor queries
  `textDocument/codeAction` to show the lightbulb.

1. `Delivery::Resolve` (literal, data and edit resolve support): omits
   `edit` and attaches versioned `ResolveData` (`v: 3`, document URI,
   `ContentHash`, `ResolveItem::Action { title, code_action, anchor }`).
   The action payload field is `codeAction` on the wire.
2. `Delivery::Command` (`apply_edit` without literal edit resolve):
   attaches command `vlie.applyCodeAction` with `[data]` (`REQ-9941`).
   Running it computes the edit on current text, sends
   `workspace/applyEdit` (marking
   `WorkspaceEditMetadata { is_refactoring: Some(true) }` when
   supported, `REQ-9872`), and shows an error message if the client
   rejects the edit (`REQ-9871`).
3. `Delivery::Eager` (literal support, neither edit resolve nor apply
   edit): computes `WorkspaceEdit` inline during
   `textDocument/codeAction` (`REQ-1463`, `REQ-8756`), omitting actions
   whose edit fails. A client with neither literal support nor apply
   edit obtains an empty list without computing actions.

- **Capability filtering
  (`crates/app/vlie-lsp-protocol/src/capabilities.rs`)**: Strips
  `isPreferred` when the client lacks `isPreferredSupport` (`REQ-9933`),
  and degrades `CodeAction` literals to `Command`s when the client lacks
  `codeActionLiteralSupport`.
- **Startup (`REQ-8807`, `REQ-1227`)**. Before `FullSemantic`,
  `codeAction/resolve` returns the incoming action unchanged and a valid
  `vlie.applyCodeAction` command returns `null` without sending
  `workspace/applyEdit`. Once ready, directly invoked action commands
  refuse with `RequestFailed` when the client does not support
  `workspace/applyEdit`.
- **Resolve and staleness (`codeAction/resolve`)**:
- Unknown or incompatible `ResolveData` returns the action unchanged.
- A newly resolved edit requires the client to declare literal, data and
  edit resolve support. An action carrying an edit already returns
  unchanged.
- If the document's `ContentHash` still matches `ResolveData`, actions
  that can proceed with partial diagnostics call `compute_code_action`
  directly, with the file's settings resolved on the request worker from
  the nearest `.vlie.toml` or user configuration, and `.editorconfig` as
  formatting does (`SPC-0340`, `REQ-3313`). `Delivery::Eager` resolves
  them once per request and only when an action's edit is computed.
- For a `quickfix` code action,
  `ActionAnchor { code: SmolStr, args: Vec<SmolStr>, ordinal: u32, count: u32 }`
  records the zero-based occurrence and total count among **all** shown
  diagnostics with that code and arguments. On changed text or for an
  import-removal `quickfix` code action, both resolve and command
  delivery require the same count and re-offer `quickfix` code actions
  for that occurrence alone. The title must still match (`REQ-9921`).
- Source actions use the current whole-file report and match kind and
  title. A rewrite revalidates the method symbol. A range refactoring
  revalidates the expression range and text hash. None carries a
  diagnostic anchor.

### Actions with options (`crates/app/vlie-lsp/src/refactor_options.rs`)

An action whose data declares options is listed with no `edit` and no
`data`, and with the command `vlie.refactorWithOptions` and the action's
`ResolveData` as its argument, whatever the client's delivery tier. A
client without `workspace.applyEdit` isn't offered it, and a client
without `experimental.vlieInputRequest` isn't offered an action whose
provider returns `true` from `CodeActionProvider::requires_input_prompt`
(such as `ChangeSignature`). Running the command reads the options on
the current text, then asks for each in order:

- a `Choice` with `window/showMessageRequest`, whose actions are the
  values, the default first;
- any other kind with the request `vlie/inputRequest`, when the client
  declares `experimental.vlieInputRequest: true`. Its parameters are
  `{ title, key, label, kind, default? }`, where `title` is the action's
  and `kind` is `text`, `typeName`, `packageName` or `className`. The
  result is the string the user entered, or `null` for a dismissed
  input.

A dismissed question ends the command with `null` and no edit. A client
without the capability gets each non-choice option's default. If one of
them has no default, the server asks nothing, shows an error message
that names the option, and returns `null`. After the answers, the server
computes the edit on the current text, so a document that changed
meanwhile answers `ContentModified`, and an unsuitable answer answers
`RequestFailed` with the reason. Both option lookup and post-answer edit
computation rerun across non-reload internal state changes
(`Reruns::ALWAYS`), so background updates such as usage collection do
not abort the command or discard the user's answers. It sends the edit
with `workspace/applyEdit`, marked `isRefactoring: true` where the
client reads edit metadata (`REQ-9872`). A rejected edit is reported as
for `vlie.applyCodeAction`.

A value the server took from a default without asking is sent as a
`SnippetTextEdit` tab stop `${n:default}`, one number per option, when
the client declares `workspaceEdit.snippetEditSupport` and
`documentChanges`; otherwise the default is plain text. A value the user
entered is always plain text.

### Verification contract

The apply-and-reanalyze harness in the `vlie-ide-code-actions` tests
(`tests/crates/vlie-ide-tests/tests/it/code_action_harness.rs`) checks
every registered provider. For each fixture it offers the provider's
actions, computes each transaction through the offering provider (using
the full registry for Fix All), applies it to a fresh in-memory copy of
the fixture, and runs the full diagnostic pipeline over every file
before and after. A fixture fails when:

- the provider offers no action, or an action fails to compute or
  changes nothing;
- the result has a parser finding the original lacked;
- the result has an error-level diagnostic the original lacked
  (`REQ-9802`), for every action kind, at the level the server reports
  it: the file's Kotlin language features, then the diagnostics
  configuration and source origin;
- a `quickfix` code action leaves its offering diagnostic's code at the
  edited position, which is the edited text or where the diagnostic's
  range moved to (`REQ-9806`, `REQ-9410`). A diagnostic that only
  touches the edited text is not at it.

A finding of the result is one the original had only when file, code and
arguments agree and the edits account for its place
(`crates/ide/vlie-ide-edit/src/diagnostic_correspondence.rs`). Outside
replaced text, it stands at the range the edits move the original to.
Inside replaced text, it stands in what the same edit wrote, on lines
with the same text at the same column, as a reordered import line does.
Each original finding accounts for one result, so an error moved to
another site is new while their count stays.

Every provider in `PROVIDERS` has a fixture for each language it serves,
and a meta test fails when one is missing. A snapshot test lists the
identifiers each provider gives on its fixtures, and fails when one
changes. The harness applies text edits only, and fails on a transaction
that creates, deletes or moves a file.

## Failure paths

| Condition                                                                                                                                   | Behavior                                                                                                     |
| ------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------ |
| A `CodeActionProvider` panics during `offer*`                                                                                               | Caught with `catch_unwind`, logged with `tracing::warn!`, and skipped; other providers continue (`REQ-1460`) |
| Salsa cancellation during listing or resolve                                                                                                | Propagates (`resume_unwind`) to cancel the LSP request                                                       |
| `codeAction/resolve` receives unrecognized `data`                                                                                           | Returns the `CodeAction` unchanged                                                                           |
| Incomplete report for an import-removing action, missing or changed target, ambiguous diagnostic group, or `TransactionError::StaleContent` | Resolve and command delivery return `ContentModified` (-32801). Eager delivery omits the action.             |
| Target document is closed/missing during resolve or `vlie.applyCodeAction`                                                                  | Fails with `ErrorCode::INVALID_PARAMS`                                                                       |
| An answer to an option is missing or unsuitable                                                                                             | `vlie.refactorWithOptions` fails with `ErrorCode::REQUEST_FAILED` and sends no edit                          |
| A client can't ask for an option that has no default                                                                                        | `vlie.refactorWithOptions` shows an error message and returns `null`                                         |
| `compute_code_action` fails other validation, or refuses with `TransactionError::Refused`                                                   | Fails with `ErrorCode::REQUEST_FAILED` (or omits the action in `Delivery::Eager`)                            |
| Client rejects `workspace/applyEdit` from `vlie.applyCodeAction`                                                                            | Sends `window/showMessage` (`MessageType::Error`) naming the action and failure reason (`REQ-9871`)          |

Before `FullSemantic`, edits are unavailable. Resolving a cached action
returns it without an edit.
