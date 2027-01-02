---
id: SPC-0430
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-1680,
    REQ-1681,
    REQ-1682,
    REQ-1683,
    REQ-1684,
    REQ-1685,
    REQ-1686,
    REQ-1687,
    REQ-1688,
    REQ-1690,
    REQ-1691,
    REQ-1692,
    REQ-1693,
    REQ-8052,
    REQ-8057,
    REQ-8058,
    REQ-8059,
    REQ-8060,
    REQ-8061,
    REQ-8062,
    REQ-8063,
    REQ-8064,
    REQ-8065,
    REQ-8066,
    REQ-8068,
    REQ-8069,
    REQ-8070,
    REQ-8072,
    REQ-8073,
    REQ-8075,
    REQ-8076,
    REQ-8077,
    REQ-8081,
    REQ-8082,
    REQ-8083,
    REQ-8090,
    REQ-8092,
    REQ-8093,
    REQ-8094,
    REQ-8095,
    REQ-8097,
    REQ-8098,
    REQ-8099,
    REQ-8100,
    REQ-8101,
    REQ-8102,
    REQ-8103,
    REQ-8104,
    REQ-8105,
    REQ-8106,
    REQ-8107,
    REQ-8108,
    REQ-8109,
    REQ-8110,
    REQ-8111,
    REQ-8112,
    REQ-8113,
    REQ-8114,
    REQ-8115,
    REQ-8116,
    REQ-8117,
    REQ-8118,
    REQ-8127,
    REQ-8140,
    REQ-8141,
    REQ-8157,
    REQ-8158,
    REQ-8159,
    REQ-9002,
    REQ-9011,
  ]
---

# The event-based Java and Kotlin parser

## Status

| Aspect         | Current state                                                                                                                                                                                                                                                |
| -------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Implementation | Java 27 and Kotlin 2.5 grammars, diet mode, and body-level incremental reparse are implemented; `Language::KotlinScript` routes to `parse_kotlin_script` under `KT_SOURCE_FILE`, and `queries::parse_text` routes `Language::Java` files to `parse_java_at`  |
| Owning crate   | `vlie-parse-queries` (`crates/syntax/vlie-parse-queries/src/parser/`)                                                                                                                                                                                        |
| Related specs  | `SPC-0400` (parsing pipeline), `SPC-0410` (lexer), `SPC-0440` (error recovery), `SPC-0450` (TreeSink and CST), `SPC-0460` (CST validator), `SPC-0470` (parse queries), `SPC-0170` (subtree reparse), `SPC-0180` (language versions), `SPC-0830` (benchmarks) |

## Scope

The parser converts the filtered stream of meaningful tokens into a flat
sequence of parser events without allocating tree nodes (`REQ-1680`). It
owns the Java 27 grammar (through JEP 511 `import module`), the Kotlin
2.5 grammar (`KotlinVersion::LATEST`, `SPC-0180`), typed parser
diagnostics, diet mode, and body-level incremental reparsing. Error
recovery budgets belong to `SPC-0440`, event-to-CST construction belongs
to `SPC-0450`, and Salsa parse queries belong to `SPC-0470`.

Both the Java and Kotlin parsers are hand-written recursive-descent
parsers with Pratt expression parsing sharing one `Parser` core
(`crates/syntax/vlie-syntax/src/parser/core.rs` and the modules in
`core/`). Expression, statement, annotation, type, Java pattern, and
declaration parsing run on one unified explicit heap-backed task stack
per language (`java/driver/` and `kotlin/driver/`) that holds one
`DepthGuard` per nesting level, so deeply nested inputs parse up to
`MAX_DEPTH` on a default-size 2 MiB thread stack without overflowing
(`REQ-9889`). A top-level Kotlin function's body starts a fresh nesting
budget; each function nested in a body or an expression takes a level of
that budget. Parameters, receivers, clauses and headers are plain
functions that start a driver of their own for the types and expressions
in them, so each entry into a driver from native code takes a level of
the smaller native budget, `depth::enter_native`
(`MAX_NATIVE_DEPTH = 256`). A chain such as `a.b.c` or `a + b + c` nests
to the left without any nesting in the parser, so `TreeSink` opens at
most `MAX_TREE_HEIGHT = 12_000` nodes inside each other, which keeps the
tree droppable on the same stack. Hand-written parsing with Pratt
expressions is chosen over parser generators (`lalrpop`) or Tree-sitter
because IDE-grade error recovery, contextual and soft keywords, and
Kotlin newline sensitivity require direct control over grammar recovery
and lookahead. The higher maintenance cost is mitigated by shared event,
marker, and token-set infrastructure and reference-compiler corpus
conformance tests.

Deterministic CI work-count gating lives in
`tests/crates/vlie-testsuite/tests/counts.rs`, and local parser
throughput and keystroke measurements run via `cargo xtask bench parse`,
`cargo xtask bench keystroke`, and `cargo xtask bench compare`
(`SPC-0830`, targeting 100 MB/s parser throughput). Nightly CI also
checks the minimum keystroke reparse time against the 5 ms budget for
both tree modes and languages.

## Boundary

Public entry points in `crates/syntax/vlie-syntax/src/parser/mod.rs`:

| Function                                                                                                          | Purpose                                                                                                                       |
| ----------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| `parse_java(source, mode) -> Parse<ast::java::SourceFile>`                                                        | Parse a Java source file                                                                                                      |
| `parse_java_at(path, source, mode) -> Parse<ast::java::SourceFile>`                                               | Parse a Java file by its logical path: `module-info.java` takes `parse_java_module`, any other name `parse_java` (`REQ-9002`) |
| `parse_java_module(source) -> Parse<ast::java::SourceFile>`                                                       | Parse `module-info.java`, always in `ParseMode::Full` (`REQ-1682`)                                                            |
| `is_java_module_info_path(path) -> bool`                                                                          | Whether the last `/`-separated segment of `path` is exactly `module-info.java`                                                |
| `parse_kotlin(source, mode) -> Parse<ast::kotlin::KtSourceFile>`                                                  | Parse a Kotlin source file                                                                                                    |
| `parse_kotlin_script(source, mode) -> Parse<ast::kotlin::KtSourceFile>`                                           | Parse a Kotlin script (`.kts`), with top-level statements and expressions beside declarations                                 |
| `parse_java_type`; in tests `parse_java_expr`, `parse_java_type_params`, `parse_kotlin_expr`, `parse_kotlin_type` | Fragment entry points, returning `Parse<ast::java::SourceFile>` or `Parse<ast::kotlin::KtSourceFile>`                         |

In `queries::parse_text`
(`crates/syntax/vlie-parse-queries/src/queries.rs`),
`Language::KotlinScript` routes to `parse_kotlin_script` (producing
`KT_SOURCE_FILE` with statements beside declarations) and
`Language::Java` routes to `parse_java_at` with the file's `path`, so a
`module-info.java` takes the module entry point in `diet_cst` and
`full_cst` alike. Every caller that holds a Java file's path passes it
on too: `vlie-source-conformance-corpus`, `vlie-gold`, the edit
transaction's syntax guard, `vlie fmt` (`format_source_at`), the agent
output's re-parse, and `declaration_hash_of_text`. Text that is no
file's, such as a library document, a completion probe or a range-format
probe, is read as an ordinary compilation unit.

`ParseMode` controls body expansion:

| `ParseMode` | Behavior                                                                                                                 |
| ----------- | ------------------------------------------------------------------------------------------------------------------------ |
| `Full`      | Every body is expanded into CST nodes (default)                                                                          |
| `Diet`      | Method and function bodies become `BLOCK_STUB` or `EXPRESSION_BODY_STUB`; structural declarations stay full (`REQ-1681`) |

`expand_kotlin_declaration_stub` provides a transient fragment parse for
the declaration hash and the declaration links (`SPC-0270`). It accepts
a lossless Kotlin `EXPRESSION_BODY_STUB` or accessor `BLOCK_STUB`
containing a function, class, object, or interface keyword, and parses
the fragment using the full expression or block grammar. The original
diet tree and its diagnostics stay intact.

`Parse<T: AstNode>` holds a `rowan::GreenNode` and `Arc<[Diagnostic]>`
and exposes `tree -> T`, `green -> &GreenNode`,
`errors -> &[Diagnostic]`, and `ok -> bool`. `VlieLang` implements
`rowan::Language` over `SyntaxKind`, defining `SyntaxNode`,
`SyntaxToken`, and `AstNode`; the typed root nodes are the generated
`ast::java::SourceFile` (`SOURCE_FILE`) and `ast::kotlin::KtSourceFile`
(`KT_SOURCE_FILE`) (`SPC-0460`).

## Behaviour

### Token source

`TokenSource<'t>`
(`crates/syntax/vlie-syntax/src/parser/token_source.rs`) holds the
cumulative byte start offset of each raw token (with no end sentinel),
computed from the raw lexer tokens or borrowed from a finished lex
(`SPC-0470`), while `raw_offset` derives the end offset past the last
token from the final token's start and length. It makes one pass over
the tokens to record the raw indices of non-trivia tokens
(`!tok.kind.is_trivia`). Trivia comprises `WHITESPACE`, `NEWLINE`,
`LINE_COMMENT`, `BLOCK_COMMENT`, and `DOC_COMMENT`. `SHEBANG` and `BOM`
are meaningful tokens, which the source-file grammars consume. Raw
tokens remain accessible for trivia attachment by `TreeSink`. The full
meaningful length (`len`) is internal to the shared parser module. The
visible end (`end`) can be temporarily shortened for recovery.
Unclosed-group lookahead falls back to the full length.

| Method                                                   | Result                                                                 |
| -------------------------------------------------------- | ---------------------------------------------------------------------- |
| `kind_at(pos)`                                           | Kind of meaningful token `pos`, or `EOF` past the end                  |
| `text_at(pos)`                                           | Source slice of meaningful token `pos`                                 |
| `range_at(pos)`                                          | `Option<(u32, u32)>` byte span of meaningful token `pos`               |
| `len`                                                    | Count of meaningful tokens                                             |
| `raw_index(pos)`                                         | Raw token index of meaningful token `pos`                              |
| `adjacent(pos)`                                          | `true` if no trivia lies between meaningful tokens `pos` and `pos + 1` |
| `has_newline_before(pos)`                                | `true` if a line ends between them: `NEWLINE` or an unclosed string    |
| `raw_len`, `raw_kind(i)`, `raw_text(i)`, `raw_offset(i)` | Raw token stream accessors                                             |

### Parser core

`Parser<'t>` (`crates/syntax/vlie-syntax/src/parser/core.rs`) holds the
state below and the cursor operations. The modules in `core/` add the
rest: `errors.rs` the emitters and duplicate suppression, `recovery.rs`
the skips and the depth budgets, `diet.rs` the elided bodies,
`kotlin_state.rs` newline and body context, `groups.rs` the bracket
lookahead, and `speculation.rs` the answers of speculative parses.

- Cursor and output: `source: TokenSource<'t>`, `pos`,
  `events: Vec<Event>`, `fuel: Cell<u32>` (default 256),
  `pending_split: Option<SyntaxKind>`, `mode: ParseMode`
- Language/nesting context: `newline_depth` (Kotlin; `0` means newlines
  are significant), `no_inferred_lambda` (Java `when` guards),
  `no_trailing_lambda` (Kotlin delegation, where a `{` after `by expr`
  starts the class body; off inside the expression's brackets, so
  `by (Sizer { 1 }) { }` keeps its lambda), `class_body_depth`,
  `in_local_body` (the innermost declaration context is a local
  statement body), `method_body_required`, `method_bodies` (Java),
  `implicit_no_body_depth`, `member_bodies` (Kotlin; whether the members
  of the enclosing body need, may leave out, or can't have a body),
  `group_ends` (where each bracketed group measured by a lookahead
  ends), and `scans` (memoized Java lookahead). `enter_body_context`
  parses a declaration's body (a Java method, constructor or
  initializer; a Kotlin function, anonymous ones included, accessor,
  constructor or `init` block) with these, except `group_ends` and
  `scans`, and `context_error_code` as a new parser has them.
  `leave_body_context` restores them after it. Nothing around a body
  changes how it parses (`REQ-9883`).
- Diagnostic state: `error_count` (capped at
  `MAX_ERRORS_PER_FILE = 100`), `premature_eof_emitted`,
  `context_error_code` (Kotlin), `last_error_offset`,
  `frontier: Option<ErrorFrontier>` (Java)

Core operations:

| Method                                                          | Behavior                                                                                                                                        |
| --------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------- |
| `current`                                                       | Kind of current token (or `pending_split`); decrements fuel and returns `EOF` at zero fuel                                                      |
| `nth(n)`                                                        | Kind `n` meaningful tokens ahead without consuming fuel                                                                                         |
| `at(kind)`, `at_ident(text)`, `nth_is_ident(n, text)`, `at_end` | Lookahead predicates (`at_ident` / `nth_is_ident` match contextual/soft keywords by text)                                                       |
| `current_text`, `nth_text(n)`                                   | Source text of the current or `n`th token                                                                                                       |
| `bump` / `bump_any`                                             | Consume token, emit `Event::Token`, advance lexer-fault frontier, reset fuel to 256                                                             |
| `bump_remap(kind)`                                              | Consume current token under a remapped `SyntaxKind`                                                                                             |
| `bump_split(consumed, remainder)`                               | Split Java `>>` / `>>>` by emitting `n_raw_tokens: 0` for `consumed` and storing `remainder` in `pending_split`                                 |
| `eat(kind)`                                                     | Consume and return `true` if `at(kind)`                                                                                                         |
| `checkpoint` / `rollback(cp)`                                   | Snapshot and restore `pos`, `events.len`, `pending_split`, error counters/offsets, and `ErrorFrontier` state for speculation                    |
| `refuel`                                                        | Reset fuel to 256 after exhaustion or a completed expression that advanced the token position                                                   |
| `skip_to_recovery_point(pred)`                                  | Skip at most `MAX_RECOVERY_TOKENS` tokens up to a token where `pred` holds, wrapping them in one `ERROR` node, reporting none                   |
| `skip_fault(pred)`                                              | Repeat `skip_to_recovery_point(pred)` until `pred` holds, for a fault inside a list or a clause whose end is known                              |
| `recover_to(kind, pred)`                                        | Unless `pred` holds at the current token, report it and `skip_fault(pred)`                                                                      |
| `group_end(n)`, `skip_group(n)`                                 | Offset after the `(...)` or `[...]` that opens `n` tokens ahead; one scan measures every group in it, so nested lookahead reads each token once |
| `enter_native(kind)`                                            | Take a level of the native budget, or skip the construct with `depth_exceeded(kind)`                                                            |
| `depth_exceeded(kind)`                                          | Report `JInternalLimit` / `KInternalLimit` and wrap remaining tokens up to `;` or closing delimiter in `ERROR`                                  |

`rollback` counts itself in `rollbacks` and the events it takes back in
`events_discarded`, next to the `parse_events` of finished parses
(`SPC-0830`). `tests/crates/vlie-testsuite/tests/counts.rs` pins all
three on the counting fixture (`REQ-8077`) and keeps the discarded
events of its Kotlin sources under 5% of the events emitted
(`REQ-8127`).

Java and Kotlin share one parser infrastructure (`Parser`, `Marker`,
`Event`, `TokenSource`, `TreeSink`) rather than per-language machinery
because both require identical lossless green-tree construction; sharing
avoids duplicating structural machinery and keeps invariant fixes (fuel,
error budget, checkpoint rollback, trivia attachment, losslessness) in
one place. As an accepted trade-off, `Parser` carries language-specific
hooks used by only one language (`bump_split` for Java `>>`/`>>>`,
`newline_depth`/`context_error_code`/`no_trailing_lambda` for Kotlin,
`ErrorFrontier`/`no_inferred_lambda` for Java), and any change to shared
invariants (`Parser` fuel, error budget, rollback, or `TreeSink`) must
pass both Java and Kotlin parser suites. Splitting the shared
infrastructure is warranted only if Kotlin's newline significance or
another language's grammar forces changes to `Parser` or `TreeSink` that
break or measurably slow the Java parser, or if the two parsers diverge
until most of the shared API becomes language-specific.

### Events and markers

`Event` (`crates/syntax/vlie-syntax/src/parser/event.rs`):

| Variant       | Fields                                                                                                      | Meaning                                                                                                                 |
| ------------- | ----------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| `Start`       | `kind`, `forward_parent: Option<u32>`                                                                       | Open a composite node; `forward_parent` points to a later wrapping `Start`                                              |
| `Token`       | `kind`, `n_raw_tokens: u8`                                                                                  | Consume a token (`1` normally; `0` for the first half of a `bump_split` token)                                          |
| `Finish`      | none                                                                                                        | Close the innermost open node                                                                                           |
| `Placeholder` | none                                                                                                        | Reserved slot pushed by `p.start`, overwritten by `complete` or skipped on `abandon`                                    |
| `Error`       | `offset: Option<u32>`, `kind`, `expected: Box<[SyntaxKind]>`, `span: ErrorSpan`, `reported_at: Option<u32>` | Typed diagnostic with optional expected tokens, span shape (`NextToken`, `Over(end)`, `Point`), and javac report offset |

`Marker` and `CompletedMarker`
(`crates/syntax/vlie-syntax/src/parser/marker.rs`):

- `p.start` returns a `#[must_use]` `Marker`.
- `complete(p, kind)` overwrites the `Placeholder` with `Start`, pushes
  `Finish`, and returns a `CompletedMarker`.
- `abandon(p)` leaves the `Placeholder` (skipped by `TreeSink`) and
  clears any dangling `forward_parent` if created by `precede`.
- Dropping an uncompleted `Marker` panics in debug builds unless the
  thread is already panicking (`REQ-1684`).
- `CompletedMarker::precede(p)` wraps a completed node in a new parent
  for Pratt left-recursion; `change_kind(p, kind)` rewrites the `Start`
  event's kind in place.

### Token sets

Operators (`0x0300+`) and keywords (`0x0400+`) are tested with
`p.at(kind)` or `p.at_ident(text)`. Keywords spelled the same in both
languages (such as `class` and `if`) have distinct `SyntaxKind` variants
(`CLASS_KW` vs. `KT_CLASS_KW`), so shared code matches both variants or
calls `is_keyword`.

### Diagnostics

Every parser diagnostic names a typed `DiagnosticKind` variant
(`REQ-1683`):

| Code range         | Language | Category                              |
| ------------------ | -------- | ------------------------------------- |
| `J01001–J01026`    | Java     | Expected token                        |
| `J01027–J01064`    | Java     | Unexpected token                      |
| `J01053`, `J01054` | Java     | Premature EOF, missing type           |
| `K01001–K01019`    | Kotlin   | Expected token                        |
| `K01020–K01049`    | Kotlin   | Unexpected token                      |
| `K01050–K01071`    | Kotlin   | Structural and type-expression errors |

- **Java error reporting**: every Java entry point enables
  `ErrorFrontier` via
  `report_one_error_per_fault(lexer::java::lexer_faults(..))` so errors
  at or before the furthest fault (or inside a lexer-faulted token) are
  suppressed and loops resynchronize via
  `java::recovery::resync_after_fault`. Helpers include
  `error_diagnostic`, `error_at_token`, `error_after_previous`,
  `error_found_at`, `error_reported_at`, `error_before_current`,
  `missing_token_diagnostic`, `error_and_bump_diagnostic`, and
  `expect_diagnostic` (which emits `JPrematureEOF` once at EOF).
- **Kotlin error reporting**: each parser calling `kt_expect` sets
  `p.context_error_code` first and restores it afterward (`REQ-1685`).
  `kt_expect` emits a point at the preceding token’s end when the
  expected token is absent, or at the current token’s start when there
  is no preceding token. A missing typealias `=` points at the current
  token. `context_kind` asserts in debug builds when no context code is
  set and returns `KUnexpectedInDeclaration` in release builds.
  `kt_expect_in` temporarily overrides the context code.
  `kt_expect_block_close(had_content)` emits a missing-token point at
  most once at EOF, using the context code or `KExpectedRBrace` when the
  context is unset and the block is empty.
  `error_context_diagnostic(fallback)` uses its fallback when the
  context is unset.
- **Missing-body diagnostics**: the Java parser emits
  `J02016 JIllegalMethodBody` in both diet and full mode for a method
  with no body where one is required (`parse_method_after_name` in
  `java/declarations/04_class_body_and_members.rs`). The type body that
  directly holds the method decides (`MethodBodies`): in a class, an
  enum, a record, or an implicit class every method but an `abstract` or
  `native` one has a body, in an interface each `default`, `static`, or
  `private` one has, and in an annotation interface none has. The Kotlin
  parser emits `K02024 KConcreteFunctionWithoutBody` in both modes for a
  named function that lacks a required body (`REQ-5674`). Both parsers
  wrap the missing-body site in an `ERROR` node. Abstract-with-body
  (`J02006`) and native-with-body (`J02007`) are reported by syntax
  analysis (`SPC-0460`).

### Java grammar

The operand of a method reference such as `int::new` is a primitive
type. The validator reports that a constructor reference requires a
reference type. Array dimensions in a class literal or method reference
can carry annotations. A bare primitive in value position and an
annotated type without a class literal or method reference use `ERROR`
recovery so lowering can map a missing expression to the fault.

Entry point `java::declarations::parse_compilation_unit(p)` under
`crates/syntax/vlie-parser-java/src/`:

- Modules: `driver/annotation.rs`–`types.rs`,
  `declarations/01_modifiers_and_annotations.rs`–`08_helpers.rs`,
  `expressions/01_binding_powers.rs`, `expressions/02_public_api.rs`,
  `expressions/05_expression_parsers.rs`, `statements/01_public_api.rs`,
  `statements/02_statement_parsers.rs`,
  `types/00_prelude.rs`–`02_type_parameters.rs`, `types/driver.rs`,
  `driver/`, `lookahead.rs`, `lookahead/`, `patterns.rs`, `recovery.rs`,
  `module_info.rs`.
- **Declarations**: compilation unit (`package`, `import`,
  `import static`, JEP 511 `import module`, stray-semicolon handling
  before imports), `CLASS_DECL`, `INTERFACE_DECL`, `ENUM_DECL`,
  `RECORD_DECL`, `ANNOTATION_DECL`, `permits` clauses, implicit classes
  (`CLASS_DECL` wrapping `CLASS_BODY`), a misplaced `MODULE_DECL`,
  methods, constructors, compact record constructors, and fields with
  multi-declarator fields wrapped in one `FIELD_DECL` holding one
  `DECLARATOR` per variable (`REQ-8064`). `sealed`, `non-sealed`,
  `record`, and `permits` act as keywords only contextually
  (`REQ-8065`). Declaration annotations attach through `MODIFIER_LIST`
  (`REQ-8066`); annotations between method type parameters and result
  stay on the result type node (wrapping `void` in `PRIMITIVE_TYPE`),
  while annotations between constructor type parameters and name report
  `J01048` in an `ERROR` node.
- **Types**: 8 primitives, `void`, annotated array dimensions,
  qualified/generic/inner types (`Outer<T>.Inner<U>`), type parameters,
  and wildcards `?`, `? extends T`, `? super T` (`REQ-8057`). Generic
  closing splits `>>` and `>>>` with `bump_split` (handling
  triple-nested generics like `A<B<C<D>>>`), leaving them as shift
  operators in expressions (`REQ-8052`). Annotations before a
  parameter's `...` are children of the parameter, separate from its
  type's explicit `[]` dimensions. They annotate the one implicit
  varargs array dimension.
- **Statements**: blocks, local variables (including `var` as contextual
  type, `final`, multi-declarators), `if`, `for`, enhanced `for`,
  `while`, `do`-`while`, `switch`, try-with-resources, `return`,
  `throw`, `break`, `continue`, `assert`, `synchronized`, labeled,
  `yield`, local types, empty, and expression statements (`REQ-8068`,
  `REQ-8058`). `looks_like_local_var` disambiguates `Foo<Bar> x` from
  `Foo < Bar` (`REQ-8069`), and reads `Foo<Bar x;`, whose list is never
  closed, as a declaration too; it and `looks_like_foreach` step over a
  type's segments and dimensions with the annotations before each
  (`Outer<T>.@A Inner x`, `Map.@A Entry e`). It treats a primitive or
  array type whose `[]` dimensions end in `.` (`int[].class.getName();`,
  `Integer[].class.toString();`) as the start of a class-literal
  expression statement, as is a statement that starts with `void` or a
  primitive keyword the declaration check rejects.
  `looks_like_yield_stmt` distinguishes `yield` statements from
  expression statements (`yield++;`, `yield[0]`, `yield = x`) by
  checking follower tokens rather than switch-body nesting; `yield ++x;`
  and `yield --x;` are yield statements and only `++` or `--` followed
  by `;` makes the identifier an operand (`REQ-1692`, `REQ-8070`).
- **Expressions**: Pratt parser covering all 15 Java precedence levels
  (`REQ-8059`). `classify_parens` tells from the tokens after a `(`
  whether it opens a cast, a parenthesized expression, or a lambda
  (`REQ-8060`). A selector (`.`, `[`, a call, `::`) attaches to a
  primary only: not to a cast, a unary, binary, conditional, assignment,
  or `instanceof` expression, or a `switch`. A call attaches to a name
  or a member access, `.class` to a type, and a bare `super` has to
  continue with a member, a call, or `::`. At a `when` guard's own level
  (`no_inferred_lambda`), `x ->`, `(x) ->`, and `(x, y) ->` are not
  parsed as lambdas so `->` terminates the guard, while ` ->` and
  explicitly typed lambdas remain lambdas; nested delimiters clear the
  flag. Supports both parameter-list (including varargs
  `(String a, String... rest)`) and single-identifier lambdas
  (`REQ-8061`), arrow and colon `switch` expressions (`REQ-8062`), and
  method references including explicit type arguments
  (`Type::<T>method`, `REQ-8063`).
- **Lookahead**: multi-token Java ambiguities (cast vs. parenthesized
  expression vs. lambda, type arguments vs. comparison, declaration vs.
  expression statement, pattern vs. constant label, contextual keyword
  vs. name, implicit class vs. ordinary unit) are answered by
  `java/lookahead.rs` and its modules `angles`, `declarations`,
  `parens`, and `patterns`. Their functions take the offset of a token
  and return the offset after the construct that starts there. They move
  no cursor, build no node, and count no tokens: a scan ends at the
  first token its construct can't hold, so an answer doesn't depend on
  how long an annotation, a parameter list, or a type argument list is.
  A parenthesized expression, a cast, and a lambda are told apart by the
  rules of javac's `analyzeParens` alone. The Java grammar never parses
  speculatively and rolls back.
- **Lookahead cost**: a construct that later scans can enter again is
  scanned once. `TokenSource` keeps what closes each `(` and `{`;
  `Scans` keeps where the type arguments of each `<` end, where each run
  of modifiers and annotations ends, and where each member body ends.
  The scan of a compilation unit for a member of an implicit class walks
  the unit once and passes each type body by its closing brace. The
  number of token reads per source token therefore stays bounded as a
  file grows, which a unit test measures for nested and repeated
  constructs of each kind.
- **`record` as a name**: `record` starts a declaration when a name
  follows it, except where a field or a local variable of a type named
  `record` can stand: there a `;`, `=`, `,`, or `[` after the name makes
  it a type, and syntax analysis reports that type by release (`J01087`
  from Java 16 on, the warning `J27016` below). At the top level it
  always starts a record. The tree doesn't depend on the release, so a
  method whose result type is named `record`, which releases before 16
  allow, is read as a record.
- **Type arguments in expressions**: After a name, a `<` opens type
  arguments only when an exactly balanced list ends before `::`, a
  qualified type segment, or an array dimension (JLS 15.13). For `>>`
  and `>>>`, the continuation is the token after the whole closer.
  Surplus angles and other continuations leave the operators to Pratt
  parsing. The decision reads tokens only, before any node is built, so
  nothing is rolled back whichever way it goes. The selected qualifier
  parses with the ordinary type grammar as a `CLASS_TYPE` or
  `ARRAY_TYPE` inside the reference's `NAME_EXPR`. In type positions and
  where invocation syntax already permits explicit arguments, the scan
  accepts closers that also close an enclosing list and can recover a
  missing `>` before a name. The same lookahead permits a leading
  argument list in an expression, including `<T>this(...)` and
  `<T>super(...)`, before stray-operator recovery considers `<`. The
  surrounding production parses and diagnoses its own continuation
  (REQ-8052, REQ-8059, REQ-8063).
- **Diamond**: a creation expression's type can have an empty `<>`, and
  only as its own last type arguments. An empty list inside its type
  arguments, and a member type after `<>`, report `J01007` (REQ-7601).
- **Patterns**: type patterns, nested record patterns, and unnamed
  patterns in `instanceof` and `switch` labels (`REQ-8072`), plus `when`
  guards (`REQ-8073`). An array in a type pattern writes its dimensions
  in the type before the binding name. Trailing dimensions after the
  name are recovered in an `ERROR` node, leaving the following case or
  expression intact.
- **Modules**: `module_info::parse_module_file` parses a descriptor as
  the unit prologue shared with the ordinary compilation unit
  (`parse_unit_prologue`: an optional `package` declaration and the
  imports, stray semicolons before an import included) followed by zero
  or more module declarations; a second declaration stays a second
  `MODULE_DECL` for the duplicate-module check, and an empty descriptor
  is a tree with no declaration and no parser error.
  `module_info::parse_module_decl` is the one `MODULE_DECL` production:
  `ModifierList 'open'? 'module' Name MODULE_BODY`, the node's first
  child being the declaration's `MODIFIER_LIST` (its annotations, as on
  every declaration, and any modifier written there, which `J02010`
  reports at the `module` word) and the `open` word a child of the node,
  with the module name as dotted `NAME_REF`s; a missing or malformed
  `module` word after `open` is recovered separately from body
  directives, reporting `J01027` at the unexpected token (or `J01053` at
  EOF): a recognizable qualified name (with or without `{`) is kept
  unconsumed and its valid `IDENT ('.' IDENT)*` segments are read
  without cascading dot or member-name errors, `{` enters body-only
  recovery (wrapping a trailing `.` before `{` in an `ERROR` node), any
  other malformed header keyword is wrapped in an `ERROR` node before
  reading the name, and when no `{` follows a recovered header any
  remaining header tokens are consumed silently into one bounded `ERROR`
  node stopping after `;` or before a subsequent module declaration. A
  file with no module declaration past the prologue is an ordinary
  compilation unit from there on (javac's single-module mode accepts it,
  and `J25044` reports it only where a module source path wants a
  declaration). After a descriptor's declarations, the rest of the file
  is one `J01039` reported where the last declaration ends, with its
  tokens in one `ERROR` node, and a semicolon before a declaration is
  `J01083`. The ordinary compilation unit recovers a misplaced
  declaration through the same production when modifiers, then
  `open module Name` or `module Name`, start a type declaration (the
  `module` word must follow `open`), so a misplaced declaration and a
  descriptor's declaration have one tree shape and the semantic check
  reports `J25033` at its `module` word. It parses
  `[open] module Name { ... }` with `requires [static] [transitive]`,
  `exports ... [to ...]`, `opens ... [to ...]`, `uses`, and
  `provides ... with ...` (`REQ-8075`). All 10 restricted module
  keywords (`module`, `open`, `requires`, `exports`, `opens`, `uses`,
  `provides`, `to`, `with`, `transitive`) are lexed as `IDENT` and
  matched by text (`at_ident`/`current_text`), while `static` remains
  `STATIC_KW`; `transitive` followed by `;` or `.` is parsed as a module
  name rather than a modifier (JLS 7.7.1). Dispatching
  `module-info.java` to `parse_java_module` by filename avoids
  speculative lookahead over contextual `IDENT` tokens, at the cost of
  requiring callers to supply the filename: a module declaration in an
  unsaved or differently named buffer is an ordinary compilation unit's
  misplaced declaration.

Java infix binding powers (`java/expressions/01_binding_powers.rs`):

| Level                    | Operators                                 | Left BP | Right BP |
| ------------------------ | ----------------------------------------- | ------- | -------- |
| Assignment (right-assoc) | `= += -= *= /= %= &= \|= ^= <<= >>= >>>=` | 2       | 1        |
| Ternary                  | `?`                                       | 4       | 3        |
| Logical OR               | `\|\|`                                    | 6       | 7        |
| Logical AND              | `&&`                                      | 8       | 9        |
| Bitwise OR               | `\|`                                      | 10      | 11       |
| Bitwise XOR              | `^`                                       | 12      | 13       |
| Bitwise AND              | `&`                                       | 14      | 15       |
| Equality                 | `== !=`                                   | 16      | 17       |
| Relational               | `< > <= >= instanceof`                    | 18      | 19       |
| Shift                    | `<< >> >>>`                               | 20      | 21       |
| Additive                 | `+ -`                                     | 22      | 23       |
| Multiplicative           | `* / %`                                   | 24      | 25       |
| Prefix / postfix         | `PREFIX_BP = 27`                          | —       | 27       |

### Kotlin grammar

Entry point `kotlin::declarations::parse_source_file(p)` under
`crates/syntax/vlie-parser-kotlin/src/`:

- Modules: `newlines.rs`, `lists.rs`, `driver/decl.rs`–`types_fn.rs`,
  `declarations/01_source_file.rs`–`08_typealias.rs`,
  `expressions/01_public_api.rs`–`09_label.rs`,
  `statements/00_block_and_dispatch.rs`–`03_destructuring.rs`,
  `types/01_public_api.rs`–`07_disambiguation.rs`.
- **Newline significance**: `disable_newlines`, `enable_newlines`,
  `with_disabled_newlines`, and `enter_newlines_reset` track
  `newline_depth` inside `()`, `[]`, and `<>` (`REQ-8090`). A `${ ... }`
  interpolation keeps the depth of the code around its string
  (`REQ-8116`). `newlines.rs` owns the operators that may start a
  continuing line, in the predicate `is_continuation_op`. In the Pratt
  loop (`driver/expr_infix.rs`), a significant newline ends an
  expression when `Parser::interrupted_with_newline` reports it, that
  is, unless `is_continuation_op` accepts the next token: `.`, `?.`,
  `:`, `as`, `as?`, `?:`, `&&`, or `||` (`REQ-1686`). `in`, `!in`, `is`,
  `!is`, `::`, comparison and equality operators, ranges, arithmetic
  operators, and brackets do not continue across a preceding newline
  (`REQ-1687`, `REQ-8097`). A newline after any binary operator never
  ends the expression.
- **Declarations**: `@file:` annotations, optional `package`,
  `import ... [as Alias]`, classes, interfaces, objects, companion
  objects, data/enum/sealed/value classes (`REQ-8107`), functions and
  properties with separate extension receiver types (`REQ-8108`), type
  aliases, secondary constructors, `init` blocks (`REQ-8109`), full
  soft-keyword modifier and use-site annotation set (`REQ-8110`),
  primary constructor `val`/`var` properties (`REQ-8111`), contextual
  soft keywords (`REQ-8117`), and contextual `get`/`set` property
  accessors (`REQ-8118`). Function blocks and lambda bodies establish a
  local statement context, where a property declaration ends before a
  following `get` or `set` call. Class and object bodies establish a
  member declaration context, where properties can take accessors. Each
  body restores its enclosing context on exit, including when a class
  contains a function or lambda inside a local class. For named receiver
  types, both functions and properties attach a trailing `?` to
  `KT_NULLABLE_TYPE` inside `KT_RECEIVER_TYPE`. A parenthesized receiver
  (`fun (T & Any).f()`) sits in `KT_RECEIVER_TYPE` as well. In a block
  or script, a parenthesized type followed by the receiver separator and
  a name starts a named function declaration. The parser splits a fused
  `?.` so the dot separates the receiver from the member name. Only an
  `enum class` body holds enum entries. A `context(...)` list takes
  `name: Type` parameters or bare types, each of them any type including
  a generic or qualified one. A function or accessor takes a
  `contract [...]` clause before or after its `where` list, and an
  unclosed clause ends at the body. `looks_like_paren_receiver`
  preserves `KT_DESTRUCTURING_DECL` for `val (a, b)\n a` and
  `val (a, b) by ...` (`REQ-1688`). A named and an anonymous function
  share one signature rule, so both take every receiver type, and a `;`
  after an expression body belongs to a local function. A `:` that takes
  a type requires one. Constraints in a `where` list need type
  parameters of their own declaration. A `.` or a `*` of a package or
  import name may stand on the next line, and so may the `as` of an
  import; the name after a `.` in a package name may not. An import
  after the first declaration is reported and still imports its name. A
  member of an interface may have no body. In any class, an `abstract`
  one included, only an `abstract`, `external` or `expect` member may
  leave it out. A modifier keyword names an enum entry before a `,`, a
  `;`, the closing `}`, arguments or a body, and is a modifier before
  anything else.
- **Types**: user types, nullable types (extra `?` nests
  `KT_NULLABLE_TYPE` and emits `K12012`), function types with an
  optional receiver and context list (`A.(B) -> C`,
  `suspend (T).(A) -> B`, `A?.() -> B`, `context(C) () -> D`),
  parenthesized types and type annotations. In a type annotation, the
  parser attempts a value-argument list after the annotation name. If
  the list cannot be parsed or an arrow follows, it rolls back to parse
  the parenthesized type, provided whitespace or a comment separates the
  opening parenthesis from the annotation and the name stands in no
  bracketed list (`@[A (1)] T`), whose parentheses are always arguments.
  A `(` before `val` or `var` never opens the arguments of an
  annotation. This applies to nullable and non-nullable types and to
  type projections. An argument list that parses successfully remains
  part of the annotation even when a nullable marker follows. A `?` with
  no type before it is one fault, which takes the markers after it.
  Types also include definitely-non-null types (`T & Any`, `REQ-8092`),
  `in`/`out` variance and `*` star projections (`REQ-8093`), whose
  variance comes before the annotations of the type. When a type
  argument or parameter is followed by another recognizable element
  without a comma, the parser reports a missing `>` (`K01008`) and
  retains the next element for recovery. If parsing an entry makes no
  progress, recovery skips to a comma, a closer, or a declaration
  boundary. Types also have `where` constraint lists (`REQ-8094`), whose
  constraint ends at a `,`, a newline, the declaration's body,
  initializer, `by` delegate, `contract` clause or accessor, a modifier
  or keyword of the next declaration, or the bracket around the
  declaration. A `(` starts a function type when an `->` follows its
  `)`, or when an element of it is a named parameter, `name: Type`.
  Arguments that hold a brace are no parameters, so
  `Base({ x: Int -> x })` is a supertype with a lambda.
- **Expressions**: Pratt loop covering all 14 Kotlin precedence levels
  (`REQ-8095`) with prefix parsing, postfix suffixes (calls, indexing
  with an optional trailing comma, member/safe access including the
  parenthesized selector `a?.(f)()`, `!!` postfix non-null `REQ-8101`,
  trailing lambdas with their annotations and label, the first of them
  also on the line after the `)`, unless `no_trailing_lambda`
  `REQ-8098`), infix calls interrupted by newlines (`REQ-8099`),
  type-operand `as`/`as?`/`is`/`!is` and expression-operand `in`/`!in`
  (`REQ-8100`), `when` with/without subject and guards (`REQ-8102`),
  whose brace-delimited branch bodies share the lambda parameter
  lookahead to distinguish a lambda from a block, `if`-`else`
  expressions (`REQ-8103`), `try`/`catch`/`finally` expressions
  (`REQ-8104`), object literals, lambdas (`has_lambda_params` reads the
  parameter list up to `->` by its shape, so a comparison or a function
  type in the body doesn't look like one; after a comma, which no
  expression has there, a malformed list only needs an `->` before the
  next brace or `;`), jumps (`REQ-8105`), labeled expressions
  (`this@label`, `super@label`, `REQ-8106`; a label follows its keyword
  directly, and an `@` on the next line starts an annotation), annotated
  expressions with `@A` or a bracketed list `@[A B(x)]` (each annotation
  is one `KT_ANNOTATION_ENTRY`, as on a declaration, `REQ-8110`), and
  string templates (`$name`, `${expr}`, nested and multi-line,
  `REQ-8115`). After a dot, a keyword on the same line that starts an
  expression is the selector, and any other keyword is an error that
  stands for the name.
- **Statements**: `for`/`while`/`do`-`while` loops including
  destructuring (`REQ-8112`), whose headers, like the condition of an
  `if`, read a newline inside the parentheses as whitespace. An unclosed
  header ending at a declaration on its own line leaves that declaration
  in its enclosing list in both parse modes. A `;` between a branch and
  its `else` belongs to the `if`. Assignments and compound assignments
  (`KT_ASSIGNMENT_STMT` wherever an expression is parsed, so an
  assignment used as a value keeps the same node and is reported by a
  syntax check, `REQ-8113`), positional destructuring
  (`val (a, b) = pair`, `REQ-8114`), and Kotlin 2.5 name-based
  destructuring: `[x, y]` (`REQ-8157`), `(val first, val second) = expr`
  (`REQ-8158`), and `(name = property)` (`REQ-8159`). One rule in
  `statements/03_destructuring.rs` reads the entries of a declaration, a
  `for` loop, a `when` subject and a lambda parameter. Each entry is a
  `KT_DESTRUCTURING_COMPONENT` inside the `KT_DESTRUCTURING_DECL`, whose
  `KT_MODIFIER_LIST` holds its annotations, modifiers and `val` or
  `var`, so a soft keyword before `]` or `)`
  (`{ [index, value] -> ... }`) is the entry name, not a modifier. The
  form of the declaration says which keywords its entries take: none
  after a `val` or `var` that stands before the pattern, whose entries
  can have annotations and modifiers; one `val` or `var` first on each
  entry of a full form; and in a loop or a lambda either none or one
  `val` first on each. The name comes right after the keyword, so
  `private` is the name in `(val private, val b) = x`. An entry that
  takes another keyword or a second one, lacks the one it needs, or has
  an annotation or a modifier beside it gets one `K01035` at the first
  token out of place and stays in the pattern. A statement starting with
  `(` or `[` whose first entry has a `val` or `var` is a full-form
  destructuring declaration (`(val a, var b: String = second) = x`,
  `[val a, var b] = x`), also after annotations and modifiers of its own
  (`@A (val a, val b) = x`), and entries may span lines; a parenthesized
  annotated expression (`(@Ann x as T)`) or collection literal
  (`[x, y]`) is an expression. Only a body holds a destructuring
  declaration. In a file or a class either form is one `K01020` or
  `K01024` at its bracket and is parsed on, so the declaration after it
  is kept; a script's statements are a body. `val (a, b)` followed by an
  identifier on a new line or by `by` stays a `KT_DESTRUCTURING_DECL`
  rather than a parenthesized receiver type (`REQ-1688`).

Kotlin infix binding powers
(`kotlin/expressions/05_infix_binding_power.rs`):

| Level          | Operators           | Left BP | Right BP | `InfixKind` |
| -------------- | ------------------- | ------- | -------- | ----------- |
| Assignment     | `= += -= *= /= %=`  | 2       | 1        | `Regular`   |
| Disjunction    | `\|\|`              | 6       | 7        | `Regular`   |
| Conjunction    | `&&`                | 8       | 9        | `Regular`   |
| Equality       | `== != === !==`     | 10      | 11       | `Regular`   |
| Comparison     | `< > <= >=`         | 12      | 13       | `Regular`   |
| Named checks   | `is !is`            | 14      | 15       | `TypeOp`    |
| Named checks   | `in !in`            | 14      | 15       | `InCheck`   |
| Elvis          | `?:`                | 16      | 17       | `Elvis`     |
| Infix call     | non-keyword `IDENT` | 18      | 19       | `InfixCall` |
| Range          | `.. ..<`            | 20      | 21       | `Range`     |
| Additive       | `+ -`               | 22      | 23       | `Regular`   |
| Multiplicative | `* / %`             | 24      | 25       | `Regular`   |
| Type cast      | `as as?`            | 26      | 27       | `TypeOp`    |

### Diet mode

| Stub node              | Replaces  | Scope                                                                                                                                 |
| ---------------------- | --------- | ------------------------------------------------------------------------------------------------------------------------------------- |
| `BLOCK_STUB`           | `{ ... }` | Java method/constructor bodies and static/instance initializers; Kotlin non-inline function, constructor, `init`, and accessor bodies |
| `EXPRESSION_BODY_STUB` | `= expr`  | Kotlin non-inline expression bodies, non-`const` property `= expr` initializers, and property `by` delegate expressions               |

Abstract methods and bodyless declarations produce no stub (`REQ-1690`).
Kotlin `inline fun` bodies (both block and expression bodies) stay
parsed in full in `ParseMode::Diet` (`REQ-1691`) because call sites need
inline bodies for inlining and non-local return analysis; every
declaration inside such a body, including local properties and
delegates, parses as it does in a full parse, and the body reparse of a
diet `KT_BLOCK` keeps that context. The `const` and `inline` modifiers
that select these paths are read from the modifier list the parser
consumes, behind any annotation form or `context(...)` clause. Java
member-body stubs and full bodies use the same access-modifier recovery
boundary, including the following member’s annotation and modifier
prefix (`SPC-0440`).

A stub ends where the full parser ends the body, in code with syntax
errors too, so the declarations after it are the same in both modes. A
cheap scan over the tokens finds that end in the code it is sure of:
`closed_body_end` for Java bodies and `closed_group_end` for Kotlin
blocks, when the brackets inside pair and no error can end the body
early. For any other body the diet parse reads it once in full
(`Parser::end_of_full_parse`), keeps the end position, and rolls the
tree and its diagnostics back. The scan bounds open brackets and nesting
links. A closed bracket restores the outer link count and recognized
statement boundaries release the completed statement's links. Sequential
statements can therefore share the fast path without exhausting the
nesting budget (`REQ-8530`).

Kotlin expression bodies, non-`const` property initializers, accessor
expression bodies, and property delegates share one scanner
(`diet_skip_expression`). It passes names, literals, calls, groups,
lambdas, `if` and `when` expressions, `object` literals, casts, type
tests, and operators, and it ends where the Pratt loop ends: at `;`, an
unmatched closer, a comma, EOF, or a significant newline before a token
that can't continue the expression. It leaves every form it doesn't know
to the full grammar. The stub of a bodyless `=` or `by` is the keyword
or operator alone. The body of a function takes a declaration after `=`,
as the full parser does. A declaration after an empty body or delegate
stays available to item-tree extraction (`REQ-3002`).

A property keeps its initializer expression in full only when its
modifiers (found through annotations and `context(...)` clauses) include
`const` (`REQ-8130`, `REQ-1780`); every other initializer is an
`EXPRESSION_BODY_STUB` that begins at `=`, so the property node holds
the stub in place of a direct `=` token. Declaration extraction reads
only explicit property types, so a stubbed initializer of an
inferred-type property loses nothing it needs, and the property's
initializer and delegate flags equal those of a full parse. Body
diagnostics come from `full_cst`, which parses every initializer.

### Incremental reparse

`crates/syntax/vlie-syntax/src/parser/reparse.rs` implements body-level
CST reparsing for single open-document edits (`REQ-1693`):

1. `find_reparse_boundary` locates the innermost reparse-boundary
   ancestor whose brace interior (`{`..`}` excluding the braces
   themselves) strictly contains the edit range.
2. `incremental_reparse` takes the edited text's `TokenSnapshot`
   (`SPC-0420`) and slices the body's tokens from it. A token that
   crosses either end of the body, such as a comment or a text block the
   edit opened, declines the reparse. Delimiters must pair inside both
   the old and the new body, and the body's opening `{` must close at
   its very last token, so not even a comment follows the `}`
   (`delimiters_pair_within_body`). `parse_body` parses with the
   matching body entry point (`java::statements::parse_body`,
   `kotlin::statements::parse_block`, or in `Diet` mode
   `skip_closed_body` and `skip_closed_block`), and checks that the
   green node has the expected kind and exact byte length and is still
   closed by its own `}` (`brace_interior`), which recovery inside the
   body can skip. A body whose tree and surrounding nodes are together
   higher than `MAX_NATIVE_DEPTH` is declined, because a budget could
   run out in the whole file and not in the body alone. When the
   brackets of a stub don't show its end, the reparser parses the body
   alone in `Full` mode. It keeps the stub, with the height of that
   tree, when the parse uses the whole text and the body closes with its
   own `}`, and declines otherwise.
3. `incremental_reparse` splices the replacement green node into the old
   tree via `SyntaxNode::replace_with`, verifies total byte length (and
   full text equality in debug builds), and merges/shifts diagnostics
   outside the body with the body's new diagnostics (`REQ-8081`). Every
   position a diagnostic holds moves with it. It declines when an old
   diagnostic reaches across an end of the body or starts on its `{` or
   before it inside the body node, when the file has as many errors as
   the parser reports, and when the body reaches the recursion budget
   with the enclosing nodes counted in.
4. Any edit outside a reparse boundary (such as signatures, imports, or
   field initializers) or any failed guard returns `None`, falling back
   to a full parse (`REQ-8082`).

Reparse boundaries by mode:

| `ParseMode` | Java                                           | Kotlin                                                                              |
| ----------- | ---------------------------------------------- | ----------------------------------------------------------------------------------- |
| `Full`      | `BLOCK` of `METHOD_DECL` or `CONSTRUCTOR_DECL` | `KT_BLOCK` of `KT_FUN_DECL` or `KT_SECONDARY_CONSTRUCTOR`                           |
| `Diet`      | `BLOCK_STUB`                                   | `BLOCK_STUB`, and `KT_BLOCK` of a `KT_FUN_DECL` that is, or is in, an `inline` body |

An `inline` body is an `inline` function's block or the expression after
its `=`, local functions and function expressions in it included. The
function's signature is not part of it, so the block of a named function
expression in a default value or an annotation argument, like one
outside every `inline` function, is no `Diet` boundary.

### Grammar coverage and fixture contract

- **Per-form CST fixture contract**: every Java and Kotlin grammar form
  carries a requirement in `SPC-0410` or `SPC-0430` and at least one
  pinned layer gold fixture under `tests/layers/cst/<lang>/` (or
  `tests/layers/lexer/<lang>/`). Lossless tree verification cannot
  detect a misshaped CST, and the conformance corpus requires a download
  (excluded from pull-request CI per `REQ-9401`) and cannot isolate
  which grammar form regressed.
- **Contextual and soft keyword contract**: contextual and soft keyword
  lists in both parsers are part of the compatibility contract so
  existing code can keep using those words as identifiers outside their
  contextual positions.
- **Kotlin soft keywords in parameters**: in a primary constructor,
  function, setter or `for` parameter and a lambda destructuring entry,
  a soft modifier keyword is a name, not a modifier, when the next token
  is `:`, `,`, `=`, `)`, `]`, `->` or `in`. So `vararg data: Int`
  declares the parameter `data`. A function-type parameter may be a type
  without a name, so there the keyword is a modifier only when the next
  token is an identifier, `@`, `(`, `val` or `var`. Otherwise it begins
  the name or the type, as in `(value?) -> Unit` and
  `(data<Int>) -> Unit`.

### Operator grouping (`REQ-9011`)

Binary, unary, postfix, ternary, assignment, `instanceof`, range, infix,
elvis, `is`, `in`, and `as` expressions nest by the precedence and
associativity of the Java and Kotlin language grammars. Left-associative
binary chains nest to the left; Java ternary and assignment expressions
nest to the right. A wrong grouping need not produce a compiler
diagnostic. The fixtures
`tests/layers/cst/java/it_operator_grouping.java` and
`tests/layers/cst/kotlin/it_operator_grouping.kt` pin the CST nesting of
adjacent precedence pairs, the left associativity of Kotlin elvis,
infix, and range chains, and Kotlin statement-level assignment.

## Failure paths

Malformed or incomplete source tokens produce error nodes and recovery
diagnostics without panicking; deeply nested syntax respects parser
recursion limits and emits structured diagnostics rather than exhausting
the stack. Salsa cancellation unwinds cleanly out of parse queries
without corrupting cached syntax trees.
