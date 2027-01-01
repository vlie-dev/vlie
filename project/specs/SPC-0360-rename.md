---
id: SPC-0360
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-1440,
    REQ-1450,
    REQ-1451,
    REQ-1452,
    REQ-1454,
    REQ-1455,
    REQ-8754,
    REQ-9861,
    REQ-9916,
  ]
---

# Rename

## Status

| Property          | Value                                                                                                                                                                                                                         |
| ----------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| State             | Implemented (core Java, Kotlin, and cross-language rename)                                                                                                                                                                    |
| Owning crates     | `vlie-ide-rename` (`crates/ide/vlie-ide-rename/src/rename.rs`, `crates/ide/vlie-ide-rename/src/rename/`, `crates/analysis/vlie-analysis-symbols/src/spelling.rs`), `vlie-lsp` (`rename.rs`), `vlie-lsp-protocol` (`edits.rs`) |
| Related consumers | `crates/ide/vlie-ide-rename/src/file_moves.rs` (`workspace/willRenameFiles`)                                                                                                                                                  |

## Scope

LSP 3.18 wire definitions:
[textDocument/prepareRename](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_prepareRename),
[textDocument/rename](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_rename),
[workspace edit](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspaceEdit),
[workspace/willRenameFiles](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#workspace_willRenameFiles).

This specification defines symbol rename across Java and Kotlin source
files in a workspace: validating eligibility and target names, detecting
declaration and shadowing collisions, rewriting declarations and
references across language boundaries using projected JVM names
(`REQ-9916`), renaming matching top-level class files and Kotlin
file-facade references, and serving LSP `textDocument/prepareRename` and
`textDocument/rename`. The CLI `vlie rename` uses the same service
operations at the resolved declaration (`SPC-0750`).

Transaction construction, edit validation, and LSP `WorkspaceEdit`
encoding are specified in `SPC-0350`. Cursor resolution (`symbols_at`)
and cross-language reference collection (`find_references`, `Spellings`)
are specified in `SPC-0280` and `SPC-0290`. File-move-triggered
refactoring (`workspace/willRenameFiles`) reuses `rename` and
`facade_edits` from `crates/ide/vlie-ide-rename/src/file_moves.rs`
across the physical source's compilation views, combining their edits in
the validated physical transaction (SPC-0266).

The script host's `ctx.edits.rename(declaration, new_name)` and
`tx.rename_symbol(target, new_name)` resolve the workspace declaration
and invoke the same `rename` entry point as the editor. Their results
retain class-file moves and all cross-language edits. The script host
also uses `moved_files` to change a file's declared package, checking
the package against the current compilation views and applying
import/reference rewrites. A package move refuses a top-level class name
already declared in the destination package in the file's compilation
view.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Service API (`vlie_ide_rename::rename`)

`rename_declaration` verifies that the name at the declaration's source
location belongs to the selected declaration before preparing and
executing the rename. Synthetic members that borrow another
declaration's location are refused. Constructors select their class and
record accessors share the record component's name.

`crates/ide/vlie-ide-rename/src/rename.rs` exposes the rename entry
points and error type. `rename` builds and validates a
`RefactoringTransaction` (`SPC-0350`) directly rather than returning a
separate edit struct:

```rust
pub fn prepare_rename(
 db: &VlieDatabase,
 file: SourceFile,
 offset: TextSize,
) -> Result<(TextRange, SmolStr), RenameError>;

pub fn rename(
 db: &VlieDatabase,
 file: SourceFile,
 offset: TextSize,
 new_name: &str,
) -> Result<RefactoringTransaction, RenameError>;

pub fn rename_declaration<'db>(
 db: &'db VlieDatabase,
 declaration: DefKind<'db>,
 new_name: &str,
) -> Result<RefactoringTransaction, RenameError>;

pub enum RenameError {
 NoSymbol,
 NotRenamable { reason: &'static str },
 InvalidName(SmolStr),
 Conflict { conflicting_with: SmolStr },
 Edit(TransactionError),
}
```

Rename is intentionally a standalone service entry point with its own
`RenameError`, not a `CodeActionProvider` in `vlie_ide_code_actions::code_actions`
(`SPC-0370`), because it takes a user-supplied target name, serves a
dedicated LSP request pair (`prepareRename`/`rename`), and reports
domain-specific conflicts; code-action dispatch concerns such as lazy
`codeAction/resolve`, provider ordering, and Starlark fix providers
therefore do not apply to rename.

`crates/ide/vlie-ide-rename/src/rename.rs` also exposes
`pub(crate) fn facade_edits(db, file, new_file_name)` so
`crates/ide/vlie-ide-rename/src/file_moves.rs` shares the exact Kotlin
file-facade rewrite logic when a Kotlin file is moved or renamed on
disk.

Salsa cancellation during reference collection or validation unwinds to
the LSP executor, so `RenameError` intentionally has no `Cancelled`
variant.

### Rename pipeline

```mermaid
flowchart LR
 A["renamable (named_symbols_at + guards)"] --> B["is_identifier (declaring language)"]
 B --> C["conflict (declaration scope)"]
 C --> D["Collect ranges (refs + record/override/ctor + file rename)"]
 D --> E["shadowing, hiding (reference scopes)"]
 E --> F["Spellings::after + facade_edits"]
 F --> G["RefactoringTransaction::validate"]
```

1. **Resolve and check eligibility (`renamable`)**:

- Resolves the symbols of the name at `offset` via
  `navigation::named_symbols_at` (`SPC-0280`), so the end of `a` in
  `a+b` renames `a`, and checks each. An operator that touches no name
  has none to edit, and is refused as the function it calls is. Only
  `DefKind::Local`, `Type`, `Function`, `Field`, `Property`, and
  `Constructor` are accepted; other kinds (such as packages) return
  `RenameError::NoSymbol`.
- Renames both accessors when the name is the target of a Kotlin `++`,
  `--` or compound assignment to the property of a Java getter, which
  needs both (`REQ-9971`). `new_name` is the getter's, which
  `prepareRename` shows, and the setter takes the name paired with it:
  `getCount` renames `getSize` to `getCount`, `setSize` to `setCount`
  and `size` to `count`. A name that is no getter's is refused. The
  getter decides the property's new name in every use of either
  accessor. Where a Kotlin property overrides both accessors, the
  override family of the getter holds the setter, and the two are
  renamed as one family. A rename that starts anywhere else changes one
  accessor and its override family, or the accessors of a Java field as
  described below.
- Rejects library declarations, members and nested types synthesized by
  Java plugins, Kotlin synthetic methods, properties and companion
  types, generated DataFrame schema properties, and declarations
  (including locals) in generated source with `NotRenamable`
  (`REQ-1450`). Source is generated as `vlie_salsa::is_generated`
  decides (`SPC-0150`): under a synced root marked `generated`, or under
  `target/generated-sources/`, `target/generated-test-sources/`,
  `build/generated/` or `build/generated-src/` below the workspace root,
  with or without a synced model. Bootstrap records the synced roots
  marked `generated` as canonical logical paths in
  `ModuleAssignments.generated_roots`.
- Rejects reserved methods (`reserved_method`, `REQ-1454`): `static`
  Java `main` methods, top-level Kotlin file-facade `main` functions,
  and any `toString` method.
- Collects the declarations that keep one name
  (`implementation::connected_family`): the override family
  (`references::judged_override_family`), and the family of each method
  that a workspace subclass inherits together with a member of it, one
  implementing the other. With `class A` that has `put(String)` and
  `class C extends A implements I<String>`, `A.put` and `I.put` take a
  new name together.
- Checks every one of them for eligibility, including library
  declarations, sibling overrides and methods in other compilations.
- Refuses the family with `NotRenamable` when it holds a method of which
  isn't known whether it overrides another one, because a type of its
  parameters doesn't resolve (`SPC-0280`).
- Refuses a function that a Kotlin operator or construct calls
  (`ReferenceKind::Operator`: an operator, a `by` delegate, a `for`
  loop, a destructuring declaration, `componentN` included, or a call of
  a value) with `NotRenamable`, at its declaration, at a use that spells
  it and at the operator, because each finds it by that name
  (`REQ-6047`, `REQ-9929`). Only a function with the name of a
  convention (`vlie_resolve::ConventionName`, or a `componentN`) is
  searched for such uses, so `prepareRename` of any other symbol
  searches no references.
- Normalizes a `DefKind::Constructor` to its enclosing `DefKind::Type`,
  so renaming a constructor renames its class and all constructors.

1. **Validate the new identifier (`is_identifier`)** (`REQ-1451`):

- Validates `new_name` in the **declaring file's** language
  (`declaring_language`, falling back to the request file's language).
- For a Java declaration, accepts what the lexer reads as one identifier
  of the latest release: the characters `java.lang.Character` classifies
  (JLS 3.8), currency signs and connectors among them, and no keyword,
  literal or `_`. A type also takes none of the names its file's release
  restricts (JLS 3.9): `var`, `yield`, `record`, `sealed` and `permits`.
- For a Kotlin declaration, accepts what the lexer reads as one
  identifier, without quotes.
- For a Kotlin declaration, also accepts any other non-empty name
  backticks can write, a hard keyword included: one without a backtick,
  `.`, `;`, `:`, `\`, `/`, `[`, `]`, `<`, `>`, or any control character
  (including NUL, tab, and line breaks). Backticks typed around the new
  name are not part of it.
- Rejects `class` for a Kotlin property, whose getter would be
  `getClass`.

1. **Check declaration-site conflicts (`conflict`)** (`REQ-1452`):

- A local conflicts with a binding named `new_name` whose scope overlaps
  its own. The HIR scope chain and declaration order allow sibling
  blocks to reuse the name.
- A top-level type conflicts with a same-package type visible in
  `ScopedTypeIndex` from the declaration file. Nested types check the
  enclosing type.
- **Field or property**: refuses if the declaring type already has a
  field or property named `new_name`. Two Kotlin extension properties in
  the same owner conflict only when their extension receivers erase
  alike (including type-variable receiver bounds from the property or
  accessible enclosing classes, following bound chains and typealias
  expansion); an extension property and a non-extension property do not
  conflict.
- Every method in the override family checks its declaring type in that
  file's compilation for a method with its new declared spelling and the
  same erased parameter signature (JLS 8.4.2). The comparison uses
  `crate::moniker::erased_parameters` with type-variable erasure and
  written-type fallback, and `erased_jvm_parameters` for the parameters
  of the JVM method. So `context(a: A) fun f(x: Int)` conflicts with
  `fun f(a: A, x: Int)`, whose JVM signature it has, and with
  `fun f(x: Int)`, since a call with an `A` in context can mean both.
- **Method or Kotlin property in a hierarchy**: refuses a name under
  which a member of the family would override, implement or hide a
  member of a related class, or be overridden or hidden by one, since
  calls would then reach another member. With `A.bar()` above `B.foo()`,
  `foo` doesn't become `bar`. `implementation::replaced_under` compares
  the member, under its new name, by the override relation of `SPC-0280`
  with the members of `related_classes`: the supertypes of its class,
  library classes and `kotlin.Any` among them, its workspace subtypes,
  and their supertypes. A Kotlin property is compared with the Java
  methods that are its accessors under the new name, and a Java method
  with the Kotlin properties it would be an accessor of.
- In that comparison the class below has to inherit the member above
  (JLS 8.4.8). A private member of a supertype, a static method of an
  interface, and a member of package access in another package don't
  conflict. A static method conflicts with one it would hide, and so
  does a private member below one its class inherits, which the language
  refuses.
- The members renamed together don't conflict with one another, so a
  whole family takes a new name. A method with other parameters is an
  overload and doesn't conflict, unless the declared parameter types of
  the two have one erasure, which the language refuses (JLS 8.4.8.3). A
  method of which isn't known whether it would override conflicts.
- A record component checks its field, its accessor and the parameter of
  its canonical constructor in the same way.

1. **Collect affected ranges** (`REQ-1455`, `REQ-8754`):

- Expands Java record components (`record_component_family`): renaming a
  record component field or its 0-argument accessor collects the
  component field, its 0-argument accessor(s), and the matching
  parameter of any explicit canonical constructor (JLS 8.10.3, 8.10.4).
- With `[refactor.rename].rename_accessors` (default `true`,
  `SPC-0770`), a Java field rename also selects declared methods named
  `getX`, boolean `isX` and `setX`, where `X` is the capitalized field
  name. A getter has no parameters and returns the resolved field in its
  only statement. A setter has one parameter and assigns it to the
  resolved field in its only statement. The `isX` getter returns
  primitive `boolean`. The inferred member and binding identities
  establish these relationships. Each selected accessor and its override
  family takes the name derived from the new field name. A conflict in
  any derived accessor name refuses the transaction (`REQ-1440`).
  Declaration-name conflicts of all selected families are checked before
  edit assembly.
- Runs `find_references_with_members` (including declarations) for the
  symbol and any record-component family members, retaining the member
  each reference names.
- For methods and properties, searches each override family among the
  declarations that keep one name, and includes the declaration focus
  range of every member.
- For `DefKind::Type`, the class reference query supplies uses of every
  constructor, including implicit default constructions. Rename also
  adds Java constructor declaration names. Kotlin constructor
  declaration references use the class's identifier. The contextual
  constructor keyword serves as a navigation anchor. It checks
  `class_file_rename` and schedules a file move when a top-level class
  name equals its file stem.
- A parameter's references include the labels of the named arguments
  that pass it (`SPC-0290`), in every file that calls its function, so
  renaming the parameter renames them. Whole-word replacement in strings
  and comments for a local stays in its declaring file.
- Sorts and deduplicates all `(FileId, TextRange)` pairs.

1. **Check reference-site shadowing (`shadowing`)** (`REQ-1452`):

- A renamed local must preserve the targets of unqualified references to
  other locals, fields and properties. A binding can hide another name
  only after its declaration and in expressions whose HIR scopes include
  the binding.
- A renamed field or property must remain visible at every unqualified
  use; Java accessor calls are method names and do not participate in
  property shadowing checks. A matching local in a disjoint scope leaves
  the use intact.
- A renamed Java field may hide a field that its class inherits (JLS
  8.3), or a field or Java local around a class that has the renamed one
  (JLS 6.4.1), as long as no use changes its meaning. `hiding` refuses
  the rename for a use of the hidden variable through the class of the
  renamed field or a subtype of it, and for a use of the renamed field
  through a class that has a nearer field or property `new_name`.
  `super.bar`, or `a.bar` for an `a` of the superclass, still names the
  inherited field and refuses nothing.
- A qualified use, an import of one name included, goes through the
  class of what stands before the dot: the classes of its bounds for a
  type variable, and each class of an intersection. A simple name goes
  through the classes around it, innermost first and the implicit
  receivers of Kotlin before them, until one has the field, and then
  through the classes of static imports on demand.

1. **Compute per-use-site spellings (`Spellings::after`)** (`REQ-9916`):

- For a mixed Kotlin property and Java accessor override family, derives
  the new property, getter, and setter names from the selected
  declaration and requested name, validates each declaration name, and
  checks conflicts using its own spelling. A rename selected on an
  accessor requires the derived property name to project back to the
  requested accessor name. Every override family, including a Kotlin
  `val` overridden by a `var`, uses each range’s resolved member
  retained by the reference search, including Kotlin short template
  entries.
- Gives a use by property syntax of any accessor in a mixed family the
  new name of the Kotlin property, so renaming Kotlin `isOpen` to `shut`
  turns both a read and a write of `j.isOpen` into `j.shut`.
- Inspects each range's current source text and use
  (`spelling::use_site`: `Java`, `KotlinProperty`, or `Kotlin`). Syntax
  tells a callee (`UseSite::of`), and
  `FileReferences::is_property_callee`, from inference, whether the
  callee names a method or a Java getter's property whose value the call
  takes. `isCallback` spells both: renaming it to `getHandler` turns
  `j.isCallback(1)` into `j.handler(1)` and `j.isCallback()` into
  `j.getHandler()`.
- Rewrites declaration-language uses to `new_name`. Java uses of a
  Kotlin internal member take the new function or accessor name with its
  projected JVM suffix preserved.
- Writes a name in a Kotlin file in backticks where Kotlin needs them,
  at declarations, uses, imports, argument labels and short template
  entries. A use in a Java file whose new text is no Java identifier
  refuses the rename with `NotRenamable`. So does one whose new text the
  release of the file that holds the use reserves where the use stands
  (JLS 3.9, `NameContext`): a type use, or from Java 14 on a call by the
  simple name `yield`. A qualified call, `this.yield()`, a method
  reference and a call in a Java 8 file take that name.
- Leaves a use through an import alias as it is: with
  `import a.Foo as Bar`, renaming `Foo` changes the imported path, and
  `Bar` and its uses keep their text. A rename that starts at a use of
  the alias renames `Foo`. An alias spelled like the old name, as in
  `import a.Foo as Foo`, keeps its uses the same way, while the imported
  path, the declaration and each qualified use (`a.Foo`) take the new
  name. A qualified call of an extension is a use of its alias.
- A class takes its new name in the `uses` and `provides` directives of
  a Java module declaration too, and a rename can start there.
- Keeps an import that also names a declaration the rename leaves, such
  as another overload of a function, and inserts after it a copy that
  imports the new name, with the same alias and the file's line ends.
- With `[refactor.rename].rename_in_strings_and_comments` (default
  `false`, `SPC-0770`), rename replaces whole words in documentation,
  ordinary comments and string text, including template parts and text
  blocks, in files with declarations or semantic uses. A textual range
  shared by multiple rename targets is edited once. Escape sequences and
  documentation tag names stay intact. Local matches require a
  containing expression in scope, except that parameter bindings also
  update their own callable’s documentation, including `@param name` and
  KDoc `[name]`.
- For Java uses of a Kotlin source member (`UseSite::Java`):
- Keeps Kotlin `object` `INSTANCE` field references unchanged (no edit
  emitted).
- Keeps `@JvmName`-pinned JVM names unchanged (no edit emitted).
- Rewrites derived getter/setter names (`JvmNameKind::Getter` /
  `Setter`), e.g. renaming Kotlin `var size` to `count` turns Java
  `getSize` into `getCount` and `setSize(1)` into `setCount(1)`, and
  renaming `isOpen` to `shut` turns Java `isOpen` into `getShut`.
- For Kotlin property-syntax uses of a Java accessor
  (`UseSite::KotlinProperty`, i.e., a name read or written, or the
  callee of a call of the property's value, and no method callee or
  callable reference): rewrites to the Kotlin property name of the new
  accessor, or fails with `NotRenamable` if `new_name` is not a name of
  the same kind, a getter's or a setter's. Renaming `setName` to
  `setTitle` turns `r.name = v` into `r.title = v` (`REQ-9971`), and
  renaming `setOpen` to `setShut` turns `r.isOpen = v` into
  `r.isShut = v`.
- If any referenced `FileId` is missing from the workspace, fails with
  `RenameError::Edit(TransactionError::MissingFile(file))` rather than
  emitting a partial edit.

1. **Rewrite Kotlin file-facade references and validate**:

- When `class_file_rename` renames a Kotlin file (e.g., `Box.kt` to
  `Crate.kt`), `facade_edits` updates Java references (including
  imports) from `BoxKt` to `CrateKt`, unless `@file:JvmName` pins the
  facade name.
- Calls `transaction.move_file(file, name)` and finishes with
  `transaction.validate(db)` (`SPC-0350`), checking stale content,
  overlapping edits, and post-edit parse cleanliness before returning
  the transaction.

### LSP integration (`crates/app/vlie-lsp/src/rename.rs`)

- **Library documents**: Requests on a non-workspace
  (library/decompiled) document fail immediately with
  `ErrorCode::REQUEST_FAILED` (`"can't rename a library declaration"`).
- **`textDocument/prepareRename`** (`REQ-9861`): Calls
  `vlie_ide_rename::prepare_rename`, which refuses what `rename` refuses
  for the symbol itself, through the same `renamable`.
- Returns `PrepareRenamePlaceholder { range, placeholder }` using the
  identifier token's range at the cursor and the symbol's declaration
  name (`def_name`).
- Maps `RenameError::NoSymbol` to `Ok(None)`.
- Maps all other `RenameError` variants to `ErrorCode::REQUEST_FAILED`.
- **`textDocument/rename`**: Calls `vlie_ide_rename::rename` and encodes
  the validated `RefactoringTransaction` via
  `crate::edits::to_workspace_edit`:
- Emits `documentChanges` (with open document versions, and trailing
  `RenameFile` operations when the client advertises `documentChanges`
  and `resourceOperations` including `rename`).
- Falls back to `changes` when the client does not advertise
  `documentChanges`.
- Maps all `RenameError` variants to `ErrorCode::REQUEST_FAILED`.

## Failure paths

| `RenameError` variant           | Condition                                                                                                                                                                                                                                                                                                                                                                                                                         |
| ------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `NoSymbol`                      | No renamable symbol (or unsupported `DefKind` such as a package) at the cursor                                                                                                                                                                                                                                                                                                                                                    |
| `NotRenamable { reason }`       | Library declaration (`REQ-1450`), reserved `main` / `toString` method (`REQ-1454`), member overriding a library member, function a Kotlin operator calls (`REQ-9929`), Java accessor used by Kotlin as a property renamed to a name that isn't the same kind of accessor, or mixed-family accessor renamed to a name that does not project back from a Kotlin property (`REQ-9916`), or a Java use that cannot spell the new name |
| `InvalidName(SmolStr)`          | `new_name` is no identifier of a Java declaration, or no name Kotlin can write, even in backticks (`REQ-1451`)                                                                                                                                                                                                                                                                                                                    |
| `Conflict { conflicting_with }` | Colliding declaration in the target scope or shadowing collision at a reference site (`REQ-1452`)                                                                                                                                                                                                                                                                                                                                 |
| `Edit(TransactionError)`        | Missing file during edit assembly or transaction validation failure (`SPC-0350`)                                                                                                                                                                                                                                                                                                                                                  |

Salsa cancellation unwinds out of `prepare_rename` and `rename` to the
LSP executor and is not represented in `RenameError`.
