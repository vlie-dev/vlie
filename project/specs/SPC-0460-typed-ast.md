---
id: SPC-0460
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-9462,
    REQ-1800,
    REQ-1801,
    REQ-1802,
    REQ-1803,
    REQ-1804,
    REQ-1805,
    REQ-1806,
    REQ-1807,
    REQ-1808,
    REQ-1809,
    REQ-8055,
    REQ-8056,
    REQ-9001,
    REQ-8359,
  ]
---

# The typed AST over the CST

## Status

| Aspect         | Current state                                                                                                                                                                                                |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation | `cargo xtask codegen` generates `vlie-ast-java/src/generated.rs` and `vlie-ast-kotlin/src/generated.rs` from `java.ungram` and `kotlin.ungram` with `rustfmt` normalization and CI drift checks (`REQ-9462`) |
| Owning crates  | `vlie-ast-java` (`src/`), `vlie-ast-kotlin` (`src/`), `vlie-parse-queries` (`src/grammar/`), `vlie-syntax` (`parser/support.rs`), `vlie-xtask-verify` (`codegen/`)                                           |
| Related specs  | `SPC-0110` (Salsa database), `SPC-0400` (parsing pipeline), `SPC-0450` (TreeSink and lossless CST), `SPC-0470` (parse queries)                                                                               |

## Scope

`crates/syntax/vlie-ast-java/src/` and
`crates/syntax/vlie-ast-kotlin/src/` provide generated typed navigation
over Vlie's untyped `SyntaxNode` CST (`SPC-0450`) and Java and Kotlin
constructors for new typed fragments. A consumer that wants the child in
a named slot reads it through these wrappers. One that has to see what
an error left, or that goes through a tree by kind, walks the raw
children ("Consumers and `ERROR` nodes" lists which do). The typed
accessors and traits are public API for user customizations.

## Boundary

- **Generated files (`REQ-1800`)**: `cargo xtask codegen` generates
  `crates/syntax/vlie-ast-java/src/generated.rs` and
  `crates/syntax/vlie-ast-kotlin/src/generated.rs` from
  `crates/syntax/vlie-parse-queries/src/grammar/java.ungram` and
  `kotlin.ungram`, and from the same grammars the accessor tables of the
  parser's tests,
  `tests/crates/vlie-parser-tests/tests/it/ast_accessors/java.rs` and
  `kotlin.rs`. Hand edits are overwritten on the next codegen run.
- **Module wrappers**:
  - `crates/syntax/vlie-ast-java/src/lib.rs` re-exports `generated::*`,
    exports `make`, and provides hand-written navigation helpers on
    generated types: `modifier_annotations`, `AnnotatedDeclarations`,
    `RecordDecl::components`, `MethodDecl::returns_void`,
    `CallExpr::constructor_invocation_keyword`,
    `ExprStmt::constructor_invocation`, and
    `Block::explicit_constructor_invocation`.
  - `crates/syntax/vlie-ast-kotlin/src/lib.rs` re-exports `generated::*`
    and exports `labels` and `make`.
- **Parse entry point roots**: all Java typed parse entry points in
  `crates/syntax/vlie-ast-java/src/lib.rs` (`parse_java`,
  `parse_java_at`, `parse_java_module`, `parse_java_type`,
  `parse_java_type_params`, and `parse_java_expr`) complete their root
  as `SOURCE_FILE` and return `Parse<SourceFile>`. All Kotlin typed
  parse entry points in `crates/syntax/vlie-ast-kotlin/src/lib.rs`
  (`parse_kotlin`, `parse_kotlin_script`, `parse_kotlin_type`, and
  `parse_kotlin_expr`) complete their root as `KT_SOURCE_FILE` and
  return `Parse<KtSourceFile>`. Callers receive the generated typed root
  directly from `Parse::tree`.
- **Wrapper shape**: each concrete CST node kind becomes a newtype
  struct over `SyntaxNode` implementing `AstNode`; each pure grouping
  alternation becomes an enum whose `AstNode::cast` tries variants in
  order (returning `None` on mismatch). The generator rejects cycles
  through grouping alternations and permits shared groups with no cycle:

```rust
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ClassDecl {
 pub(crate) syntax: SyntaxNode,
}

impl AstNode for ClassDecl {
 fn cast(node: SyntaxNode) -> Option<Self> { ... }
 fn can_cast(kind: SyntaxKind) -> bool { kind == SyntaxKind::CLASS_DECL }
 fn syntax(&self) -> &SyntaxNode { &self.syntax }
}

pub enum Item {
 ClassDecl(ClassDecl),
 InterfaceDecl(InterfaceDecl),
 // ...
}
```

- **Annotated declarations**: `AnnotatedDeclarations` answers which
  declaration an annotation modifies (`modified_by`) or annotates
  (`annotated_by`). An annotation in a type, a type parameter, or a
  record component annotates the declaration only ahead of every other
  child. The finder reads the children of such a node once for all its
  annotations, so a caller keeps one finder for the walk of a tree.
- **Rowan/Salsa boundary (`REQ-1801`)**: `SyntaxNode` and typed
  `AstNode` wrappers are `Rc`-backed, `!Send + !Sync`, and valid only
  for their red tree's lifetime. Rust's `Send + Sync` bounds on Salsa
  tracked structs, inputs, and query returns enforce this boundary at
  compile time (even when `unsafe(non_salsa_values)` is used). Queries
  cross boundaries using only `CstPtr`, `FileAstId`, `GreenNode`, text,
  ranges, and owned `ItemTree` data, paying the cost of re-rooting and
  re-resolving pointers in each consuming query; revisit only if `rowan`
  or a successor provides `Send + Sync`, revision-stable syntax nodes.

## Behaviour

### Code generation and drift checking

- **Committed output (`REQ-9001`)**: generating typed wrappers from
  `java.ungram` and `kotlin.ungram` eliminates manual `SyntaxNode`
  casting boilerplate across CST consumers, and committing both
  generated files to the repository keeps normal builds and CI
  independent of codegen. The trade-off is maintaining large generated
  files (such as `vlie-ast-java/src/generated.rs`, over 4,000 lines),
  running `cargo xtask codegen` after `.ungram` edits, and reviewing
  generated diffs alongside grammar changes. Revisit checked-in codegen
  if generated files drift frequently enough that build-time generation
  becomes cheaper than catching drift, or if Rust gains compile-time
  accessor generation without build-script overhead slowing every build.
- **Determinism (`REQ-8055`)**:
  `crates/tools/vlie-xtask-verify/src/codegen/mod.rs` generates output
  from `java.ungram` and `kotlin.ungram` and pipes it through
  `rustfmt --edition 2024`, keeping generated files fmt-clean so
  repeated runs produce byte-identical output and exact byte comparison
  for drift detection stays meaningful. `rustfmt` runs in the workspace
  root, so its toolchain and configuration never depend on the directory
  codegen starts in.
- **Drift check (`REQ-9462`)**: `cargo xtask codegen --check` and the
  `vlie-xtask-verify-tests` test `generated_ast_is_up_to_date` in
  `tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/codegen.rs`
  compare fresh codegen output against the committed ASTs and accessor
  tables without writing. The test compares two independent generations
  against the committed files, checking determinism. A stale file is
  named whenever a grammar edit lands without regeneration.
- **Kind and token resolution**: codegen reads
  `crates/syntax/vlie-syntax-kind/src/syntax_kind/mod.rs`. A node name
  with a declared `SyntaxKind` becomes a struct, and any other must be
  an alternation of nodes, which becomes an enum. A quoted text in a
  rule is the token whose doc comment starts with that text in
  backticks, as in ``/// `>>>` (Java unsigned right shift)``, in the
  keyword range of the grammar's language or among the shared delimiters
  and operators; a lower-case kind name such as `'ident'` or
  `'int_literal'` is any token of that kind; any other word is an
  identifier token with that text, such as `'record'`. Codegen fails for
  a text that is none of these.

### The grammars describe the trees

Each rule of a `.ungram` grammar lists the children the parser gives the
node in a full parse without a syntax error, tokens included, in source
order. That covers constructs the parser keeps for the syntax analysis
to report. The comment at the head of each grammar names what the rules
leave out: body stubs of a diet parse, `ERROR` nodes and missing
children, the roots of parsed fragments, and in Kotlin a loop,
assignment, or named function in the place of an expression and the
`suspend` ahead of a nullable type in parentheses.

The tests in `tests/crates/vlie-parser-tests/tests/it/ast_accessors.rs`
hold the parsers and the grammars together. They match every node of the
error-free fixtures under `tests/layers` and `tests/diagnostics`, and of
snippets for the slots those leave empty, with its rule, except a node
that holds an `ERROR` node. They compare what each accessor in the
generated tables returns with the children of its slot, and fail for a
slot that no source fills and for an accessor that never returns
anything. On the snippets and the fixtures under `tests/layers/cst`,
with one token left out or cut off at a token, no accessor panics and no
two accessors of a node return the same child.

The `vlie-ast-java-tests` and `vlie-ast-kotlin-tests` companions also
check casts over every declared syntax kind and exercise the shared
generated accessor tables on empty nodes and nodes whose children are
wrapped in `ERROR`. Their focused public-API tests cover Java annotation
ownership and Kotlin return-label resolution in memory. The Java
annotation traversal counter is available with `test-utils`.

A method returns `void` only when its result type or direct token
contains the `void` keyword. A recovered method without a result has no
known void result.

### Java CST construction

`vlie_ast_java::make` constructs typed Java CST fragments for structural
edits (`REQ-8359`). It uses `rowan::GreenNodeBuilder` directly and
assigns new single-space trivia to the same innermost node as the
parser. Reused children retain internal trivia and receive new leading
layout. Callers supply children valid in their destination grammar
slots. The formatter normalizes the enclosing edit after insertion.

- `Identifier::new` validates a source identifier with Java's lexer and
  the target release. The name context distinguishes ordinary names,
  restricted type identifiers, and unqualified method invocations.
  Checked identifiers retain the target release. Class types, type
  parameters, and interfaces revalidate names in their type slots, so an
  ordinary identifier cannot bypass a release's type-name restrictions.
  `name`, `name_ref`, `name_expr`, and `qualified_name` build bindings
  and expression references, with dotted expressions represented as
  field accesses.
- `simple_type`, `class_type`, `primitive_type`, `array_type`,
  `wildcard`, and `var_type` construct types. Class type paths take a
  required first segment and optional remaining segments. Leading
  unparameterized qualifiers can name packages. The first segment cannot
  be `var`, whose distinct CST shape is built by `var_type`. Qualified
  class types contain flat name segments with per-segment generic
  arguments. Arrays group bracket pairs into a dimensions node, and
  generic arguments have a type-argument wrapper.
- `parenthesized` explicitly groups an expression.
  `parenthesize_if_needed` uses the Java parser's infix binding powers,
  operand position, and prefix and postfix rules to preserve the operand
  tree, including token boundaries for unary signs and lambdas in
  assignment and conditional branches. Reference casts group leading
  unary signs and pre-increment/decrement, and accept lambdas and method
  references directly. Postfix receivers group switch expressions and
  postfix increments or decrements. A following infix operator cannot
  enter an expression-bodied lambda at the right edge of a cast,
  conditional, binary, or unary operand.
- `local_variable`, `expression_statement`, `return_statement`, and
  `block` construct statements. `parameter`, `vararg_parameter`,
  `type_parameter`, `method`, `constructor`, `annotation_element`,
  `annotation`, and `interface` construct declarations and their parts.
  `modifier_list` constructs the modifier list of a declaration from
  keywords and annotations. Methods accept modifiers, type parameters, a
  result type or `void`, parameters, thrown types, and a block or
  bodyless signature. Constructors accept modifiers, type parameters,
  class name, parameters, thrown types, and a block. The class name is
  validated in the type-name context for its release. Interfaces accept
  method, constant, and nested type members.

The Java constructor unit tests in `vlie-ast-java-tests` print fragments
in minimal enclosing contexts and reparse in full mode, requiring
identical green trees and no parse errors or `ERROR` nodes.

### Kotlin CST construction

`vlie_ast_kotlin::make` builds typed fragments for Kotlin source and
scripts (`REQ-8359`). Constructors use `rowan::GreenNodeBuilder`
directly. They accept checked identifiers, typed syntactic fields, and
existing typed children. Reused children must be valid in their
destination grammar slots. Construction retains internal child trivia
and replaces leading layout. New layout uses single spaces. Blocks,
class bodies, lambda bodies, and `when` expressions use explicit
semicolons between entries where a single space cannot separate Kotlin
statements. The formatter sets final layout after insertion.

- `Identifier` takes an unescaped name. It quotes hard keywords and
  names that need backticks, and refuses empty names and characters
  disallowed in quoted Kotlin/JVM identifiers. `name`, `name_ref`, and
  `name_expr` produce binding, reference, and expression nodes.
- `simple_type` and `user_type` build simple or qualified types with
  per-segment arguments, including invariant, `in`, `out`, and star
  projections. `nullable_type` and `function_type` group nested types
  where required and support extension receivers and `suspend`
  signatures. `definitely_non_null_type` builds `T & Any`.
- `parenthesized` always groups an expression. `parenthesize_if_needed`
  uses the Kotlin parser's infix binding powers, the operand position,
  and prefix and postfix syntax to preserve the operand tree. It groups
  a left operand when its rightmost conditional branch, jump value, or
  expression body can absorb the following operator. A less-than
  comparison is grouped before a greater-than comparison to avoid
  completing a speculative type-argument list. An annotation separated
  from its operand by a line break also takes a full expression and
  requires this grouping.
- `property` and `destructuring_property` build `val` and `var`
  declarations. `parameter` accepts a default value. `function` accepts
  modifiers, type parameters, a receiver, parameters, a return type, and
  a block or expression body or a bodyless signature. `class`, `object`,
  and `typealias` build class, interface, object, and type alias
  declarations.
- `lambda` accepts an implicit or explicit parameter list.
  `labeled_lambda` and `return_to` build a label definition and a
  labeled return. A return result with a line break in its leading
  comment trivia is grouped. `call` accepts value arguments and a plain
  or labeled trailing lambda. It groups callable reference callees
  before emitting the call suffix. `when_expr` accepts an optional
  subject and ordered branch entries with conditions, guards, or an
  `else` branch. Type conditions remove redundant outer parentheses and
  use a trailing comma when required to protect a preserved type from
  the entry arrow. Conditions and guards group expressions when a type
  operand could absorb the arrow.
- `string_template` accepts literal text, references, and expression
  interpolations. It escapes dollars, quotes, backslashes, and control
  characters, and uses braces when a literal suffix could extend a
  reference.

The constructor unit tests in `vlie-ast-kotlin-tests` reparse printed
fragments in full mode in Kotlin source and script contexts. They
compare the green tree, including token kinds and trivia, and require a
parse free of errors.

### Child accessors

Every generated Java and Kotlin node casts from its `SyntaxKind` and
exposes grammar fields as typed accessors (`REQ-8056`). A slot is a
label, or a node type without one, with all the places the rule names it
in. It gets one accessor:

- **Single child**: `fn name(&self) -> Option<T>` backed by
  `support::child`.
- **List**: `fn names(&self) -> support::AstChildren<T>`, a lazy
  filtered iterator backed by `support::children`, for a slot in a
  repetition or one that a sequence names twice.
- **Alternations**: a slot named in two exclusive branches stays single
  and has one accessor (`InstanceofExpr::type_pattern` and
  `record_pattern` cover the branches of one alternation).
- **Slots that hold the same kinds (`REQ-1804`)**: when two slots of a
  node can hold a child of one kind, as in `lhs:Expr op rhs:Expr` or
  `(LocalVarDecl | init:Expr*)? ... body:Stmt`, the accessor looks for
  its slot through `support::slot_child` or `support::slot_children`. A
  child fills the first slot that takes its kind and isn't filled or
  over yet. The tokens between two slots, or the nodes when no token has
  to stand there, end the earlier one, filled or not: `else_branch` of
  `if (a) else c();` is `c();` and its `then_branch` is `None`. So an
  accessor returns the child it names or nothing, also in a tree with an
  error, with one limit: when an error took both the child of a slot and
  the token that ends the slot, the next child that the slot takes fills
  it.
- **Each start of a slot**: a slot that the rule names more than once
  can start at each place that a node can have without an earlier one.
  In `a:E? ('+' b:E)? (';' b:E)?` both `+` and `;` end `a`.
- **A child of another kind**: the parser keeps a loop, an assignment,
  or a named function in the place of an expression. Such a node, and an
  `ERROR` node, has no accessor but keeps its place. A slot that every
  node fills and that nothing has to end is over with its child,
  whatever kind that has: in `do {} while (true) { 1 }` the loop is what
  is called, so `callee` of the `KtCallExpr` is `None` and the lambda is
  its one trailing lambda.
- **Rejected rules**: codegen fails with an error when nothing in the
  rule tells two such slots apart at one of these places, when two slots
  stand among each other, when one label names two types, or when two
  accessors of a node have one name.
- **No list over another slot's children (`REQ-1805`)**: a list accessor
  returns the children of its own slot. `KtIndexExpr::arguments` leaves
  out what `receiver` returns.
- **Documentation**: each generated accessor states its node type, its
  slot when others hold the same kinds, and that it leaves out a child
  in an `ERROR` node.

### Shared `Has*` traits

An accessor signature is a method name, a node type, and whether it is a
list. A signature that two or more concrete struct node types share, and
that needs no other slot of its node, is lifted into a `Has*` trait with
a default method and empty impls on each conforming node (`REQ-1809`),
such as `HasName`, `HasModifierList`, `HasTypeParamList`,
`HasParamList`, `HasClassBody`, and `HasAnnotations`. Kotlin traits
mirror Java's without a `Kt` prefix in trait or method names while
returning `Kt*` node types.

```rust
pub trait HasModifierList: AstNode {
 fn modifier_list(&self) -> Option<ModifierList> {
 support::child(self.syntax())
 }
}
```

Hoisting shared accessors lets polymorphic consumers navigate common
children via trait bounds without matching every concrete node kind.
Conflict resolution and exclusion rules (`shared_signatures` in
`crates/tools/vlie-xtask-verify/src/codegen/emit.rs`):

- An accessor that depends on the other slots of its node is never
  lifted into a `Has*` trait and remains an inherent method.
- Codegen emits at most one `Has<Method>` trait per method name; when
  multiple `(ty, is_children)` signatures share a method name, the
  signature shared by the most struct nodes wins (with ties broken by
  `BTreeMap` order) and minority signatures remain inherent per-struct
  methods.
- Callers must import each `Has*` trait to invoke its method, and
  because generated accessors and `Has*` traits are public API for user
  customizations, editing a `.ungram` rule or flipping a `Has*` trait's
  winning signature is a SemVer-breaking change across multiple node
  types. Revisit auto-derived `Has*` traits or typed-accessor routing if
  recovery-wrapped `ERROR` nodes skipped by typed accessors cause
  regressions outside documented raw positional reads in HIR lowering,
  if `.ungram` edits repeatedly break callers across node types via
  regenerated `Has*` traits more often than per-struct accessors would,
  or if codegen replaces per-kind structs with shared enums carrying
  inherent accessors.

### Token accessors

`*_token(&self) -> Option<SyntaxToken>` returns the first direct child
token of a kind, or for a word that the lexer reads as an identifier the
first `IDENT` with that text:

- Every keyword slot receives a token accessor (`REQ-1803`), such as
  `ImportDecl::static_token`, `KtPropertyDecl::val_token`/`var_token`,
  and `RecordDecl::record_token` for a contextual keyword.
- Punctuation, and a class of tokens such as `'ident'`, receives a token
  accessor only when a node has at most one by its rule (`REQ-1802`),
  such as `RecordComponent::ellipsis_token` and
  `SwitchBody::l_brace_token`/`r_brace_token`.

Because the helpers return only the first matching token, keywords
always get an accessor (they act as presence flags, and a duplicate
keyword is an error the first occurrence still reveals), whereas a
single first-match accessor over repeated punctuation (such as `,` in a
list, the two `;` of a C-style `for`, or `[]` in `Dimensions`) would
mislead callers. Callers iterate `children_with_tokens` when they need
repeated separators. Revisit the punctuation exclusion only if codegen
adds list-returning token accessors (such as `comma_tokens`).

### Support helpers

Defined in `crates/syntax/vlie-syntax/src/parser/support.rs`
(`parser::support`). `slot_child`, `slot_children`, and the `Slot` they
take are internal to the crate; the others are public.

| Helper                                 | Returns               | Purpose                              |
| -------------------------------------- | --------------------- | ------------------------------------ |
| `support::child::<N>(node)`            | `Option<N>`           | First child node castable to `N`     |
| `support::children::<N>(node)`         | `AstChildren<N>`      | Lazy filtered iterator of `N`        |
| `support::slot_child::<N>(node, …)`    | `Option<N>`           | The child in one of several slots    |
| `support::slot_children::<N>(node, …)` | `AstChildren<N>`      | The children in one of several slots |
| `support::token(node, kind)`           | `Option<SyntaxToken>` | First direct child token of `kind`   |
| `support::word(node, text)`            | `Option<SyntaxToken>` | First direct `IDENT` with that text  |

### Naming conventions

- Method and `Has*` trait names drop the `kt_`/`Kt` prefix while Kotlin
  wrapper types retain `Kt` (`REQ-1806`), e.g., `KtClassDecl::name` and
  `HasName`. Keeping `Kt` on wrapper types disambiguates Java and Kotlin
  AST types across languages without repeating the prefix on every
  method and trait of the public extension API.
- A name that is a strict or a reserved keyword of the Rust 2024 edition
  takes a trailing underscore rather than an abbreviated stem
  (`REQ-1807`), e.g., `type_` instead of `ty`, so singular and plural
  forms (`type_` and `types`) share one predictable stem (and `HasType`
  drops the trailing underscore via PascalCase conversion).

### Consumers and `ERROR` nodes

`vlie-declaration-index` collectors, `vlie-hir-queries` lowering,
`vlie-parse-queries` syntax checks, and the semantic checks of
`vlie-analysis` consume the typed AST. Because typed enum-child
accessors skip `SyntaxKind::ERROR` nodes (returning `None` or omitting
malformed operands), HIR expression and statement lowering reads
positional operands and bodies (`BinaryExpr` lhs/rhs, call arguments,
`if`/`while`/`do` bodies) via documented raw `node.children` walks so
recovery-wrapped operands keep their source pointers (`REQ-1808`).
Kotlin expression-operand lowering
(`crates/frontend/vlie-hir-lower-kotlin/src/lower/lower_kotlin/expr/mod.rs`)
stays fully raw on `node.children`/`children_with_tokens`, and across
CST consumers kind dispatchers, predicate lookups, soft-keyword scans,
qualified-name recursion, operator-token scans, ancestor traversals, and
`.any` error checks stay on raw CST APIs by design.

Positional raw walks in lowering carry code comments explaining why
typed accessors are avoided (to prevent regressions that drop `ERROR`
recovery pointers), at the cost of maintaining a second navigation style
that depends on CST child order without compile-time `.ungram` shape
checks and leaves Kotlin operand lowering outside typed-AST checking.
Positional lowering reads can migrate to typed accessors only if typed
child accessors gain a recovery-preserving positional form that yields
`ERROR` slots instead of filtering them out, or if the parser stops
placing bare `SyntaxKind::ERROR` nodes in operand and body slots.

## Failure paths

Malformed or incomplete source tokens produce error nodes and recovery
diagnostics without panicking; deeply nested syntax respects parser
recursion limits and emits structured diagnostics rather than exhausting
the stack. Salsa cancellation unwinds cleanly out of parse queries
without corrupting cached syntax trees.
