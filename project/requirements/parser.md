---
artifact: requirements
topic: parser
revised: 2026-12-29
---

# Parser requirements

## REQ-1185

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/parser_recovery_budgets.rs,
  tests/layers/cst/java/it_wildcard_annotation_1.java,
  tests/layers/cst/java/it_wildcard_annotation_2.java,
  tests/layers/cst/java/query_diet_parse_java_simple.java,
  tests/layers/cst/java/query_diet_parse_returns_errors_for_invalid_syntax.java,
  tests/layers/cst/java/query_full_parse_java_simple.java,
  tests/layers/cst/java/unit_diet_lossless_round_trip.java,
  tests/layers/cst/java/unit_lossless_round_trip_complex.java,
  tests/layers/cst/java/unit_lossless_round_trip_empty.java,
  tests/layers/cst/java/unit_lossless_round_trip_simple.java,
  tests/layers/cst/java/unit_lossless_round_trip_with_comments.java,
  tests/layers/cst/kotlin/it_annotation_package_recovery.kt,
  tests/layers/cst/kotlin/query_diet_parse_kotlin_simple.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_lossless_round_trip.kt,
  tests/crates/vlie-parser-tests/tests/it/parser_properties.rs]

For every input and in both `Full` and `Diet` mode, the text of the
parsed tree MUST equal the source text.

## REQ-1186

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/parser_properties.rs,
  tests/layers/cst/java/unit_no_panic_on_garbage.java,
  tests/layers/cst/java/unit_no_panic_set_wildcard_return.java,
  tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs]

For any valid UTF-8 source string, the parsing pipeline MUST produce
tokens, a tree, and diagnostics without panicking.

## REQ-1187

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs]

Lexing and parsing MUST terminate in finite time for every input.

## REQ-1188

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs]

The same source, language, and parse mode MUST produce the same tokens,
tree, and diagnostics.

## REQ-1189

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs]

Every lexer, parser, and syntax-analysis diagnostic MUST carry a stable
`DiagnosticKind` code.

## REQ-1190

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs]

The syntax layers MUST NOT call semantic queries or infer types.

## REQ-1191

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs,
  tests/diagnostics/kotlin/01-syntax/DoWhileMissingRParen.kt,
  tests/layers/cst/kotlin/unit_missing_unary_operand.kt,
  tests/diagnostics/kotlin/01-syntax/TypealiasMissingEquals.kt]

When an expected token is missing, the parser MUST NOT insert a
synthetic token into the CST; it reports a zero-width diagnostic at the
expected position.

## REQ-1680

- class: functional
- status: approved
- revised: 2027-01-02
- verification: static
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs]

The parser MUST NOT allocate tree nodes; it emits a flat event list that
`TreeSink` turns into the tree.

## REQ-1681

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/java_parser_api/decls_module_and_recovery.rs,
  tests/crates/vlie-parser-tests/tests/it/kotlin_parser_api/decls_diet_and_stubs.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs,
  tests/layers/cst/java/unit_diet_method_body_becomes_block_stub.java,
  tests/layers/cst/kotlin/unit_kotlin_diet_fun_block_body_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_fun_expression_body_becomes_stub.kt]

In `ParseMode::Diet`, the parser MUST replace each method and function
body with a `BLOCK_STUB` or `EXPRESSION_BODY_STUB` node while parsing
every declaration in full.

## REQ-1682

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/java_parser_api/decls_module_and_recovery.rs,
  tests/crates/vlie-parser-tests/tests/it/java_parser_api/entry_types_and_lookahead.rs,
  tests/layers/cst/java/unit_module_entry_point.java,
  tests/crates/vlie-parser-tests/tests/it/query_api/module_dispatch.rs]

`parse_java_module` MUST parse `module-info.java` in `Full` mode
regardless of the requested mode.

## REQ-1683

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-parser-tests/tests/it/main.rs]

Every parser error emission MUST name a specific `DiagnosticKind`
variant rather than a string message.

## REQ-1684

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs]

Every parser `Marker` MUST be completed or abandoned before it is
dropped; debug builds panic on a dropped open marker.

## REQ-1685

- class: functional
- status: approved
- revised: 2027-01-02
- verification: static
- tests:
  [tests/crates/vlie-parser-tests/tests/it/kotlin_parser_api/decls_diet_and_stubs.rs]

Each Kotlin parse function that calls `kt_expect` MUST set
`p.context_error_code` before the call and restore the enclosing context
code after it.

## REQ-1686

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/kotlin_parser_api/exprs_stmts_newlines_and_types.rs,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_01.kt,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_02.kt,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_32.kt,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_41.kt,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_56.kt,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_65.kt,
  tests/layers/cst/kotlin/unit_selectors_continue_and_brackets_do_not_05.kt,
  tests/layers/cst/kotlin/unit_selectors_continue_and_brackets_do_not_06.kt,
  tests/pipeline/kotlin/02-statements/nl_leading_and_and_continues.kt,
  tests/pipeline/kotlin/02-statements/nl_trailing_dot_continues.kt,
  tests/pipeline/kotlin/02-statements/nl_plus_breaks_statement.kt]

When a newline precedes the next Kotlin token outside `()`, `[]`, and
`<>` and that token is not a continuation operator, the Kotlin parser
MUST end the current expression.

## REQ-1687

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/kotlin_parser_api/exprs_stmts_newlines_and_types.rs,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_01.kt,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_02.kt,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_32.kt,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_41.kt,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_56.kt,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_65.kt,
  tests/layers/cst/kotlin/unit_selectors_continue_and_brackets_do_not_05.kt,
  tests/layers/cst/kotlin/unit_selectors_continue_and_brackets_do_not_06.kt,
  tests/pipeline/kotlin/02-statements/nl_leading_and_and_continues.kt,
  tests/pipeline/kotlin/02-statements/nl_trailing_dot_continues.kt,
  tests/pipeline/kotlin/02-statements/nl_plus_breaks_statement.kt]

The Kotlin parser MUST NOT treat `in`, `!in`, `is`, `!is`, `::`,
arithmetic operators, or brackets as newline continuation operators.

## REQ-1688

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/layers/cst/kotlin/NameBasedDestructuring.kt]

When `val (a, b)` is followed by an identifier on a new line or by `by`,
the Kotlin parser MUST produce a `KT_DESTRUCTURING_DECL` rather than a
parenthesized-receiver property.

## REQ-1690

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/java_parser_api/decls_module_and_recovery.rs,
  tests/crates/vlie-parser-tests/tests/it/kotlin_parser_api/decls_diet_and_stubs.rs]

Diet parse MUST NOT emit a stub for an abstract method or any other
bodyless function.

## REQ-1691

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/layers/cst/kotlin/unit_kotlin_diet_inline_fun_body_is_kept.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_inline_fun_keeps_local_declarations_01.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_inline_fun_keeps_local_declarations_02.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_inline_fun_keeps_local_declarations_03.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_inline_fun_keeps_local_declarations_04.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_inline_fun_keeps_local_declarations_05.kt]

Diet parse MUST keep the full body of a Kotlin `inline fun`, because
call sites need it for inlining.

## REQ-1692

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/java_parser_api/entry_types_and_lookahead.rs,
  tests/layers/cst/java/it_yield_context.java]

When `yield` names a local variable in a postfix or assignment form such
as `yield++`, `yield[0]`, or `yield = x`, the Java parser MUST produce
an expression statement rather than a yield statement.

## REQ-1693

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs,
  tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/reparse.rs]

On a text edit, incremental reparse MUST re-parse only the smallest
reparse-boundary node whose text range contains the whole edit range.

## REQ-1740

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/it_missing_parameter_2.kt,
  tests/layers/cst/kotlin/it_missing_parameter_1.kt,
  tests/layers/cst/java/it_missing_lambda_parameter.java,
  tests/layers/cst/java/it_missing_declarator_1.java,
  tests/crates/vlie-parser-tests/tests/it/parser_recovery_budgets.rs]

The parser MUST NOT insert synthetic tokens into the tree during
recovery.

## REQ-1741

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/it_missing_operand.java,
  tests/layers/cst/kotlin/it_missing_operand.kt]

When expected syntax is missing, the parser MUST emit an `Event::Error`
for it.

## REQ-1742

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/pipeline/kotlin/01-expressions/expr_keyword_as_dot_member.kt,
  tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs,
  tests/layers/cst/kotlin/it_missing_parameter_1.kt,
  tests/layers/cst/kotlin/RecoverLists.kt,
  tests/layers/cst/java/it_wildcard_annotation_1.java,
  tests/layers/cst/java/it_module_package_recovery.java,
  tests/crates/vlie-parser-tests/tests/it/parser_recovery_budgets.rs]

When recovery skips tokens, the parser MUST wrap every skipped token in
an `ERROR` node.

## REQ-1743

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs,
  tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs,
  tests/crates/vlie-parser-tests/tests/it/parser_recovery_budgets.rs]

One recovery skip MUST skip at most 50 tokens (`MAX_RECOVERY_TOKENS`)
before it stops, so recovery never swallows the rest of a file.

## REQ-1744

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs]

When the parser calls `current()` 256 times without consuming a token,
`current()` MUST return `EOF`, so a stuck parse terminates without
panicking.

## REQ-1745

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs,
  tests/crates/vlie-parser-tests/tests/it/parser_recovery_budgets.rs]

After the parser has emitted 100 errors in one file, the parser MUST
suppress every further error in the same file.

## REQ-1746

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_api/parser_core_and_reparse.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs]

The parser MUST emit at most one error at a given byte offset, keeping
the first.

## REQ-1755

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/it_missing_operand.java,
  tests/layers/cst/kotlin/it_missing_operand.kt]

When an expression operand is missing, the parser MUST stop the Pratt
loop and report exactly one error for the missing operand.

## REQ-1830

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs]

Two independent parses of the same source text MUST produce equal
`ParseResult` values, so Salsa can backdate and skip recomputation.

## REQ-1831

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-ide-tests/tests/it/declaration_hash_contract.rs,
  tests/crates/vlie-ide-tests/tests/it/core_declaration_hashes.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/source_subtype_edges.rs,
  tests/crates/vlie-lsp-tests/tests/it/idle_public.rs,
  tests/crates/vlie-name-resolution-tests/tests/it/source_declaration_tokens.rs,
  tests/crates/vlie-parser-tests/tests/it/kotlin_stub_expansion.rs]

Background indexing MUST NOT trigger a full parse; it reads `diet_cst`
and never `full_cst`.

## REQ-1832

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

`ItemTree` construction MUST read only the diet CST.

## REQ-1833

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs]

The `full_cst` query MUST retain at most
`max(64, 4 * workers) * max(scale, 1)` entries (LRU), which is 64 up to
16 workers at scale 1, because full trees are large and an LRU smaller
than the number of live parses on a large machine evicts trees still in
use.

## REQ-1835

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs]

`syntax_diagnostics` MUST return the lexer, parser, and syntax-check
diagnostics of a file sorted by `(range.start(), code)`.

## REQ-1837

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostics_contract.rs]

`syntax_diagnostics` MUST run only for open or explicitly requested
files, never for every file during background indexing.

## REQ-1838

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs,
  tests/crates/vlie-lsp-tests/tests/it/session.rs,
  tests/crates/vlie-ide-tests/tests/it/diagnostics_contract.rs]

`syntax_check_diagnostics` MUST run only for open or explicitly
requested files.

## REQ-1839

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs]

`syntax_diagnostics` MUST take its parser diagnostics from the parse
errors of `full_cst`, so syntax errors inside the method bodies of an
open file appear in it.

## REQ-6215

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/token_cache.rs,
  tests/crates/vlie-lsp-tests/tests/it/wire/document_tests.rs,
  tests/crates/vlie-testsuite/tests/counts.rs,
  tests/crates/vlie-parser-tests/tests/it/syntax_contracts/lex_checkpoints.rs,
  tests/crates/vlie-parser-tests/tests/it/token_cache.rs]

The Java and Kotlin parsing pipelines MUST wire the incremental token
cache into reparse paths without re-lexing unchanged ranges, avoid
redundant re-lex passes for lexer diagnostics, and run CST validation
strictly on syntax-only checks without ad-hoc semantic scope resolution.

## REQ-7600

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/query_api/parser.rs]

When a Kotlin grammar rule fails a token expectation without setting a
context error code, the parser MUST emit a catch-all diagnostic in
release builds. Debug builds MUST assert that the context is set.

## REQ-7601

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/fault_recovery.rs,
  tests/crates/vlie-parser-tests/tests/it/parser_properties.rs,
  tests/crates/vlie-parser-tests/tests/it/parser_recovery_budgets.rs,
  tests/diagnostics/java/01-syntax/CreationArgumentsExpected_primitive_without_dimension.java,
  tests/diagnostics/java/01-syntax/CreationArgumentsExpected_primitive_without_dimension_negative.java,
  tests/diagnostics/java/01-syntax/ExpectedDot_super_without_member.java,
  tests/diagnostics/java/01-syntax/ExpectedEq_resource_without_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedEq_resource_without_initializer_negative.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_for_operands.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_missing_operand.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_missing_operand_negative.java,
  tests/diagnostics/java/01-syntax/ExpectedIdent_component_pattern_without_name.java,
  tests/diagnostics/java/01-syntax/ExpectedType_diamond_outside_creation.java,
  tests/diagnostics/java/01-syntax/ExpectedType_diamond_outside_creation_negative.java,
  tests/diagnostics/java/01-syntax/ExpectedType_missing_type.java,
  tests/diagnostics/java/01-syntax/ExpectedType_nested_diamond.java,
  tests/diagnostics/java/01-syntax/NotAStatement_switch_rule_expression.java,
  tests/diagnostics/java/01-syntax/UnexpectedInExpression_void_without_class.java,
  tests/diagnostics/java/01-syntax/UnexpectedInExpression_void_without_class_negative.java,
  tests/diagnostics/kotlin/01-syntax/AnnotationArgumentsInBracketsRecovery.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_missing_type.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_missing_type_negative.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedWhileKeyword_missing_condition.kt,
  tests/diagnostics/kotlin/01-syntax/NullableMarkerWithoutTypeRecovery.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInAsExpression_missing_type.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInCallArguments_two_arguments_without_comma.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInCatchClause_missing_type.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInCheckExpression_missing_operand.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInDefinitelyNonNullType_missing_side.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInDoBody_named_declaration.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInExpression_labeled_declaration.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInExpression_missing_operand.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInExpression_missing_operand_negative.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInForBody_missing_body.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInForBody_named_declaration.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInForHeader_missing_iterable.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInFunctionType_missing_parameter_type.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInIfBody_missing_branch.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInIfBody_named_declaration.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInIndexArguments_two_arguments_without_comma.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInStringTemplate_missing_expression.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInSuperTypeList_missing_type.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInTypeArgumentList_missing_argument.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInTypeArgumentList_unclosed_before_declaration.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInTypeConstraintList_missing_bound.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInWhenBody_missing_entry_body.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInWhenCondition_missing_operand.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInWhileBody_missing_body.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInWhileBody_named_declaration.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_syntax_error_in_type_position.kt]

When an expression or type is expected but none parses, the parser
SHOULD emit a context diagnostic or resynchronize, instead of dropping
the failure silently.

## REQ-7602

- class: non-functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/syntax_contracts/lex_checkpoints.rs,
  tests/crates/vlie-parser-tests/tests/it/token_cache.rs]

Incremental relexing of a language other than Java or Kotlin MUST return
empty or `ERROR` output instead of aborting the process.

## REQ-8052

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/it_type_argument_continuations.java,
  tests/layers/cst/java/TypeArgumentContinuations.java,
  crates/syntax/vlie-parser-java/src/types.rs]

The Java parser MUST split `>>` and `>>>` into closing `>` tokens in a
generic context, including triple-nested generics such as `A<B<C<D>>>`,
and keep them as shift operators in a shift context.

## REQ-8053

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-parser-tests/tests/it/main.rs]

Every Java and Kotlin composite `SyntaxKind` variant MUST carry a doc
comment.

## REQ-8054

- class: functional
- status: approved
- revised: 2026-12-23
- verification: static
- tests: [tests/crates/vlie-syntax-kind-tests/tests/reserved_ranges.rs,
  tests/crates/vlie-syntax-kind-tests/tests/taxonomy.rs]

Java composite node kinds MUST lie in the range 0x1000 to 0x1FFF and
Kotlin composite node kinds, prefixed `KT_`, in the range 0x2000 to
0x2FFF, so a range test identifies the language of a node.

## REQ-8055

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-xtask-verify-tests/tests/verify_contracts/codegen.rs]

Running the typed-CST code generator twice on the same `java.ungram` and
`kotlin.ungram` MUST produce identical output.

The drift check compares two independent generations of the checked-in
grammars to the committed ASTs and accessor tables.

## REQ-8056

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/ast_accessors.rs,
  tests/crates/vlie-parser-tests/tests/it/java_make.rs,
  tests/crates/vlie-parser-tests/tests/it/kotlin_make.rs]

Every generated typed CST node for Java and Kotlin MUST cast from a
`SyntaxNode` of its kind and expose its grammar fields as typed
accessors, such as `ClassDecl::name()` returning `Option<Name>`.

## REQ-8057

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/pipeline/java/05-types/type_array_type_multidim.java,
  tests/pipeline/java/05-types/type_generic_class_type.java,
  tests/pipeline/java/05-types/type_primitive_int.java,
  tests/pipeline/java/05-types/type_type_param_bounded.java,
  tests/pipeline/java/05-types/type_unbounded_wildcard.java,
  tests/pipeline/java/05-types/type_wildcard_extends.java,
  tests/pipeline/java/05-types/type_wildcard_super.java]

The Java parser MUST parse primitive types, array types, class types,
type parameters, and the wildcards `?`, `? extends T`, and `? super T`.

## REQ-8058

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/stmt_var_contextual.java,
  tests/layers/cst/java/type_var_type.java]

The Java parser MUST accept `var`, lexed as an identifier, in the
position of a local variable type.

## REQ-8059

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/TypeArgumentContinuations.java,
  tests/layers/cst/java/it_operator_grouping.java,
  tests/layers/cst/java/it_type_argument_continuations.java]

The Java parser MUST build expression trees that respect all 15 Java
operator precedence levels.

## REQ-8060

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/expr_cast_primitive.java,
  tests/layers/cst/java/expr_cast_reference.java,
  tests/layers/cst/java/expr_intersection_cast.java,
  tests/layers/cst/java/expr_lambda_expressions.java,
  tests/layers/cst/java/expr_paren_expr.java]

The Java parser MUST distinguish a cast, a parenthesized expression, and
a lambda expression in every case.

## REQ-8061

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/expr_lambda_expressions.java,
  tests/layers/cst/java/expr_lambda_multi_params.java,
  tests/layers/cst/java/expr_lambda_no_params.java]

The Java parser MUST parse lambda expressions in both the parameter-list
form and the single-identifier form.

## REQ-8062

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/SwitchExpressionColonYield.java,
  tests/layers/cst/java/expr_switch_expr.java,
  tests/layers/cst/java/it_yield_context.java]

The Java parser MUST parse switch expressions in both the arrow form and
the colon form.

## REQ-8063

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/layers/cst/java/unit_annotated_method_references_in_ternary_arms.java,
  tests/layers/cst/java/unit_annotated_constructor_method_reference_expression.java,
  tests/layers/cst/java/it_type_argument_continuations.java,
  tests/layers/cst/java/expr_type_arg_calls.java,
  tests/layers/cst/java/expr_method_reference.java,
  tests/layers/cst/java/TypeArgumentContinuations.java]

The Java parser MUST parse method references, including those with
explicit type arguments such as `Type::<T>method`.

## REQ-8064

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/FieldDeclarators.java,
  tests/layers/cst/java/unit_import_module_makes_import_module_decl_01.java,
  tests/pipeline/java/03-declarations/decl_enum_with_body.java,
  tests/pipeline/java/03-declarations/decl_record_decl.java,
  tests/pipeline/java/03-declarations/decl_sealed_interface.java,
  tests/pipeline/java/03-declarations/decl_simple_class.java,
  tests/pipeline/java/03-declarations/tl_annotation_type_decl.java]

The Java parser MUST parse the compilation unit, package and import
declarations, class, interface, enum, record, sealed and annotation type
declarations, methods, constructors, and fields, wrapping a
multi-declarator field in one field node with one declarator child per
variable.

## REQ-8065

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/pipeline/java/03-declarations/decl_record_decl.java,
  tests/pipeline/java/03-declarations/decl_sealed_interface.java]

The Java parser MUST recognize `sealed`, `non-sealed`, `record`, and
`permits` as keywords only in their contextual positions and as
identifiers elsewhere.

## REQ-8066

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/pipeline/java/03-declarations/decl_annotated_package.java,
  tests/pipeline/java/03-declarations/decl_annotated_type_param.java,
  tests/pipeline/java/03-declarations/decl_annotation_args.java]

The Java parser MUST attach an annotation on a declaration to that
declaration's node.

## REQ-8067

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/layers/cst/java/unit_both_modes_keep_access_modifiers_in_anonymous_classes_in_arrays.java,
  tests/layers/cst/java/unit_both_modes_keep_modifiers_in_closed_body_constructs.java,
  tests/layers/cst/java/unit_both_modes_report_the_brace_at_the_access_modifier_after_a_prefix_01.java,
  tests/layers/cst/java/unit_both_modes_report_the_brace_at_the_access_modifier_after_a_prefix_02.java,
  tests/layers/cst/java/unit_both_modes_report_the_brace_at_the_access_modifier_after_a_prefix_03.java,
  tests/layers/cst/java/unit_both_modes_report_the_brace_at_the_access_modifier_after_a_prefix_04.java,
  tests/layers/cst/java/unit_diet_open_body_ends_at_the_next_member_01.java,
  tests/layers/cst/java/unit_diet_open_body_ends_at_the_next_member_02.java,
  tests/layers/cst/java/unit_diet_open_body_ends_at_the_next_member_03.java,
  tests/layers/cst/java/unit_diet_open_body_ends_at_the_next_member_04.java,
  tests/layers/cst/java/unit_open_body_ends_at_access_modifier_with_one_missing_brace_01.java,
  tests/layers/cst/java/unit_open_body_ends_at_access_modifier_with_one_missing_brace_02.java,
  tests/layers/cst/java/unit_open_body_ends_at_access_modifier_with_one_missing_brace_03.java]

When a Java declaration is missing its `{` or `}`, the parser MUST
preserve the structure of the surrounding declarations.

## REQ-8068

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/NestedResourceArrayExpressions.java,
  tests/layers/cst/java/SwitchExpressionColonYield.java,
  tests/layers/cst/java/it_array_local_declarations.java,
  tests/layers/cst/java/stmt_all_statements.java,
  tests/layers/cst/java/stmt_local_var_cstyle_array_multi_decl_ok.java,
  tests/layers/cst/java/stmt_var_contextual.java]

The Java parser MUST parse every Java statement form: block, local
variable declaration (including `var`, `final`, and multi-declarator
forms), if, for, for-each, while, do-while, switch, try-with-resources,
return, throw, break, continue, assert, synchronized, labeled, yield,
empty, and expression statements.

## REQ-8069

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/TypeArgumentContinuations.java,
  tests/layers/cst/java/it_type_argument_continuations.java,
  tests/layers/cst/java/stmt_local_var_generic_array.java]

The Java parser MUST parse `Foo<Bar> x` as a local variable declaration
and `Foo < Bar` as a comparison expression.

## REQ-8070

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/it_yield_context.java]

The Java parser MUST treat `yield` as a keyword only inside a switch
body and as an identifier elsewhere.

## REQ-8071

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/it_missing_lambda_parameter.java,
  tests/layers/cst/java/it_missing_declarator_1.java,
  tests/crates/vlie-parser-tests/tests/it/parser_recovery_budgets.rs]

When a Java statement fails to parse, the parser MUST skip to a
statement recovery set without destroying the structure around the
statement.

## REQ-8072

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/ParenthesizedPattern.java,
  tests/layers/cst/java/expr_instanceof_nested_record_pattern.java,
  tests/layers/cst/java/expr_instanceof_record_pattern.java,
  tests/layers/cst/java/expr_instanceof_type_pattern.java]

The Java parser MUST parse type patterns, record patterns (including
nested record patterns), and unnamed patterns in both `instanceof` tests
and switch case labels.

## REQ-8073

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/java/SwitchGuard.java,
  tests/layers/cst/java/expr_switch_when_guard.java,
  tests/layers/cst/java/stmt_when_guard_cases.java]

The Java parser MUST parse guarded case patterns, treating `when` as a
contextual keyword.

## REQ-8075

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/query_api/module_dispatch.rs,
  tests/layers/cst/java/ModuleInfo.java,
  tests/layers/cst/java/unit_module_entry_point.java,
  tests/layers/cst/java/unit_module_dispatch_by_name.java,
  tests/layers/cst/java/unit_module_descriptor_shape.java,
  tests/layers/cst/java/ModuleInfoContextualWords.java]

The Java module grammar MUST parse the `requires` (with `static` and
`transitive`), `exports... to`, `opens`, `uses`, and `provides... with`
directives.

## REQ-8076

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

The Java and Kotlin parsers SHOULD reach a cold throughput of at least
200 MB/s, a hot throughput of at least 400 MB/s, and parse a 50 KB file
in under 0.5 ms.

## REQ-8077

- class: non-functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/counts.rs]

When a pull request changes how many events the parsers emit, or how
many speculative parses and events they discard, on the counting
fixture, CI MUST fail until the recorded counts change with it. A
wall-clock regression of more than 5% against a saved baseline is a
local goal, measured with `cargo xtask bench`.

## REQ-8078

- class: functional
- status: approved
- revised: 2026-12-23
- verification: evaluation
- tests: [tests/crates/vlie-corpus-tests/tests/it/cli.rs,
  tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs]

The Java parser MUST report no parse error on any file of the OpenJDK
corpus that `javac` accepts in parse-only mode.

## REQ-8079

- class: functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs]

The lossless invariant MUST hold for every file of the OpenJDK and
Kotlin compiler corpora.

## REQ-8080

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs,
  tests/crates/vlie-corpus-tests/tests/it/source_check_public.rs]

The Java parser conformance check MUST report false positives, false
negatives, and error-position mismatches greater than 50 bytes against
the `javac` parse-only manifest.

## REQ-8081

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/query_api/reparse.rs]

For any edit to a Java or Kotlin file, an incremental reparse MUST
produce a tree identical to a full reparse of the edited text.

## REQ-8082

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When no enclosing block, declaration, or class body contains an edit,
the parser MUST fall back to a full reparse.

## REQ-8083

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation

A single-character edit inside a method body SHOULD reparse in well
under the latency of a full reparse of the file.

## REQ-8084

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Running the parser tests with `UPDATE_EXPECT=1` MUST regenerate every
stale inline and file snapshot.

## REQ-8087

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/parser_recovery_budgets.rs,
  tests/diagnostics/java/01-syntax/ExtraneousSemicolon_semicolon_before_module.java,
  tests/diagnostics/java/01-syntax/PrematureEOF_open_at_eof.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_malformed_open_module_header.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_malformed_open_module_header_semicolon.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_before_semicolon.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_incomplete_name.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_name_before_semicolon.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_name_trailing_dot.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_without_module.java,
  tests/diagnostics/java/01-syntax/UnexpectedInModule_type_after_the_module.java,
  tests/layers/cst/kotlin/it_newline_recovery.kt,
  tests/layers/cst/kotlin/it_missing_operand.kt,
  tests/layers/cst/kotlin/RecoverModifierRun.kt,
  tests/layers/cst/java/it_missing_operand.java,
  tests/diagnostics/kotlin/01-syntax/ModifiersWithoutDeclaration.kt,
  tests/diagnostics/kotlin/01-syntax/MissingListSeparator.kt,
  tests/diagnostics/kotlin/01-syntax/MissingBodyOrOperand.kt,
  tests/diagnostics/kotlin/01-syntax/ListElementsAfterMissingComma.kt,
  tests/diagnostics/kotlin/01-syntax/ImportErrors.kt,
  tests/diagnostics/java/25-modules/ModuleInfoWithoutModule_declares_a_type_negative.java]

One parse error MUST NOT cascade into diagnostics on unrelated code.

## REQ-8088

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Every parser diagnostic code MUST carry a clear, actionable message.

## REQ-8090

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_24.kt,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_48.kt,
  tests/layers/cst/kotlin/unit_a_break_after_any_operator_continues_and_before_only_some_72.kt,
  tests/pipeline/kotlin/02-statements/nl_paren_disables_newline_significance.kt,
  tests/pipeline/kotlin/02-statements/nl_bracket_disables_newline_significance.kt]

Inside parentheses and brackets, the Kotlin parser MUST NOT treat a
newline as a statement terminator.

## REQ-8092

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests: [tests/diagnostics/kotlin/01-syntax/LongTypeListsAreClean.kt,
  tests/diagnostics/kotlin/06-resolution/AnnotatedNullableCallbackDefaults.kt,
  tests/layers/cst/kotlin/AnnotatedNullableCallbackType.kt,
  tests/layers/cst/kotlin/decl_paren_function_type_receiver_on_fun_decl.kt,
  tests/pipeline/kotlin/05-types/type_definitely_non_null.kt,
  tests/pipeline/kotlin/05-types/type_function_type.kt,
  tests/pipeline/kotlin/05-types/type_nullable_type.kt,
  tests/pipeline/kotlin/05-types/type_paren_type.kt,
  tests/pipeline/kotlin/05-types/type_user_type_with_no_args.kt]

The Kotlin parser MUST parse user types, nullable types, function types
(including those with a receiver such as `A.(B) -> C`), parenthesized
types, and definitely-non-null types such as `T & Any`. In a type
annotation, a value-argument list MUST be attempted first. When the
argument list cannot be parsed or an arrow follows, and whitespace or a
comment precedes its opening parenthesis, the parser MUST roll back to
parse the type. This includes nullable and non-nullable function types
and type projections.

## REQ-8093

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/pipeline/kotlin/05-types/type_variance_projection.kt,
  tests/pipeline/kotlin/05-types/type_star_projection.kt,
  tests/pipeline/kotlin/05-types/type_in_variance.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_names_that_are_modifiers.kt]

The Kotlin parser MUST parse `in` and `out` variance annotations and `*`
star projections in type arguments.

## REQ-8094

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ConstraintsWithoutTypeParameters.kt,
  tests/layers/cst/kotlin/it_where_clause_terminators.kt,
  tests/layers/cst/kotlin/tl_annotated_where_clause_type_constraint.kt]

The Kotlin parser MUST parse `where T: A, T: B` type constraint lists.

## REQ-8095

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/NestedControlPostfixExpressions.kt,
  tests/layers/cst/kotlin/it_operator_grouping.kt]

The Kotlin parser MUST build expression trees that respect all 14 Kotlin
operator precedence levels.

## REQ-8097

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/layers/cst/kotlin/unit_selectors_continue_and_brackets_do_not_01.kt,
  tests/layers/cst/kotlin/unit_selectors_continue_and_brackets_do_not_02.kt,
  tests/layers/cst/kotlin/unit_selectors_continue_and_brackets_do_not_06.kt,
  tests/pipeline/kotlin/02-statements/nl_dot_after_newline_continues.kt,
  tests/pipeline/kotlin/02-statements/nl_safe_dot_after_newline_continues.kt]

The Kotlin parser MUST chain the navigation suffixes `.` and `?.` across
newlines, and not `::`, which the reference kotlinc parses after a
newline as a new callable reference.

## REQ-8098

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/pipeline/kotlin/02-statements/nl_trailing_lambda_next_line_breaks.kt]

The Kotlin parser MUST attach a trailing lambda to a call only when the
lambda starts on the same line as the call.

## REQ-8099

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/pipeline/kotlin/01-expressions/expr_infix_call.kt,
  tests/pipeline/kotlin/03-declarations/tl_property_named_set_followed_by_infix_call.kt]

The Kotlin parser MUST distinguish an infix function call such as
`a foo b` from the start of a new statement.

## REQ-8100

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/expr_as_cast.kt,
  tests/layers/cst/kotlin/expr_in_check.kt,
  tests/layers/cst/kotlin/expr_is_check.kt,
  tests/layers/cst/kotlin/it_operator_grouping.kt]

The Kotlin parser MUST parse the operators `as`, `as?`, `is`, `!is`,
`in`, and `!in` with a type operand where the operator takes a type and
an expression operand where it takes an expression.

## REQ-8101

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/expr_non_null_assertion.kt]

The Kotlin parser MUST parse `!!` as a postfix operator and never as a
`!` prefix of the next expression.

## REQ-8102

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/ConstructedFragments.kt,
  tests/layers/cst/kotlin/expr_when_basic.kt,
  tests/layers/cst/kotlin/expr_when_guard.kt,
  tests/layers/cst/kotlin/expr_when_no_subject.kt,
  tests/layers/cst/kotlin/expr_when_subject_variable.kt,
  tests/diagnostics/kotlin/01-syntax/ConstructedBranchBoundaries.kt,
  tests/layers/cst/kotlin/ConstructedBranchBoundaries.kt]

The Kotlin parser MUST parse `when` with and without a subject, with
guard clauses, and with every entry form.

## REQ-8103

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/expr_if_else_empty_semicolon.kt,
  tests/layers/cst/kotlin/expr_if_expr.kt]

The Kotlin parser MUST parse `if` and `else` as an expression in value
position, with the `else` branch optional.

## REQ-8104

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/expr_try_catch.kt,
  tests/layers/cst/kotlin/expr_try_catch_finally.kt,
  tests/layers/cst/kotlin/expr_try_finally.kt]

The Kotlin parser MUST parse `try`, `catch`, and `finally` as an
expression, treating `catch` and `finally` as soft keywords.

## REQ-8105

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/expr_break_with_label.kt,
  tests/layers/cst/kotlin/expr_lambda_no_params.kt,
  tests/layers/cst/kotlin/expr_lambda_with_params.kt,
  tests/layers/cst/kotlin/expr_object_literal_multiple_supertypes.kt,
  tests/layers/cst/kotlin/expr_object_literal_simple.kt,
  tests/layers/cst/kotlin/expr_return_expr.kt,
  tests/layers/cst/kotlin/expr_throw_expr.kt]

The Kotlin parser MUST parse object literals and anonymous class bodies,
lambdas with and without a parameter list, and the jump expressions
`return`, `break`, `continue`, and `throw`.

## REQ-8106

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/expr_labeled_expr.kt,
  tests/layers/cst/kotlin/expr_return_with_label.kt,
  tests/layers/cst/kotlin/expr_this_at_newline_not_labeled_by_next_line_annotation.kt]

The Kotlin parser MUST parse labeled expressions and the qualified forms
`this@label` and `super@label`.

## REQ-8107

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/decl_class_with_body.kt,
  tests/pipeline/kotlin/03-declarations/decl_companion_object.kt,
  tests/pipeline/kotlin/03-declarations/decl_data_class.kt,
  tests/pipeline/kotlin/03-declarations/decl_enum_class_detected_from_modifiers.kt,
  tests/pipeline/kotlin/03-declarations/decl_interface_decl.kt,
  tests/pipeline/kotlin/03-declarations/decl_object_decl.kt]

The Kotlin parser MUST parse classes, interfaces, objects, companion
objects, data classes, and enum classes with their member lists.

## REQ-8108

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/AnonymousFunctionReceiversAreClean.kt,
  tests/layers/cst/kotlin/NullableExtensionReceiver.kt,
  tests/layers/cst/kotlin/tl_qualified_receiver_property_user_type_contains_all_segments.kt,
  tests/layers/cst/kotlin/unit_nullable_receiver_extension_fun_generic.kt,
  tests/layers/cst/kotlin/unit_nullable_receiver_extension_fun_simple.kt,
  tests/layers/cst/kotlin/unit_nullable_receiver_extension_fun_with_type_bound.kt,
  tests/diagnostics/kotlin/01-syntax/NullableExtensionReceiver.kt,
  tests/layers/cst/kotlin/AnonymousFunctionReceivers.kt,
  tests/layers/cst/kotlin/ConstructedFragments.kt,
  tests/diagnostics/kotlin/01-syntax/ConstructedBranchBoundaries.kt,
  tests/layers/cst/kotlin/ConstructedBranchBoundaries.kt]

The Kotlin parser MUST parse functions and properties with an optional
extension receiver type and keep the receiver type separate from the
member name. For a nullable named receiver, the question mark MUST
belong to the receiver type and the dot MUST separate it from the member
name.

## REQ-8109

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/layers/cst/kotlin/unit_kotlin_diet_init_block_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_secondary_constructor_body_becomes_stub.kt,
  tests/pipeline/kotlin/03-declarations/decl_typealias_decl.kt]

The Kotlin parser MUST parse type aliases, secondary constructors, and
`init` blocks.

## REQ-8110

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/kotlin_annotations.rs,
  tests/diagnostics/kotlin/01-syntax/AnnotationShapesBeforeDeclarationsAreClean.kt,
  tests/layers/cst/kotlin/unit_annotation_with_type_arg_no_wrapper_node.kt,
  tests/layers/cst/kotlin/unit_annotation_qualified_with_type_arg_flat.kt,
  tests/layers/cst/kotlin/unit_annotation_multiple_type_args_flat.kt,
  tests/layers/cst/kotlin/unit_annotation_before_function_type_emits_modifier_list.kt,
  tests/layers/cst/kotlin/tl_bracket_annotation_args_wrapped_in_value_arg_list.kt,
  tests/layers/cst/kotlin/expr_annotation_use_site_target_on_expr.kt,
  tests/diagnostics/kotlin/01-syntax/MalformedAnnotations.kt,
  tests/diagnostics/kotlin/01-syntax/BracketAnnotatedExpressions.kt]

The Kotlin parser MUST parse the full Kotlin modifier and annotation
set, including annotation use-site targets and bracketed annotation
lists, on declarations and on expressions.

## REQ-8111

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/pipeline/kotlin/03-declarations/decl_class_with_primary_constructor.kt]

The Kotlin parser MUST parse a primary constructor parameter list whose
parameters declare properties with `val` or `var`.

## REQ-8112

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/layers/cst/kotlin/RecoverLoopHeaders.kt,
  tests/pipeline/kotlin/02-statements/stmt_destructuring_for.kt,
  tests/pipeline/kotlin/02-statements/stmt_do_while_loop.kt,
  tests/pipeline/kotlin/02-statements/stmt_for_loop.kt,
  tests/pipeline/kotlin/02-statements/stmt_while_loop.kt]

The Kotlin parser MUST parse `for`, `while`, and `do-while` loops,
including destructuring patterns in the `for` variable.

## REQ-8113

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/expr_assignment.kt,
  tests/layers/cst/kotlin/it_operator_grouping.kt,
  tests/pipeline/kotlin/02-statements/stmt_augmented_assignment.kt]

The Kotlin parser MUST parse assignment and compound assignment
statements such as `+=` and `-=`.

## REQ-8114

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/kotlin_destructuring.rs,
  tests/diagnostics/kotlin/01-syntax/DestructuringEntriesAreClean.kt,
  tests/diagnostics/kotlin/01-syntax/DestructuringEntryErrors.kt,
  tests/diagnostics/kotlin/01-syntax/DestructuringInBodiesIsClean.kt,
  tests/diagnostics/kotlin/01-syntax/DestructuringOutsideBody.kt,
  tests/layers/cst/kotlin/DestructuringDecl.kt,
  tests/pipeline/kotlin/02-statements/stmt_val_destructuring_decl.kt]

The Kotlin parser MUST parse positional destructuring declarations such
as `val (a, b) = pair`.

## REQ-8115

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/layers/cst/kotlin/expr_string_template_complex_interpolation.kt,
  tests/layers/cst/kotlin/expr_string_template_multiple_parts.kt,
  tests/layers/cst/kotlin/expr_string_template_nested.kt,
  tests/layers/cst/kotlin/expr_string_template_simple_interpolation.kt]

The Kotlin parser MUST assemble simple `$name` and complex `${expr}`
interpolation, including nested templates and multi-line templates, into
string template expression nodes.

## REQ-8116

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/layers/cst/kotlin/unit_an_interpolation_reads_newlines_as_the_code_around_its_string_does_01.kt,
  tests/layers/cst/kotlin/unit_an_interpolation_reads_newlines_as_the_code_around_its_string_does_02.kt,
  tests/layers/cst/kotlin/unit_an_interpolation_reads_newlines_as_the_code_around_its_string_does_03.kt,
  tests/layers/cst/kotlin/unit_an_interpolation_reads_newlines_as_the_code_around_its_string_does_04.kt,
  tests/layers/cst/kotlin/unit_an_interpolation_reads_newlines_as_the_code_around_its_string_does_05.kt]

Inside a `${ }` interpolation, the Kotlin parser MUST treat a newline as
the code around the string does: as significant outside parentheses and
brackets, and as whitespace inside them.

## REQ-8117

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/SoftKeywordParameterNamesAreClean.kt,
  tests/pipeline/kotlin/02-statements/stmt_soft_keyword_sealed_as_function_name.kt,
  tests/pipeline/kotlin/02-statements/stmt_soft_keyword_data_as_identifier.kt,
  tests/layers/cst/kotlin/tl_enum_entry_named_with_modifier_keyword.kt,
  tests/diagnostics/kotlin/01-syntax/VarargParameterNamedAsSoftKeywordIsClean.kt]

The Kotlin parser MUST parse soft keywords such as `data`, `sealed`, and
`by` as identifiers in non-modifier positions.

## REQ-8118

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/GetAfterLocalProperty.kt,
  tests/layers/cst/kotlin/it_get_after_local_property.kt,
  tests/layers/cst/kotlin/it_where_clause_terminators.kt,
  tests/diagnostics/kotlin/01-syntax/GetAfterLocalPropertyNestedClass.kt]

The Kotlin parser MUST parse `get` and `set` as property accessors after
a top-level or member property declaration and as ordinary identifiers
elsewhere, including local statement bodies.

## REQ-8120

- class: non-functional
- status: approved
- revised: 2026-12-31
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs]

The source corpus download MUST pin each source to a full commit hash
and verify what it receives against it, so a repeated download leaves
the source unchanged. A download at a new commit MUST leave the cache of
that source holding exactly the files of the new commit.

## REQ-8122

- class: functional
- status: approved
- revised: 2026-12-23
- verification: evaluation
- tests: [tests/layers/cst/kotlin/it_where_clause_terminators.kt,
  tests/layers/cst/kotlin/it_get_after_local_property.kt,
  tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs]

Every valid Kotlin corpus file MUST parse without `ERROR` nodes unless
it carries a documented known limitation.

## REQ-8123

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

The Kotlin newline test corpus MUST hold at least 15 gold-CST fixtures
covering continuation operators, operator breaks, suppression inside
parentheses and brackets, trailing lambdas, `when` entries, complex
chains, and `return` termination.

## REQ-8124

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [crates/syntax/vlie-syntax/src/parser/core/speculation.rs,
  tests/crates/vlie-parser-tests/tests/it/parser_recovery_budgets.rs,
  tests/diagnostics/kotlin/01-syntax/SoftKeywordEntryNamesAreClean.kt,
  tests/diagnostics/kotlin/01-syntax/SoftKeywordParameterNamesAreClean.kt,
  tests/diagnostics/kotlin/01-syntax/VarargParameterNamedAsSoftKeywordIsClean.kt,
  tests/layers/cst/kotlin/it_get_after_local_property.kt,
  tests/layers/cst/kotlin/tl_property_named_set_followed_by_infix_call.kt]

Backtracking over a Kotlin soft keyword MUST NOT produce a recovery
diagnostic.

## REQ-8125

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/kotlin_declaration_recovery.rs,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_declaration_after_unclosed_list.kt,
  tests/layers/cst/kotlin/RecoverUnclosedHeaders.kt,
  tests/layers/cst/kotlin/it_newline_recovery.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_expression_ends_at_the_declaration_an_open_list_runs_into_01.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_expression_ends_at_the_declaration_an_open_list_runs_into_15.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_expression_ends_at_the_declaration_an_open_list_runs_into_16.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_expression_ends_at_the_declaration_an_open_list_runs_into_17.kt,
  tests/layers/cst/kotlin/unit_kotlin_unclosed_argument_list_keeps_the_place_it_ends_in_01.kt,
  tests/layers/cst/kotlin/unit_unclosed_control_header_keeps_declaration_for.kt,
  tests/layers/cst/kotlin/unit_unclosed_control_header_keeps_declaration_for_without_in.kt,
  tests/layers/cst/kotlin/unit_unclosed_control_header_keeps_declaration_while.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_declaration_after_catch_header.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/ValReassignment_declaration_after_argument_list.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_syntax_error_in_other_body_syntax_error_in_catch_header.kt,
  tests/diagnostics/kotlin/01-syntax/UnclosedHeaders.kt,
  tests/diagnostics/kotlin/01-syntax/MissingMemberNameAfterDot.kt,
  tests/crates/vlie-parser-tests/tests/it/parser_recovery_budgets.rs]

Kotlin parser recovery MUST NOT swallow valid code across a line break.

## REQ-8126

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static

Java and Kotlin parser gold tests MUST share one gold format so their
results compare directly.

## REQ-8127

- class: non-functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/counts.rs]

Backtracking SHOULD account for less than 5% of Kotlin parse work,
counted as the parser events that speculative parses discard out of all
the events the parser emits.

## REQ-8128

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/layers/cst/java/unit_diet_abstract_method_no_stub.java,
  tests/layers/cst/java/unit_diet_constructor_body_becomes_block_stub.java,
  tests/layers/cst/java/unit_diet_field_initializer_is_kept.java,
  tests/layers/cst/java/unit_diet_instance_initializer_becomes_block_stub.java,
  tests/layers/cst/java/unit_diet_method_body_becomes_block_stub.java,
  tests/layers/cst/java/unit_diet_multiple_methods.java,
  tests/layers/cst/java/unit_diet_static_initializer_becomes_block_stub.java,
  tests/layers/cst/kotlin/unit_kotlin_diet_fun_block_body_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_fun_expression_body_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_init_block_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_property_delegate_stays_a_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_property_getter_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_property_initializer_balances_delimiters_and_strings.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_property_initializer_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_property_setter_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_secondary_constructor_body_becomes_stub.kt]

In diet parse mode, the parser MUST replace each skipped body with a
block or expression-body stub node found by a brace-balanced skip.

## REQ-8129

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/layers/cst/java/unit_diet_static_initializer_becomes_block_stub.java,
  tests/layers/cst/java/unit_diet_multiple_methods.java,
  tests/layers/cst/java/unit_diet_method_body_becomes_block_stub.java,
  tests/layers/cst/java/unit_diet_instance_initializer_becomes_block_stub.java,
  tests/layers/cst/java/unit_diet_field_initializer_is_kept.java,
  tests/layers/cst/java/unit_diet_constructor_body_becomes_block_stub.java,
  tests/layers/cst/java/unit_diet_abstract_method_no_stub.java,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/collector.rs]

In Java diet parse mode, the parser MUST skip method, constructor, and
initializer bodies while keeping annotation arguments and static final
field initializers.

## REQ-8130

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-declaration-tests/tests/it/item_tree_api/collector.rs,
  tests/layers/cst/kotlin/unit_kotlin_diet_secondary_constructor_body_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_property_setter_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_property_initializer_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_property_initializer_balances_delimiters_and_strings.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_property_getter_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_property_delegate_stays_a_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_inline_fun_keeps_local_declarations_05.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_inline_fun_keeps_local_declarations_04.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_inline_fun_keeps_local_declarations_03.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_inline_fun_keeps_local_declarations_02.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_inline_fun_keeps_local_declarations_01.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_inline_fun_body_is_kept.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_init_block_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_fun_expression_body_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_fun_block_body_becomes_stub.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_survives_every_annotation_form_04.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_survives_every_annotation_form_03.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_survives_every_annotation_form_02.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_survives_every_annotation_form_01.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_10.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_09.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_08.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_07.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_06.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_05.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_04.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_03.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_02.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_const_val_initializer_is_kept_01.kt,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_adoption.rs,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/queries.rs]

In Kotlin diet parse mode, the parser MUST keep the bodies of inline
functions and the initializers of `const val` properties while skipping
other function bodies and property initializers.

## REQ-8131

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/crates/vlie-parser-tests/tests/it/kotlin_declaration_recovery.rs,
  tests/layers/cst/java/unit_diet_open_body_ends_at_the_next_member_01.java,
  tests/layers/cst/java/unit_diet_preserves_class_structure.java,
  tests/layers/cst/kotlin/unit_kotlin_diet_expression_accessor_stops_at_its_sibling_01.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_expression_accessor_stops_at_its_sibling_02.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_expression_accessor_stops_at_its_sibling_03.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_initializer_ends_where_the_full_parser_ends_it.kt,
  tests/layers/cst/kotlin/unit_kotlin_diet_preserves_class_structure.kt,
  tests/layers/items/kotlin/AnnotatedAccessor.kt,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/collector.rs,
  tests/crates/vlie-declaration-tests/tests/it/declaration_queries.rs,
  tests/layers/items/java/OpenMethodBody.java,
  tests/layers/items/java/AnnotatedOpenMethodBody.java]

A diet parse MUST produce the same declaration structure as a full parse
of the same file. Each Kotlin property accessor MUST retain its own
declaration even when the preceding accessor has an expression body.

## REQ-8132

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: evaluation
- tests: [tests/crates/vlie-bench-tests/tests/bench_api.rs]

A diet parse SHOULD be measurably faster than a full parse on real
files.

## REQ-8133

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/layers/items/kotlin/declaration_views/ConstructorProperties.kt,
  tests/layers/items/kotlin/collector_headers/Declarations.kt,
  tests/layers/items/java/collector_headers/Declarations.java,
  tests/crates/vlie-testsuite/tests/layers.rs]

The ItemTree collector MUST extract every class, interface, enum,
record, annotation type, function, property, and type alias from a
diet-parsed Java or Kotlin file.

## REQ-8134

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/layers/items/kotlin/query_headers/ContextDeclarations.kt,
  tests/layers/items/kotlin/declaration_views/DeclarationModifiers.kt,
  tests/layers/items/kotlin/annotation_ownership/AnnotatedFunctionTypes.kt,
  tests/layers/items/kotlin/annotation_ownership/AnnotatedContextParameters.kt,
  tests/layers/items/kotlin/annotation_ownership/AnnotatedBackingFields.kt,
  tests/layers/items/kotlin/AnnotatedNullableType.kt,
  tests/layers/items/java/query_headers/GenericHeaders.java,
  tests/layers/items/java/collector_headers/RecordMembers.java,
  tests/crates/vlie-testsuite/tests/layers.rs]

The ItemTree collector MUST attach each declaration's modifiers, type
parameters, and annotations to that declaration.

## REQ-8135

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/items/kotlin/collector_headers/Imports.kt,
  tests/layers/items/java/collector_headers/Imports.java,
  tests/crates/vlie-testsuite/tests/layers.rs]

The ItemTree collector MUST extract the package declaration and every
import statement of a file.

## REQ-8136

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/layers/items/java/query_headers/ModuleDirectives.java,
  tests/layers/items/java/ModuleInfo.java]

The ItemTree collector MUST extract the `requires` and `exports`
directives of a `module-info.java` file.

## REQ-8137

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-tests/tests/it/main.rs]

HIR body lowering MUST register the methods of Java anonymous classes
and Kotlin object literals.

## REQ-8138

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-hir-tests/tests/it/main.rs]

HIR body lowering MUST register local classes and local functions
declared in a body.

## REQ-8139

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/crates/vlie-hir-tests/tests/it/query_api/bodies_and_sites.rs,
  tests/crates/vlie-hir-tests/tests/it/lower_misc_tests.rs,
  tests/crates/vlie-hir-tests/tests/it/main.rs]

HIR body lowering MUST record a source map from each HIR node to its CST
node and from each lowered CST node back to its HIR node.

## REQ-8140

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/ScriptStatements.kts,
  tests/layers/cst/kotlin/unit_a_script_holds_statements_beside_declarations.kts,
  tests/layers/cst/kotlin/unit_a_script_recovers_after_an_unmatched_brace.kts]

When a Kotlin file has the `.kts` extension, the parser MUST accept
statements, declarations, and expressions at file scope under a
script-file root node.

## REQ-8141

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/main.rs]

Common Gradle build scripts such as `build.gradle.kts` and
`settings.gradle.kts` MUST parse without errors.

## REQ-8142

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The formatter MUST format `.kts` script files.

## REQ-8146

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/diagnostics/java/01-syntax/CatchWithoutTry_catch_as_statement.java,
  tests/diagnostics/java/01-syntax/ElseWithoutIf_else_starts_block.java,
  tests/diagnostics/java/01-syntax/FinallyWithoutTry_finally_as_statement.java,
  tests/diagnostics/java/01-syntax/NotAStatement_binary_expression.java,
  tests/diagnostics/java/01-syntax/OrphanedCaseOrDefault_case_in_block.java,
  tests/diagnostics/java/01-syntax/OrphanedCaseOrDefault_default_in_block.java]

The CST validator MUST report the Java structural errors for mixed
switch styles, mixed lambda parameter types, `var` without initializer
or with array notation, misplaced or repeated varargs, abstract or
native methods with bodies, `try` without `catch` or `finally`, orphaned
`catch`, `finally`, `else`, `case`, and `default`, misplaced `void`,
class, and statements, not-a-statement expressions, and duplicate
labels.

## REQ-8147

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/literals.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modifier.rs]

The CST validator MUST report duplicate, conflicting, and misplaced Java
modifiers, `break`, `continue`, `yield`, and `return` outside their
permitted enclosing construct, and integer and floating-point literals
out of range.

## REQ-8149

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/class_object.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/function.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/label.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/literals.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/modifier.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/property.rs]

The CST validator MUST report the Kotlin structural errors for modifier
violations, `break`, `continue`, and `return` outside their construct,
invalid `const` and `lateinit` properties, misplaced or repeated
companion objects and interface `init` blocks, abstract or external
functions with bodies, misplaced or repeated varargs, `tailrec` on
non-final functions, subjectless `when` entries without a condition,
out-of-range integer literals, and undefined labels.

## REQ-8150

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

CST validator diagnostics MUST use the service-layer diagnostic shape of
file, range, severity, code, and message.

## REQ-8153

- class: non-functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests: [crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries_full_coverage.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs]

When `lexer_diagnostics`, the `full_cst` parse errors, and
`syntax_check_diagnostics` return unchanged values, the Salsa cache MUST
reuse the previous `syntax_diagnostics` result.

## REQ-8154

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs]

Every CST validator check MUST receive the file's target language
version, resolved per file through the project model.

## REQ-8157

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/pipeline/kotlin/03-declarations/decl_bracket_destructuring_forms.kt,
  tests/pipeline/kotlin/03-declarations/decl_unclosed_bracket_lambda_destructuring.kt]

The Kotlin parser SHOULD accept the name-based `[x, y]` destructuring
syntax in lambda parameters, for-loop variables, and destructuring
declarations.

## REQ-8158

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs,
  tests/crates/vlie-parser-tests/tests/it/kotlin_annotations.rs,
  tests/crates/vlie-parser-tests/tests/it/kotlin_destructuring.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/01-syntax/AnnotatedFullFormDestructuringIsClean.kt,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/pipeline/kotlin/03-declarations/decl_full_form_destructuring_declarations.kt,
  tests/layers/cst/kotlin/NameBasedDestructuring.kt]

The Kotlin parser SHOULD accept the parenthesized
`(val first, val second) = expr` destructuring form.

## REQ-8159

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/layers.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/pipeline/kotlin/03-declarations/decl_name_based_destructuring_components.kt,
  tests/pipeline/kotlin/02-statements/DestructuringForms.kt]

The Kotlin parser SHOULD accept `(name = property)` name-based
destructuring patterns.

## REQ-8164

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs]

Corpus extraction MUST recognize `// MODULE:`, `// FILE:` and `//FILE:`
sections, assign each unit a distinct name and its own language, and
strip diagnostic markers from Kotlin source.

## REQ-8168

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/layers/cst/kotlin/it_newline_recovery.kt,
  tests/layers/cst/kotlin/it_missing_operand.kt,
  tests/layers/cst/java/it_missing_operand.java,
  tests/crates/vlie-parser-tests/tests/it/parser_recovery_budgets.rs]

Every new syntax error code MUST come with a useful recovery: an ERROR
node, a synchronization point (newline-aware for Kotlin), or a synthetic
insertion.

## REQ-8169

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/diagnostics/java/27-version-gates/RecordPattern.java,
  tests/diagnostics/java/27-version-gates/CompactSourceFile.java]

When the target Java version predates a syntax feature, the validator
MUST report the feature's use for record patterns (21), unnamed `_`
variables (22), and module imports, implicit classes with instance
`main`, and flexible constructor bodies (25). Below Java 10, `var` is an
ordinary type name and is not a version gate (REQ-5260).

## REQ-8170

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: judgement
- verifier: person

Every syntax-feature version gate MUST be documented, with its
stable-release threshold, in the target-language-versions and
version-gate specifications (`SPC-0180`, `SPC-0490`, `SPC-1480`,
`SPC-1780`).

## REQ-8171

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs]

When a `return` statement appears inside a Java switch expression, the
validator MUST report an error, as `javac` does with
`return.outside.switch.expression`.

## REQ-8172

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs]

The Java syntax stages MUST report an array creation with a missing
dimension, with both dimensions and an initializer, with type arguments,
and varargs combined with old-style array syntax.

## REQ-8173

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

The Kotlin syntax stages MUST report an `expect` declaration with a
body, a member before or among enum entries without `;`, a local
`interface` or `enum class`, a named anonymous function, an anonymous
function parameter with a default, and a setter parameter with a
default.

## REQ-8174

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When an identifier is glued to a Kotlin numeric literal, as in `123abc`,
the parser MUST report the error and recover with an ERROR node covering
the glued identifier run without an unrelated cascade.

## REQ-8175

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/version_gates.rs,
  tests/diagnostics/kotlin/27-version-gates/MultiDollarInterpolationBelowMinVersion_multi_dollar_interpolation_below_2_2.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_disabled_at_25_full_val.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_full_form_local_val.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_opt_in_below_25.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_short_and_positional_near_miss.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_stable_at_25.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_stable_at_25_source_at_24.kt,
  tests/diagnostics/kotlin/27-version-gates/NestedTypeAliasBelowMinVersion_nested_type_alias_without_opt_in.kt]

When the target Kotlin version predates a syntax feature, the validator
SHOULD report the feature's use for multi-dollar interpolation (2.2,
K27011), nested type aliases (2.3, K27009), and the 2.5 name-based
destructuring forms `(val x = y) = ...` and `val [x, y] = ...` (2.5,
K27018). The short form `val (x = y) = ...` has no stable version and is
outside the 2.5 obligation.

## REQ-8176

- class: functional
- status: approved
- revised: 2026-12-23
- verification: evaluation
- tests: [tests/crates/vlie-parser-tests/tests/it/parser_properties.rs,
  tests/crates/vlie-corpus-tests/tests/source_contracts_api.rs]

The Java and Kotlin parsers MUST NOT panic on any file of the OpenJDK or
Kotlin compiler corpora.

## REQ-9000

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-syntax-kind-tests/tests/reserved_ranges.rs,
  tests/crates/vlie-syntax-kind-tests/tests/taxonomy.rs,
  crates/syntax/vlie-parse-queries/src/queries.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/queries.rs]

The `SyntaxKind` values of one language MUST occupy a range that no
other language's `SyntaxKind` values use.

## REQ-9001

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [tests/crates/vlie-parser-tests/tests/it/main.rs]

The build MUST NOT depend on running the typed-CST codegen in CI.

## REQ-9002

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-declaration-tests/tests/it/warm_types.rs,
  tests/crates/vlie-parser-tests/tests/it/query_api/module_dispatch.rs,
  tests/layers/cst/java/ModuleInfoTwoDeclarations.java,
  tests/layers/cst/java/ModuleInfoPackageAndImport.java,
  tests/layers/cst/java/ModuleInfoWithoutModule.java,
  tests/layers/cst/java/it_module_package_recovery.java,
  tests/layers/cst/java/unit_module_descriptor_shape.java,
  tests/layers/cst/java/unit_module_dispatch_by_name.java,
  tests/layers/cst/java/unit_module_entry_point.java,
  tests/layers/cst/java/ModuleInfoEmpty.java,
  tests/layers/cst/java/ModuleInfoStrayTokens.java]

When the input file is `module-info.java`, the Java parser MUST parse it
with the module-declaration grammar entry point.

## REQ-9008

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- elaborates: SPC-0450
- imposed: the owner's instruction of 2026-12-07
- tests: [tests/crates/vlie-syntax-kind-tests/tests/taxonomy.rs]

Converting a raw `u16` syntax kind into a `SyntaxKind` MUST fail for any
value that does not match a defined `SyntaxKind` variant discriminant.

Because `rowan::SyntaxKind` is a public tuple struct, safe code can
supply any `u16`, and `SyntaxKind`'s hex-aligned discriminant ranges
contain unassigned gaps that a simple upper-bound check does not reject.
Constructing an enum value with no matching discriminant is immediate
undefined behavior.

## REQ-9010

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [tests/crates/vlie-parser-tests/tests/it/query_api/reparse.rs,
  tests/crates/vlie-ide-tests/tests/it/view_hover.rs,
  tests/crates/vlie-ide-tests/tests/it/core_structure.rs,
  tests/diagnostics/java/01-syntax/ExpectedRBrace_open_member_body_before_access_modifier_annotated_member.java,
  tests/diagnostics/java/01-syntax/ExpectedRBrace_open_member_body_before_access_modifier_public_member.java,
  tests/crates/vlie-declaration-tests/tests/it/item_tree_api/collector.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/CatchParameterWithIllegalModifier.java,
  tests/layers/cst/java/unit_open_body_ends_at_access_modifier_with_one_missing_brace_03.java,
  tests/layers/cst/java/unit_open_body_ends_at_access_modifier_with_one_missing_brace_02.java,
  tests/layers/cst/java/unit_open_body_ends_at_access_modifier_with_one_missing_brace_01.java,
  tests/layers/cst/java/unit_diet_open_body_ends_at_the_next_member_04.java,
  tests/layers/cst/java/unit_diet_open_body_ends_at_the_next_member_03.java,
  tests/layers/cst/java/unit_diet_open_body_ends_at_the_next_member_02.java,
  tests/layers/cst/java/unit_diet_open_body_ends_at_the_next_member_01.java,
  tests/layers/cst/java/unit_both_modes_report_the_brace_at_the_access_modifier_after_a_prefix_04.java,
  tests/layers/cst/java/unit_both_modes_report_the_brace_at_the_access_modifier_after_a_prefix_03.java,
  tests/layers/cst/java/unit_both_modes_report_the_brace_at_the_access_modifier_after_a_prefix_02.java,
  tests/layers/cst/java/unit_both_modes_report_the_brace_at_the_access_modifier_after_a_prefix_01.java,
  tests/layers/cst/java/unit_both_modes_keep_modifiers_in_closed_body_constructs.java,
  tests/layers/cst/java/unit_both_modes_keep_access_modifiers_in_anonymous_classes_in_arrays.java,
  tests/diagnostics/java/02-modifiers-and-declaration/ModifierNotAllowed_patterns.java]
- imposed: the owner's instruction of 2026-12-07 to fix every failure of
  the correctness pass

In full and diet Java parses, when a method, constructor, or initializer
body is left open by a missing `}`, the parser MUST recover at the next
access modifier outside nested statement or class blocks, balanced
parentheses, and the modifier prefix of an `instanceof` pattern. The
parser MUST report the missing closing brace at the access modifier and
parse each subsequent member in the enclosing class. Any contiguous
prefix of complete annotations or modifiers belongs to the recovered
member.

Without this recovery, an unclosed brace while editing absorbs every
following member into the method body, breaking outline, completion, and
navigation for the rest of the class.

## REQ-5627

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/crates/vlie-testsuite/tests/layers.rs,
  tests/diagnostics/kotlin/01-syntax/ScriptStatementsAreClean.kt,
  tests/diagnostics/kotlin/01-syntax/ScriptSyntaxErrors.kt,
  tests/layers/cst/kotlin/unit_a_script_recovers_after_an_unmatched_brace.kts,
  tests/layers/cst/kotlin/unit_a_script_holds_statements_beside_declarations.kts,
  tests/layers/cst/kotlin/ScriptStatements.kts]

The parser MUST accept statements and expressions beside declarations at
the top level of a Kotlin script, and the syntax analysis MUST apply
every Kotlin check to a script.

## REQ-9011

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- elaborates: [SPC-0430, REQ-8059, REQ-8095]
- imposed: the issue that retired offline syntax-tree comparison, which
  left operator grouping to focused parser tests
- tests: [tests/layers/cst/java/it_operator_grouping.java,
  tests/layers/cst/kotlin/it_operator_grouping.kt]

The Java and Kotlin expression parsers MUST nest operator chains by the
associativity the language grammar defines: left-associative binary
chains to the left, and Java ternary and assignment chains to the right.

A wrong grouping need not produce a diagnostic, as with `1 + 2 * 3`, so
diagnostic comparison is not sufficient; CST layer fixtures pin the
grouping, and the precedence levels themselves are governed by REQ-8059
and REQ-8095.
