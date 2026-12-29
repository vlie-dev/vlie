---
artifact: requirements
topic: parser
revised: 2026-12-23
---

# Parser requirements

## REQ-1185

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/queries.rs,
  crates/vlie-parser/tests/it/parser_recovery_budgets.rs,
  crates/vlie-parser/tests/it/parser_properties.rs]

For every input and in both `Full` and `Diet` mode, the text of the
parsed tree MUST equal the source text.

## REQ-1186

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/queries.rs,
  crates/vlie-parser/src/parser/mod.rs]

For any valid UTF-8 source string, the parsing pipeline MUST produce
tokens, a tree, and diagnostics without panicking.

## REQ-1187

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/queries.rs]

Lexing and parsing MUST terminate in finite time for every input.

## REQ-1188

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/queries.rs]

The same source, language, and parse mode MUST produce the same tokens,
tree, and diagnostics.

## REQ-1189

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-parser/src/queries.rs]

Every lexer, parser, and syntax-analysis diagnostic MUST carry a stable
`DiagnosticKind` code.

## REQ-1190

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-parser/src/queries.rs]

The syntax layers MUST NOT call semantic queries or infer types.

## REQ-1191

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/queries.rs,
  crates/vlie-parser/src/parser/mod.rs,
  tests/diagnostics/kotlin/01-syntax/DoWhileMissingRParen.kt,
  tests/diagnostics/kotlin/01-syntax/TypealiasMissingEquals.kt]

When an expected token is missing, the parser MUST NOT insert a
synthetic token into the CST; it reports a zero-width diagnostic at the
expected position.

## REQ-1680

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-parser/tests/it/main.rs]

The parser MUST NOT allocate tree nodes; it emits a flat event list that
`TreeSink` turns into the tree.

## REQ-1681

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

In `ParseMode::Diet`, the parser MUST replace each method and function
body with a `BLOCK_STUB` or `EXPRESSION_BODY_STUB` node while parsing
every declaration in full.

## REQ-1682

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/queries/module_dispatch_tests.rs]

`parse_java_module` MUST parse `module-info.java` in `Full` mode
regardless of the requested mode.

## REQ-1683

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-parser/tests/it/main.rs]

Every parser error emission MUST name a specific `DiagnosticKind`
variant rather than a string message.

## REQ-1684

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

Every parser `Marker` MUST be completed or abandoned before it is
dropped; debug builds panic on a dropped open marker.

## REQ-1685

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static

Each Kotlin parse function that calls `kt_expect` MUST set
`p.context_error_code` before the call and restore the enclosing context
code after it.

## REQ-1686

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/parser/kotlin/newlines.rs,
  tests/pipeline/kotlin/02-statements/nl_leading_and_and_continues.kt,
  tests/pipeline/kotlin/02-statements/nl_trailing_dot_continues.kt,
  tests/pipeline/kotlin/02-statements/nl_plus_breaks_statement.kt]

When a newline precedes the next Kotlin token outside `()`, `[]`, and
`<>` and that token is not a continuation operator, the Kotlin parser
MUST end the current expression.

## REQ-1687

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [crates/vlie-parser/src/parser/kotlin/newlines.rs,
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
- tests: [crates/vlie-testsuite/tests/layers.rs,
  crates/vlie-testsuite/tests/diagnostics.rs,
  tests/layers/cst/kotlin/NameBasedDestructuring.kt]

When `val (a, b)` is followed by an identifier on a new line or by `by`,
the Kotlin parser MUST produce a `KT_DESTRUCTURING_DECL` rather than a
parenthesized-receiver property.

## REQ-1690

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

Diet parse MUST NOT emit a stub for an abstract method or any other
bodyless function.

## REQ-1691

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

Diet parse MUST keep the full body of a Kotlin `inline fun`, because
call sites need it for inlining.

## REQ-1692

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

When `yield` names a local variable in a postfix or assignment form such
as `yield++`, `yield[0]`, or `yield = x`, the Java parser MUST produce
an expression statement rather than a yield statement.

## REQ-1693

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

On a text edit, incremental reparse MUST re-parse only the smallest
reparse-boundary node whose text range contains the whole edit range.

## REQ-1740

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/parser_recovery_budgets.rs]

The parser MUST NOT insert synthetic tokens into the tree during
recovery.

## REQ-1741

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/parser_recovery_budgets.rs]

When expected syntax is missing, the parser MUST emit an `Event::Error`
for it.

## REQ-1742

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/pipeline/kotlin/01-expressions/expr_keyword_as_dot_member.kt,
  crates/vlie-parser/src/parser/mod.rs,
  crates/vlie-parser/tests/it/parser_recovery_budgets.rs]

When recovery skips tokens, the parser MUST wrap every skipped token in
an `ERROR` node.

## REQ-1743

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/parser/mod.rs,
  crates/vlie-parser/tests/it/parser_recovery_budgets.rs]

One recovery skip MUST skip at most 50 tokens (`MAX_RECOVERY_TOKENS`)
before it stops, so recovery never swallows the rest of a file.

## REQ-1744

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/parser/mod.rs]

When the parser calls `current()` 256 times without consuming a token,
`current()` MUST return `EOF`, so a stuck parse terminates without
panicking.

## REQ-1745

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/parser_recovery_budgets.rs]

After the parser has emitted 100 errors in one file, the parser MUST
suppress every further error in the same file.

## REQ-1746

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/parser/mod.rs]

The parser MUST emit at most one error at a given byte offset, keeping
the first.

## REQ-1755

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/parser_recovery_budgets.rs]

When an expression operand is missing, the parser MUST stop the Pratt
loop and report exactly one error for the missing operand.

## REQ-1830

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/queries.rs]

Two independent parses of the same source text MUST produce equal
`ParseResult` values, so Salsa can backdate and skip recomputation.

## REQ-1831

- class: non-functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [crates/vlie-service/src/declarations.rs,
  crates/vlie-resolve/src/subtype_edges.rs, crates/vlie-lsp/src/idle.rs,
  crates/vlie-parser/src/parser/kotlin/stubs.rs]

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
- tests: [crates/vlie-parser/src/queries.rs]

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
- tests: [crates/vlie-parser/src/queries.rs]

`syntax_diagnostics` MUST return the lexer, parser, and syntax-check
diagnostics of a file sorted by `(range.start(), code)`.

## REQ-1837

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [ crates/vlie-parser/src/queries.rs,
  crates/vlie-lsp/tests/it/session.rs,
  crates/vlie-service/src/diagnostics.rs, ]

`syntax_diagnostics` MUST run only for open or explicitly requested
files, never for every file during background indexing.

## REQ-1838

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [ crates/vlie-parser/src/queries.rs,
  crates/vlie-lsp/tests/it/session.rs,
  crates/vlie-service/src/diagnostics.rs, ]

`syntax_check_diagnostics` MUST run only for open or explicitly
requested files.

## REQ-1839

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

`syntax_diagnostics` MUST take its parser diagnostics from the parse
errors of `full_cst`, so syntax errors inside the method bodies of an
open file appear in it.

## REQ-6215

- class: functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [crates/vlie-parser/src/queries.rs,
  crates/vlie-parser/src/queries/token_cache_tests.rs,
  crates/vlie-lsp/src/document/tests.rs,
  crates/vlie-testsuite/tests/counts.rs,
  crates/vlie-parser/src/token_cache/tests.rs,
  crates/vlie-parser/tests/it/token_cache.rs]

The Java and Kotlin parsing pipelines MUST wire the incremental token
cache into reparse paths without re-lexing unchanged ranges, avoid
redundant re-lex passes for lexer diagnostics, and run CST validation
strictly on syntax-only checks without ad-hoc semantic scope resolution.

## REQ-7600

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/parser/mod.rs]

When a Kotlin grammar rule fails a token expectation without setting a
context error code, the parser MUST emit a catch-all diagnostic in
release builds. Debug builds MUST assert that the context is set.

## REQ-7601

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/fault_recovery.rs,
  crates/vlie-parser/tests/it/parser_properties.rs,
  crates/vlie-parser/tests/it/parser_recovery_budgets.rs,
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
  tests/diagnostics/kotlin/01-syntax/ExpectedType_missing_type.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_missing_type_negative.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedWhileKeyword_missing_condition.kt,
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
  tests/diagnostics/kotlin/06-resolution/SyntaxErrorInTypePosition.kt]

When an expression or type is expected but none parses, the parser
SHOULD emit a context diagnostic or resynchronize, instead of dropping
the failure silently.

## REQ-7602

- class: non-functional
- status: approved
- revised: 2026-12-28
- verification: behavioural
- tests: [crates/vlie-parser/src/token_cache/tests.rs,
  crates/vlie-parser/tests/it/token_cache.rs]

Incremental relexing of a language other than Java or Kotlin MUST return
empty or `ERROR` output instead of aborting the process.

## REQ-8052

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs,
  crates/vlie-parser/src/parser/java/types.rs,
  crates/vlie-parser/tests/it/type_argument_continuations.rs]

The Java parser MUST split `>>` and `>>>` into closing `>` tokens in a
generic context, including triple-nested generics such as `A<B<C<D>>>`,
and keep them as shift operators in a shift context.

## REQ-8053

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-parser/tests/it/main.rs]

Every Java and Kotlin composite `SyntaxKind` variant MUST carry a doc
comment.

## REQ-8054

- class: functional
- status: approved
- revised: 2026-12-23
- verification: static
- tests: [crates/vlie-parser/tests/it/main.rs,
  crates/vlie-common/src/syntax_kind/tests.rs]

Java composite node kinds MUST lie in the range 0x1000 to 0x1FFF and
Kotlin composite node kinds, prefixed `KT_`, in the range 0x2000 to
0x2FFF, so a range test identifies the language of a node.

## REQ-8055

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

Running the typed-CST code generator twice on the same `java.ungram` and
`kotlin.ungram` MUST produce identical output.

## REQ-8056

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

Every generated typed CST node for Java and Kotlin MUST cast from a
`SyntaxNode` of its kind and expose its grammar fields as typed
accessors, such as `ClassDecl::name()` returning `Option<Name>`.

## REQ-8057

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Java parser MUST parse primitive types, array types, class types,
type parameters, and the wildcards `?`, `? extends T`, and `? super T`.

## REQ-8058

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Java parser MUST accept `var`, lexed as an identifier, in the
position of a local variable type.

## REQ-8059

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs,
  crates/vlie-parser/tests/it/operator_precedence.rs,
  crates/vlie-parser/tests/it/type_argument_continuations.rs]

The Java parser MUST build expression trees that respect all 15 Java
operator precedence levels.

## REQ-8060

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Java parser MUST distinguish a cast, a parenthesized expression, and
a lambda expression in every case.

## REQ-8061

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Java parser MUST parse lambda expressions in both the parameter-list
form and the single-identifier form.

## REQ-8062

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Java parser MUST parse switch expressions in both the arrow form and
the colon form.

## REQ-8063

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs,
  crates/vlie-parser/tests/it/type_argument_continuations.rs,
  tests/layers/cst/java/TypeArgumentContinuations.java]

The Java parser MUST parse method references, including those with
explicit type arguments such as `Type::<T>method`.

## REQ-8064

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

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
- tests: [crates/vlie-parser/tests/it/main.rs]

The Java parser MUST recognize `sealed`, `non-sealed`, `record`, and
`permits` as keywords only in their contextual positions and as
identifiers elsewhere.

## REQ-8066

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Java parser MUST attach an annotation on a declaration to that
declaration's node.

## REQ-8067

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/parser_recovery_budgets.rs]

When a Java declaration is missing its `{` or `}`, the parser MUST
preserve the structure of the surrounding declarations.

## REQ-8068

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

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
- tests: [crates/vlie-parser/tests/it/main.rs]

The Java parser MUST parse `Foo<Bar> x` as a local variable declaration
and `Foo < Bar` as a comparison expression.

## REQ-8070

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Java parser MUST treat `yield` as a keyword only inside a switch
body and as an identifier elsewhere.

## REQ-8071

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/parser_recovery_budgets.rs]

When a Java statement fails to parse, the parser MUST skip to a
statement recovery set without destroying the structure around the
statement.

## REQ-8072

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Java parser MUST parse type patterns, record patterns (including
nested record patterns), and unnamed patterns in both `instanceof` tests
and switch case labels.

## REQ-8073

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Java parser MUST parse guarded case patterns, treating `when` as a
contextual keyword.

## REQ-8075

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs,
  crates/vlie-parser/src/queries/module_dispatch_tests.rs,
  tests/layers/cst/java/ModuleInfo.java,
  tests/layers/cst/java/ModuleInfoContextualWords.java]

The Java module grammar MUST parse the `requires` (with `static` and
`transitive`), `exports... to`, `opens`, `uses`, and `provides... with`
directives.

## REQ-8076

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [crates/vlie-parser/tests/it/main.rs]

The Java and Kotlin parsers SHOULD reach a cold throughput of at least
200 MB/s, a hot throughput of at least 400 MB/s, and parse a 50 KB file
in under 0.5 ms.

## REQ-8077

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [crates/vlie-parser/tests/it/main.rs]

When a parser pull request regresses a parser benchmark by more than 5%
against the saved baseline, CI MUST block the pull request.

## REQ-8078

- class: functional
- status: approved
- revised: 2026-12-23
- verification: evaluation
- tests: [crates/vlie-corpus/tests/cli.rs,
  crates/vlie-corpus/src/corpus/check/javac.rs]

The Java parser MUST report no parse error on any file of the OpenJDK
corpus that `javac` accepts in parse-only mode.

## REQ-8079

- class: functional
- status: approved
- revised: 2026-12-19
- verification: evaluation
- tests: [crates/vlie-corpus/src/main.rs]

The lossless invariant MUST hold for every file of the OpenJDK and
Kotlin compiler corpora.

## REQ-8080

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-corpus/src/corpus/check/javac.rs,
  crates/vlie-corpus/src/corpus/check/mod.rs,
  crates/vlie-corpus/src/corpus/dump.rs]

The Java parser conformance check MUST report false positives, false
negatives, and error-position mismatches greater than 50 bytes against
the `javac` parse-only manifest.

## REQ-8081

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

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
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/parser_recovery_budgets.rs,
  tests/diagnostics/java/01-syntax/UnexpectedInModule_after_the_module.java,
  tests/diagnostics/java/01-syntax/ExtraneousSemicolon_before_module.java,
  tests/diagnostics/java/01-syntax/PrematureEOF_open_at_eof.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_malformed_open_module_header.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_malformed_open_module_header_semicolon.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_before_semicolon.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_incomplete_name.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_name_before_semicolon.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_name_trailing_dot.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_without_module.java,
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
- tests: [crates/vlie-parser/src/parser/kotlin/newlines.rs,
  tests/pipeline/kotlin/02-statements/nl_paren_disables_newline_significance.kt,
  tests/pipeline/kotlin/02-statements/nl_bracket_disables_newline_significance.kt]

Inside parentheses and brackets, the Kotlin parser MUST NOT treat a
newline as a statement terminator.

## REQ-8092

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse user types, nullable types, function types
(including those with a receiver such as `A.(B) -> C`), parenthesized
types, and definitely-non-null types such as `T & Any`.

## REQ-8093

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse `in` and `out` variance annotations and `*`
star projections in type arguments.

## REQ-8094

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse `where T: A, T: B` type constraint lists.

## REQ-8095

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs,
  crates/vlie-parser/tests/it/operator_precedence.rs]

The Kotlin parser MUST build expression trees that respect all 14 Kotlin
operator precedence levels.

## REQ-8097

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/parser/kotlin/newlines.rs,
  tests/pipeline/kotlin/02-statements/nl_dot_after_newline_continues.kt,
  tests/pipeline/kotlin/02-statements/nl_safe_dot_after_newline_continues.kt]

The Kotlin parser MUST chain the navigation suffixes `.` and `?.` across
newlines, and not `::`, which kotlinc 2.4.20 parses after a newline as a
new callable reference.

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
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse the operators `as`, `as?`, `is`, `!is`,
`in`, and `!in` with a type operand where the operator takes a type and
an expression operand where it takes an expression.

## REQ-8101

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse `!!` as a postfix operator and never as a
`!` prefix of the next expression.

## REQ-8102

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs,
  tests/layers/cst/kotlin/ConstructedFragments.kt,
  tests/diagnostics/kotlin/01-syntax/ConstructedBranchBoundaries.kt,
  tests/layers/cst/kotlin/ConstructedBranchBoundaries.kt]

The Kotlin parser MUST parse `when` with and without a subject, with
guard clauses, and with every entry form.

## REQ-8103

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse `if` and `else` as an expression in value
position, with the `else` branch optional.

## REQ-8104

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse `try`, `catch`, and `finally` as an
expression, treating `catch` and `finally` as soft keywords.

## REQ-8105

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse object literals and anonymous class bodies,
lambdas with and without a parameter list, and the jump expressions
`return`, `break`, `continue`, and `throw`.

## REQ-8106

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse labeled expressions and the qualified forms
`this@label` and `super@label`.

## REQ-8107

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse classes, interfaces, objects, companion
objects, data classes, and enum classes with their member lists.

## REQ-8108

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs,
  tests/layers/cst/kotlin/NullableExtensionReceiver.kt,
  tests/diagnostics/kotlin/01-syntax/NullableExtensionReceiver.kt,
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
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse type aliases, secondary constructors, and
`init` blocks.

## REQ-8110

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs,
  crates/vlie-parser/src/parser/kotlin/mod.rs,
  tests/diagnostics/kotlin/01-syntax/BracketAnnotatedExpressions.kt]

The Kotlin parser MUST parse the full Kotlin modifier and annotation
set, including annotation use-site targets and bracketed annotation
lists, on declarations and on expressions.

## REQ-8111

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse a primary constructor parameter list whose
parameters declare properties with `val` or `var`.

## REQ-8112

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse `for`, `while`, and `do-while` loops,
including destructuring patterns in the `for` variable.

## REQ-8113

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse assignment and compound assignment
statements such as `+=` and `-=`.

## REQ-8114

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST parse positional destructuring declarations such
as `val (a, b) = pair`.

## REQ-8115

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

The Kotlin parser MUST assemble simple `$name` and complex `${expr}`
interpolation, including nested templates and multi-line templates, into
string template expression nodes.

## REQ-8116

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-parser/src/parser/kotlin/newlines.rs]

Inside a `${ }` interpolation, the Kotlin parser MUST treat a newline as
the code around the string does: as significant outside parentheses and
brackets, and as whitespace inside them.

## REQ-8117

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs,
  tests/diagnostics/kotlin/01-syntax/SoftKeywordParameterNamesAreClean.kt,
  tests/diagnostics/kotlin/01-syntax/VarargParameterNamedAsSoftKeywordIsClean.kt]

The Kotlin parser MUST parse soft keywords such as `data`, `sealed`, and
`by` as identifiers in non-modifier positions.

## REQ-8118

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs,
  crates/vlie-parser/tests/it/corpus_regressions.rs,
  tests/layers/cst/kotlin/GetAfterLocalProperty.kt,
  tests/diagnostics/kotlin/01-syntax/GetAfterLocalPropertyNestedClass.kt]

The Kotlin parser MUST parse `get` and `set` as property accessors after
a top-level or member property declaration and as ordinary identifiers
elsewhere, including local statement bodies.

## REQ-8120

- class: non-functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-corpus/src/corpus/mod.rs,
  crates/vlie-corpus/src/corpus/download.rs]

The source corpus download MUST pin the Kotlin compiler test data to an
immutable release tag or commit, so a repeated download leaves it
unchanged. A download at a new ref MUST leave the cache of that source
holding exactly the files of the new ref.

## REQ-8122

- class: functional
- status: approved
- revised: 2026-12-23
- verification: evaluation
- tests: [crates/vlie-parser/tests/it/corpus_regressions.rs,
  crates/vlie-corpus/src/corpus/check/unit.rs]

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
- revised: 2026-12-19
- verification: behavioural
- tests:
  [crates/vlie-parser/tests/it/java_lexer_error_recovery_diagnostics.rs]

Backtracking over a Kotlin soft keyword MUST NOT produce a recovery
diagnostic.

## REQ-8125

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/parser_recovery_budgets.rs,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UnclosedListKeepsNextBody.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/SyntaxErrorInCatchHeader.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UnclosedArgumentListKeepsNextDeclaration.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/SyntaxErrorInCatchHeaderKeepsNextDeclaration.kt]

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
- revised: 2026-12-19
- verification: evaluation
- tests: [crates/vlie-parser/tests/it/main.rs]

Backtracking SHOULD account for less than 5% of Kotlin parse time.

## REQ-8128

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-parser/src/parser/java/mod.rs,
  crates/vlie-parser/src/parser/kotlin/mod.rs]

In diet parse mode, the parser MUST replace each skipped body with a
block or expression-body stub node found by a brace-balanced skip.

## REQ-8129

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-parser/src/parser/java/mod.rs,
  crates/vlie-def/src/collector/mod.rs]

In Java diet parse mode, the parser MUST skip method, constructor, and
initializer bodies while keeping annotation arguments and static final
field initializers.

## REQ-8130

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-parser/src/parser/kotlin/mod.rs,
  crates/vlie-def/src/collector/mod.rs, crates/vlie-def/src/queries.rs]

In Kotlin diet parse mode, the parser MUST keep the bodies of inline
functions and the initializers of `const val` properties while skipping
other function bodies and property initializers.

## REQ-8131

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests: [crates/vlie-parser/src/parser/kotlin/mod.rs,
  crates/vlie-def/src/decl_queries.rs,
  tests/layers/items/kotlin/AnnotatedAccessor.kt,
  crates/vlie-def/src/collector/mod.rs,
  crates/vlie-parser/src/parser/java/mod.rs,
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
- tests: [crates/vlie-bench/src/bench/parse.rs]

A diet parse SHOULD be measurably faster than a full parse on real
files.

## REQ-8133

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/layers.rs]

The ItemTree collector MUST extract every class, interface, enum,
record, annotation type, function, property, and type alias from a
diet-parsed Java or Kotlin file.

## REQ-8134

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/layers.rs]

The ItemTree collector MUST attach each declaration's modifiers, type
parameters, and annotations to that declaration.

## REQ-8135

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/layers.rs]

The ItemTree collector MUST extract the package declaration and every
import statement of a file.

## REQ-8136

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/layers.rs,
  tests/layers/items/java/ModuleInfo.java]

The ItemTree collector MUST extract the `requires` and `exports`
directives of a `module-info.java` file.

## REQ-8137

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

HIR body lowering MUST register the methods of Java anonymous classes
and Kotlin object literals.

## REQ-8138

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-hir/tests/it/main.rs]

HIR body lowering MUST register local classes and local functions
declared in a body.

## REQ-8139

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-hir/src/tests.rs,
  crates/vlie-hir/tests/it/main.rs]

HIR body lowering MUST record a source map from each HIR node to its CST
node and from each lowered CST node back to its HIR node.

## REQ-8140

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

When a Kotlin file has the `.kts` extension, the parser MUST accept
statements, declarations, and expressions at file scope under a
script-file root node.

## REQ-8141

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/main.rs]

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

The CST validator MUST report duplicate, conflicting, and misplaced Java
modifiers, `break`, `continue`, `yield`, and `return` outside their
permitted enclosing construct, and integer and floating-point literals
out of range.

## REQ-8149

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural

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
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-parser/src/queries.rs]

When `lexer_diagnostics`, the `full_cst` parse errors, and
`syntax_check_diagnostics` return unchanged values, the Salsa cache MUST
reuse the previous `syntax_diagnostics` result.

## REQ-8154

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/diagnostics.rs]

Every CST validator check MUST receive the file's target language
version, resolved per file through the project model.

## REQ-8157

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/layers.rs,
  crates/vlie-testsuite/tests/diagnostics.rs,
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
- tests: [crates/vlie-corpus/src/corpus/check/mod.rs,
  crates/vlie-testsuite/tests/layers.rs,
  crates/vlie-testsuite/tests/diagnostics.rs,
  tests/pipeline/kotlin/03-declarations/decl_full_form_destructuring_declarations.kt,
  tests/layers/cst/kotlin/NameBasedDestructuring.kt]

The Kotlin parser SHOULD accept the parenthesized
`(val first, val second) = expr` destructuring form.

## REQ-8159

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-testsuite/tests/layers.rs,
  crates/vlie-testsuite/tests/diagnostics.rs,
  tests/pipeline/kotlin/03-declarations/decl_name_based_destructuring_components.kt,
  tests/pipeline/kotlin/02-statements/DestructuringForms.kt]

The Kotlin parser SHOULD accept `(name = property)` name-based
destructuring patterns.

## REQ-8164

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [crates/vlie-corpus/src/corpus/check_common.rs]

Corpus extraction MUST recognize `// MODULE:`, `// FILE:` and `//FILE:`
sections, assign each unit a distinct name and its own language, and
strip diagnostic markers from Kotlin source.

## REQ-8168

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/tests/it/parser_recovery_budgets.rs]

Every new syntax error code MUST come with a useful recovery: an ERROR
node, a synchronization point (newline-aware for Kotlin), or a synthetic
insertion.

## REQ-8169

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [crates/vlie-parser/src/analysis/java/version_gates.rs,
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

When a `return` statement appears inside a Java switch expression, the
validator MUST report an error, as `javac` does with
`return.outside.switch.expression`.

## REQ-8172

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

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
- tests: [crates/vlie-parser/src/analysis/kotlin/version_gates.rs,
  tests/diagnostics/kotlin/27-version-gates/MultiDollarInterpolationBelowMinVersion_multi_dollar_interpolation_below_2_2.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_disabled_at_25_full_val.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_full_form_local_val.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_opt_in_below_25.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_short_and_positional_near_miss.kt,
  tests/diagnostics/kotlin/27-version-gates/NameBasedDestructuringBelowMinVersion_stable_at_25.kt,
  tests/diagnostics/kotlin/27-version-gates/NestedTypeAliasBelowMinVersion_nested_type_alias_without_opt_in.kt,
  tests/diagnostics/kotlin/27-version-gates/TrailingCommaBelowStable.kt]

When the target Kotlin version predates a syntax feature, the validator
SHOULD report the feature's use for trailing commas (1.4, K27010),
multi-dollar interpolation (2.2, K27011), nested type aliases (2.3,
K27009), and the 2.5 name-based destructuring forms `(val x = y) = ...`
and `val [x, y] = ...` (2.5, K27018). The short form `val (x = y) = ...`
has no stable version and is outside the 2.5 obligation.

## REQ-8176

- class: functional
- status: approved
- revised: 2026-12-23
- verification: evaluation
- tests: [crates/vlie-parser/tests/it/parser_properties.rs,
  crates/vlie-corpus/src/corpus/check/mod.rs]

The Java and Kotlin parsers MUST NOT panic on any file of the OpenJDK or
Kotlin compiler corpora.

## REQ-9000

- class: functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-parser/src/queries.rs]

The `SyntaxKind` values of one language MUST occupy a range that no
other language's `SyntaxKind` values use.

## REQ-9001

- class: non-functional
- status: approved
- revised: 2026-12-19
- verification: static
- tests: [crates/vlie-parser/tests/it/main.rs]

The build MUST NOT depend on running the typed-CST codegen in CI.

## REQ-9002

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [crates/vlie-parser/src/queries/module_dispatch_tests.rs,
  tests/layers/cst/java/ModuleInfoTwoDeclarations.java,
  tests/layers/cst/java/ModuleInfoPackageAndImport.java,
  tests/layers/cst/java/ModuleInfoWithoutModule.java,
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
- tests: [crates/vlie-parser/tests/it/main.rs]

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
- tests: [crates/vlie-parser/src/parser/java/mod.rs,
  crates/vlie-parser/src/parser/reparse.rs,
  crates/vlie-service/src/structure.rs,
  tests/diagnostics/java/01-syntax/ExpectedRBrace_open_body_before_public.java,
  tests/diagnostics/java/01-syntax/ExpectedRBrace_open_body_before_annotated_member.java,
  crates/vlie-def/src/collector/mod.rs,
  crates/vlie-service/src/hover.rs,
  tests/diagnostics/java/02-modifiers-and-declaration/CatchParameterWithIllegalModifier.java,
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
- tests: [crates/vlie-testsuite/tests/diagnostics.rs,
  crates/vlie-testsuite/tests/layers.rs,
  crates/vlie-parser/src/parser/kotlin/mod.rs,
  tests/diagnostics/kotlin/01-syntax/ScriptStatementsAreClean.kt,
  tests/diagnostics/kotlin/01-syntax/ScriptSyntaxErrors.kt,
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
- tests: [crates/vlie-parser/tests/it/operator_precedence.rs]

The Java and Kotlin expression parsers MUST nest operator chains by the
associativity the language grammar defines: left-associative binary
chains to the left, and Java ternary and assignment chains to the right.

A wrong grouping need not produce a diagnostic, as with `1 + 2 * 3`, so
diagnostic comparison is not sufficient; focused parser tests pin the
grouping, and the precedence levels themselves are governed by REQ-8059
and REQ-8095.
