---
artifact: requirements
topic: cst-and-ast
revised: 2026-12-23
---

# CST And AST requirements

## REQ-1770

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/parser_properties.rs,
  tests/layers/cst/java/unit_diet_lossless_round_trip.java,
  tests/layers/cst/java/unit_lossless_round_trip_complex.java,
  tests/layers/cst/java/unit_lossless_round_trip_empty.java,
  tests/layers/cst/java/unit_lossless_round_trip_simple.java,
  tests/layers/cst/java/unit_lossless_round_trip_with_comments.java,
  tests/layers/cst/kotlin/unit_kotlin_diet_lossless_round_trip.kt]

Every source byte MUST appear in exactly one leaf of the CST, in both
full and diet parses, so the tree's text equals the source.

## REQ-1771

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs,
  tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs,
  tests/layers/cst/java/unit_lossless_round_trip_with_comments.java]

`TreeSink` MUST attach each trivia token (whitespace, newline, comment)
as leading trivia of the next meaningful token.

## REQ-1772

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs,
  tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs,
  tests/layers/cst/java/unit_lossless_round_trip_with_comments.java]

When the root node closes, `TreeSink` MUST attach the trivia remaining
at the end of the file to the root.

## REQ-1773

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs,
  tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs,
  tests/layers/cst/java/it_missing_operand.java,
  tests/layers/cst/kotlin/it_missing_operand.kt]

A next-token diagnostic that `TreeSink` materializes MUST span the next
non-trivia token from its start offset, or be zero-length at the end of
the source if no such token remains.

## REQ-1774

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/expr_field_access.java,
  tests/layers/cst/java/unit_lossless_round_trip_simple.java,
  tests/layers/cst/kotlin/expr_name_ref.kt,
  tests/layers/cst/kotlin/unit_nullable_receiver_extension_fun_simple.kt]

Every identifier token in the CST MUST sit inside a single-token `NAME`
or `NAME_REF` node (`KT_NAME` or `KT_NAME_REF` in Kotlin), `NAME` for a
declared or bound name and `NAME_REF` for a use.

## REQ-1775

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/expr_qualified_generic_types.java,
  tests/layers/cst/kotlin/tl_qualified_receiver_property_user_type_contains_all_segments.kt]

A dotted name MUST appear in the CST as a flat `NameRef ('.' NameRef)*`
sibling sequence, with no outer node wrapping the whole path.

## REQ-1776

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/FieldDeclarators.java,
  tests/layers/cst/java/stmt_local_var_cstyle_array_multi_decl_ok.java]

A Java variable declaration MUST yield one `DECLARATOR` node per
declared variable, the first included, each holding its own name,
dimensions, and initializer.

## REQ-1777

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-parser-tests/tests/it/main.rs]

`SyntaxKind` MUST NOT declare a node kind that the parser never
produces, so consumers never wait for nodes that never arrive.

## REQ-1778

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/item_tree_api/collector.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/module_dispatch.rs,
  tests/layers/cst/java/unit_module_entry_point.java]

Diet parse MUST parse `package-info.java` and `module-info.java` in
full.

## REQ-1779

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/item_tree_api/collector.rs]

Diet parse MUST keep the expression text of Java and Kotlin annotation
arguments, including Kotlin `@file:` annotations.

## REQ-1780

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/item_tree_api/collector.rs,
  tests/layers/cst/java/unit_diet_field_initializer_is_kept.java,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_01.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_02.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_03.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_04.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_05.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_06.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_07.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_08.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_09.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_10.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_survives_every_annotation_form_01.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_survives_every_annotation_form_02.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_survives_every_annotation_form_03.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_survives_every_annotation_form_04.kt]

Diet parse MUST keep the initializer expression of a Java static final
field and of a Kotlin `const val`.

## REQ-1781

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs]

`TreeSink` MUST build the Rowan green tree and the parse diagnostics
from the parser event stream and the raw token list alone.

## REQ-1800

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/codegen.rs]

The files `crates/syntax/vlie-ast-java/src/generated.rs` and
`crates/syntax/vlie-ast-kotlin/src/generated.rs` MUST NOT be edited by
hand; a change goes into the `.ungram` grammar and the files are
regenerated with `cargo xtask codegen`.

## REQ-1801

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-parser-tests/tests/it/main.rs]

A typed AST wrapper, or the `SyntaxNode` inside it, MUST NOT be stored
in a Salsa-tracked struct or returned from a tracked query; only stable
data such as `AstPtr`, `CstPtr`, text, ranges, and owned `ItemTree` data
crosses the boundary.

## REQ-1802

- class: functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests:
  [tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/accessors.rs]

The AST generator MUST NOT emit a `*_token()` accessor for a punctuation
token that a node can have more than once by its grammar rule.

## REQ-1803

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-parser-tests/tests/it/ast_accessors.rs,
  tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/accessors.rs]

The AST generator MUST emit a `*_token()` accessor for every keyword
slot in a grammar rule.

## REQ-1804

- class: functional
- status: approved
- revised: 2027-01-02
- verification: static
- tests: [crates/syntax/vlie-syntax/src/parser/support.rs,
  tests/crates/vlie-parser-tests/tests/it/ast_accessors.rs,
  tests/crates/vlie-parser-tests/tests/it/ast_slots.rs,
  tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs,
  tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/accessors.rs]

When two slots of a grammar rule can hold a child of the same kind, such
as `lhs` and `rhs` or `then_branch` and `else_branch`, each accessor
MUST return the child of its own slot or nothing, also when recovery
left a slot empty before the token that ends it and when a node of
another kind stands in the place of the child. The AST generator MUST
fail for a rule that doesn't tell such slots apart.

## REQ-1805

- class: functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests: [tests/crates/vlie-parser-tests/tests/it/ast_accessors.rs,
  tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/accessors.rs]

When a node names an element of type `T`, a list accessor over `T`
children of that node MUST leave the named element out.

## REQ-1806

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests:
  [tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/naming.rs]

Typed AST accessor method names MUST omit the language prefix
(`KtClassDecl::name()`, not `kt_name()`), while wrapper type names keep
their `Kt` prefix.

## REQ-1807

- class: functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests:
  [tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/naming.rs]

A typed AST accessor whose name is a strict or a reserved keyword of the
Rust 2024 edition MUST take a trailing underscore (`type` becomes
`type_()`), so the singular and plural forms share one stem.

## REQ-1808

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/main.rs]

Expression and statement lowering MUST keep the source pointer of an
operand or body that recovery wrapped in an `ERROR` node, for
`BinaryExpr` operands, call arguments, and `if`, `while`, and `do`
bodies.

## REQ-1809

- class: functional
- status: approved
- revised: 2026-12-31
- verification: static
- tests:
  [tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/emit.rs]

When the same accessor signature (method name, node type, and list or
single child) appears on two or more node types, the AST generator MUST
expose it through a shared `Has*` trait implemented by each of those
types. Two kinds of accessor stay methods of their node alone: one that
finds its child by the other slots of the node, and one whose method
name more node types have with another signature, which takes the trait
of that name.

## REQ-1860

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

A syntax-analysis check MUST NOT change the shape of the CST it reads.

## REQ-1861

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

A syntax-analysis check MUST NOT call a Salsa tracked query, because
checks run inside a Salsa query and a hidden dependency breaks
invalidation.

## REQ-1862

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_api/positioning_and_analysis.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/analysis.rs]

The output of one syntax-analysis check MUST NOT affect the output of
another.

## REQ-1863

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_api/positioning_and_analysis.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/analysis.rs]

Syntax analysis MUST return the same sorted diagnostics every time it
runs on the same CST.

## REQ-1864

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_api/positioning_and_analysis.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/analysis.rs]

`run_checks` MUST collect every diagnostic its checks report for a file,
without a per-file limit, in accordance with REQ-1273.

## REQ-1865

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_api/positioning_and_analysis.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

`run_checks` MUST return its diagnostics sorted by
`(range.start(), code)`.

## REQ-1866

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Syntax-analysis checks MUST decide from the finished CST alone, without
name resolution or type information.

## REQ-1867

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

`run_checks` MUST run every check for a file within a single pre-order
traversal of its CST.

## REQ-1912

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Java `break` or `continue` carries a label, the syntax analysis
MUST NOT report J19001 or J19003 for it; a labeled `break` or `continue`
that crosses a switch expression reports J19002 or J19004 instead, a
`continue` whose label names a non-loop statement reports J19009, and an
undefined label reports J06002.

## REQ-1950

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin `break`, `continue`, or `return` carries a label
(`break@label`), the syntax analysis MUST NOT report K19001, K19002, or
K19003 for it.

## REQ-7080

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs]

`vlie check` and the LSP server MUST NOT start a JVM.

## REQ-7091

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs]

The xtask corpus commands MUST detect each file's language from its
extension, `.java` as Java, `.kt` as Kotlin and `.kts` as KotlinScript,
which they skip as unsupported, and report the language on each file
result.

## REQ-7605

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/syntax/vlie-syntax/src/analysis/context.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/analysis.rs]

The CST validator MUST NOT panic on any input tree.
