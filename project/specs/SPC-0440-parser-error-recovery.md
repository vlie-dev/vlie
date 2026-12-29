---
id: SPC-0440
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-0402,
    REQ-1740,
    REQ-1741,
    REQ-1742,
    REQ-1743,
    REQ-1744,
    REQ-1745,
    REQ-1746,
    REQ-1755,
    REQ-7600,
    REQ-7601,
    REQ-8067,
    REQ-8071,
    REQ-8087,
    REQ-8088,
    REQ-8124,
    REQ-8125,
    REQ-8168,
    REQ-8174,
    REQ-8392,
    REQ-8398,
    REQ-8407,
    REQ-9010,
  ]
---

# Parser error recovery

## Status

| Aspect         | Current state                                                                                                                                                                                                                                        |
| -------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation | Lossless `ERROR`-node recovery, fuel/error/depth budgets, Java `ErrorFrontier` and `ResyncStops`, Java open-body recovery in full and diet mode (`REQ-9010`), Kotlin context/dedup recovery, and the lex/parse/HIR corpus panic gate are implemented |
| Owning crates  | `vlie-parser` (`crates/vlie-parser/src/parser/core.rs`, `java/recovery.rs`, `java/statements/01_public_api.rs`), `vlie-common` (`depth.rs`), `vlie-corpus`                                                                                           |
| Related specs  | `SPC-0190` (lossless CST invariants), `SPC-0400` (parsing pipeline), `SPC-0430` (parser), `SPC-0450` (TreeSink and lossless CST)                                                                                                                     |

## Scope

This specification defines how the Java and Kotlin parsers recover from
malformed input: the recovery hierarchy, loop and diagnostic budgets,
duplicate suppression, recovery diagnostics, and the corpus recovery
gate. Grammar rules belong to `SPC-0430`, and converting `Event::Error`
into ranged `Diagnostic` values belongs to `SPC-0450`.

## Boundary

Recovery surfaces in the parse result as `SyntaxKind::ERROR` CST nodes
and `Event::Error` diagnostics. The parser never inserts synthetic
tokens (`REQ-1740`): missing syntax emits an `Event::Error`
(`REQ-1741`), and unparseable tokens are wrapped in `ERROR` nodes
(`REQ-1742`). Avoiding synthetic tokens preserves the lossless
round-trip invariant (`SPC-0190`) and prevents editors, formatters, and
refactorings from observing nonexistent tokens; the trade-off is that
every typed-AST accessor and downstream stage (lowering, inference,
analysis) must handle structurally incomplete nodes with absent (`None`)
children. Recovery is deterministic: identical malformed input always
produces identical green trees and diagnostics (`REQ-0402`). Every
parser diagnostic code carries a clear, actionable message (`REQ-8088`).

A Kotlin parameter list has no parameter node, and a Java declaration no
declarator, where recovery consumed no token for one, so no later stage
finds an empty place to report at. A recovery step that skips any token
does nothing at the end of the input, which recovery past the recursion
budget can reach at once.

## Behavior

### Recovery hierarchy

| Level      | Strategy                                                                                     |
| ---------- | -------------------------------------------------------------------------------------------- |
| File       | Skip to the next top-level declaration start or `EOF`                                        |
| Member     | Skip to the next member start, `}`, or `EOF` (`REQ-8067`)                                    |
| Statement  | Skip to `;`, `}`, or a statement start without destroying surrounding structure (`REQ-8071`) |
| Expression | Pratt loop stops cleanly; a missing operand emits one error (`REQ-1755`)                     |

- **Java**: `parse_java`, `parse_java_module`, and `parse_java_raw`
  enable `ErrorFrontier` on `Parser` so one fault emits one diagnostic
  without cascading into unrelated code (`REQ-8087`). Loops call
  `java::recovery::resync_after_fault(p, stops)`
  (`crates/vlie-parser/src/parser/java/recovery.rs`) whenever
  `p.inside_fault` holds, skipping tokens without reporting further
  errors until a token in
  `ResyncStops::{TYPE_DECLARATIONS, BODY_OPEN, MEMBERS, STATEMENTS}` (or
  past `;`), and wrapping skipped tokens in one `ERROR` node.
- **Java member bodies (`REQ-9010`)**: A shared token scan finds the
  boundary for both `BLOCK` and `BLOCK_STUB` in methods, constructors
  (including compact record constructors), and initializers. An access
  modifier (`public`, `protected`, or `private`) outside nested
  statement or class blocks can end an open member body, including in an
  unfinished statement or array initializer. A closing parenthesis keeps
  any access modifier within its group in the body, so catch parameters
  and record patterns retain their modifier diagnostics. An unclosed
  group can still supply a recovery boundary. The prefix after
  `instanceof` belongs to the pattern. The boundary precedes any
  contiguous run of complete annotations and modifiers leading to that
  keyword so those tokens belong to the following member. The parser
  reports `JExpectedRBrace` at the access modifier. A modifier run
  without an access modifier is part of the body. The full parser treats
  the recovery boundary as the end of its token view while reading the
  body so statement and expression recovery cannot consume the next
  member. One pass over a body finds the boundary of every body nested
  in it.
- **Kotlin**: grammar rules set and restore `p.context_error_code`, emit
  single-token recovery via `error_and_bump_context_diagnostic`, or use
  local loop-skip helpers (for example, in lambda parameters and
  destructuring patterns). `Parser::context_kind`
  (`crates/vlie-parser/src/parser/core.rs`) asserts in debug builds if
  the context code is missing and supplies `KUnexpectedInDeclaration` as
  the release fallback (`REQ-7600`). A failed `kt_expect` emits a
  zero-width diagnostic at the preceding token’s end, before any
  intervening trivia, and leaves the current token for the enclosing
  rule (`REQ-1191`). Without a preceding token the point is at the
  current token’s start. The typealias parser also uses that start when
  `=` is absent, matching kotlinc. Recovery respects newline boundaries
  so malformed syntax does not swallow valid code across a line break
  (`REQ-8125`). An argument list with its `)` missing ends at a `;`, a
  `}`, the end of its string template, or a declaration on a line of its
  own, which is looked for before each argument, the first one included.
  A named function there is an argument when a `,` or a `)` of the list
  follows it, because kotlinc rejects only its name. A list that ends
  right after its `(` or a `,` holds an argument with a zero-width
  `ERROR` node there, as kotlinc counts one, so the call isn't missing
  the argument it was about to state. A parenthesized expression, an
  index, a collection literal and the condition of an `if` with no
  closer end at such a declaration too, and a modifier that opens it is
  no infix function name. A function or class parameter list ends at the
  same tokens and at a `{`, except that `val` and `var` start a
  parameter. So the declarations after an unclosed list keep their
  nodes. A `catch` header ends at a brace, the next clause or a
  declaration on a line of its own. It skips any other token found where
  its `(`, its parameter's `:` or its `)` is missing, unless the header
  can go on from that token, so no part of the parameter becomes a
  statement. A typealias with no `=` holds the tokens of the type after
  it, and those of the bounds a `where` gives it, in `ERROR` nodes that
  have no child node, so no type, parameter or name inside them is
  resolved. `val (a, b) name` is a destructuring declaration, not an
  extension property, because a receiver is one type. Speculative
  backtracking over soft keywords through `checkpoint` and `rollback`
  discards speculative events and restores error bookkeeping so it
  leaves no recovery diagnostic (`REQ-8124`).
- **Missing expressions and types (`REQ-7601`)**: a position that
  requires an expression or a type and finds none always reports it. No
  rule drops the failure, and an `ERROR` node never stands in a tree
  that carries no error. The report names what the position lacks, lies
  at the token in its place (or, for a Java operator with no operand,
  where javac has it), and consumes nothing, so the `)`, `;`, `}`, or
  declaration that follows closes the construct around it. A missing
  expression or Kotlin type leaves an empty `ERROR` node, and a missing
  Java type an empty slot.
  - Java positions go through `types::require_type`,
    `expressions::missing_expr`, and the driver's operand steps. A `}`,
    `)`, `]`, `,`, `;`, or `:` in the place of an expression is
    `J01008`; any other token is `J01029` or the construct's own code.
    `J01007` is a missing type. After the report the parser is inside
    the fault, so the loop around it resynchronizes with
    `resync_after_fault`.
  - Kotlin expressions go through the `RequireExpr` step of
    `kotlin/driver/` or `parse_required_expr`, and types through
    `types::expect_type` (`K01010`) or `types::require_type`, which
    takes the code of a position with its own. Type arguments
    (`K01030`), supertypes (`K01033`), `where` bounds (`K01047`), the
    `catch` parameter (`K01044`), function type parameters (`K01058`),
    the right side of `&` (`K01059`), casts (`K01053`), type checks
    (`K01052`), `when` conditions (`K01046`) and entry bodies
    (`K01025`), `if` branches (`K01039`), loop bodies (`K01040`,
    `K01041`, `K01042`), the iterable of a `for` (`K01034`), and
    interpolations (`K01037`) have one. A named function, a `val`, or
    another declaration on a line of its own is not the expression that
    the line before it lacks. An empty statement is a loop's body. A
    `do` whose body no `while` follows ends there with `K01011`.
  - Tokens of a Kotlin list that belong to no element (`f(1 2)`,
    `x[0 1]`, `List<A B>`) report the list's code at the first of them.
    An argument list reads on from that token as an argument; the others
    skip to their next `,` or their end with `Parser::skip_unexpected`.
- **New syntax error codes (`REQ-8168`)**: each syntax error pairs with
  `ERROR`-node wrapping and/or context-appropriate synchronization
  (newline-aware in Kotlin); Vlie never inserts synthetic tokens
  (`REQ-1740`).
- **Bounded skip primitive**:
  `Parser::skip_to_recovery_point(at_recovery_point)` and
  `Parser::skip_into_error(node, at_recovery_point)` (`core.rs`) skip
  tokens until the predicate holds, the file ends, or
  `MAX_RECOVERY_TOKENS = 50` tokens are skipped, wrap the skipped tokens
  in one `ERROR` node, and report nothing (`REQ-1742`, `REQ-1743`). Both
  return `SkipEnd::RecoveryPoint` or `SkipEnd::Budget`. A stop at the
  budget sets silent recovery: the tokens left belong to the same fault,
  so no parser error is emitted for them until the parser bumps a `;`,
  `{`, or `}` or another skip reaches its recovery point, and one fault
  yields one diagnostic however long it runs (`REQ-8087`).
  `Parser::skip_unexpected(kind, at_recovery_point)` reports `kind` at
  the first token first, and repeats the skip after a budget stop, so
  the list it recovers finds its end. Every list, constraint,
  type-argument, index, lambda-parameter, destructuring, import,
  record-component, annotation-argument, `for`, case-label, `package`
  with no name, module-info `import`, module-body, trailing
  module-descriptor, statement-position `package`, missing Kotlin
  statement separator, string interpolation, and `contract [...]` skip,
  and `java::recovery::resync_after_fault`, runs through them. Where the
  end of the fault is known to be near (the `}` of an interpolation, or
  the `]`, brace, `=`, or `;` that ends a `contract` clause), the rule
  repeats the skip after a budget stop, so the tokens left go into
  further `ERROR` nodes and the code after them keeps its structure.
  Single-token recoveries (`error_and_bump_*`) wrap the token in an
  `ERROR` node.

### Budgets and safety guards

| Budget / guard  | Value                                                       | Enforcement point                                                                                                                                                                                                                                                                          |
| --------------- | ----------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Fuel            | `DEFAULT_FUEL = 256` calls to `current` between fuel resets | `Parser::current` returns `EOF` at zero fuel (`REQ-1744`); `bump` / `refuel` reset it; a completed Pratt expression that advanced the token position calls `refuel`                                                                                                                        |
| Errors per file | `MAX_ERRORS_PER_FILE = 100`                                 | Checked in every `Parser` error emitter (`errors_closed`); parsing completes without further errors (`REQ-1745`)                                                                                                                                                                           |
| Recursion depth | `vlie_common::depth::MAX_DEPTH = 2_000`                     | The parser's explicit heap-backed drivers, and the Java rules for type bodies and annotation arguments, hold a thread-local `depth::enter` guard per nesting level. `Parser::depth_exceeded` emits `JInternalLimit` / `KInternalLimit` and wraps up to `;` or closing delimiter in `ERROR` |
| Recovery skip   | `MAX_RECOVERY_TOKENS = 50`                                  | `Parser::skip_to_recovery_point` stops a skip at the budget and reports `SkipEnd::Budget` (`REQ-1743`)                                                                                                                                                                                     |

After `parse_compilation_unit`, `parse_module_file`, or
`parse_source_file` finishes, `parse_java`, `parse_java_module`,
`parse_kotlin`, and `parse_kotlin_script` check
`p.has_remaining_tokens`, call `p.refuel`, and wrap any leftover tokens
in `ERROR` nodes so fuel exhaustion never drops input bytes.

### Duplicate suppression

- **`last_error_offset`**: `push_error_event` and
  `error_and_bump_found_at` suppress additional diagnostics at the same
  token byte offset so repeated `kt_expect` failures on one token report
  once (`REQ-1746`).
- **`premature_eof_emitted`**: limits `JPrematureEOF` (and Kotlin EOF
  block-close errors) to at most once per file (`REQ-4153`).
- **Java `ErrorFrontier`**: records the furthest fault anchor,
  `error_end`, and sorted lexer faults (`LexerFault`), suppressing
  downstream parser errors anchored at or before the frontier or inside
  lexer-faulted tokens.

### Core recovery diagnostics

| Code   | Name                             | Trigger                                                                                            | Req      |
| ------ | -------------------------------- | -------------------------------------------------------------------------------------------------- | -------- |
| J01053 | `JPrematureEOF`                  | EOF while more tokens were expected; at most once per file                                         | REQ-4153 |
| J01027 | `JUnexpectedInDeclaration`       | Token cannot start a declaration at file scope, or missing/malformed `module` keyword after `open` | REQ-4127 |
| J01033 | `JUnexpectedInClassBody`         | Token cannot start a class member                                                                  | REQ-4133 |
| J01028 | `JUnexpectedInStatement`         | Token cannot start a statement                                                                     | REQ-4128 |
| J01029 | `JUnexpectedInExpression`        | Invalid expression start or missing reference suffix                                               | REQ-4129 |
| K01020 | `KUnexpectedInDeclaration`       | Token cannot start a Kotlin declaration                                                            | REQ-5570 |
| K01045 | `KUnexpectedInPrimaryExpression` | Token cannot start a Kotlin primary expression                                                     | REQ-5595 |
| K01003 | `KExpectedRBrace`                | Expected `}` to close a block                                                                      | REQ-5553 |

### Corpus recovery gate

`cargo xtask corpus check` (`mise run corpus-check`) fails whenever any
corpus file panics, a check unit fails (including a unit whose CST holds
an `ERROR` node with no lexer or parser error to explain it and no
blanket allowlist entry), a file cannot be read, a Java file `javac`
accepts in parse-only mode carries a lexer or parser error that the
allowlist does not list, or HIR lowering panics, breaks an arena
invariant, or produces an unexpected `Expr::Missing` not mapped to a CST
`ERROR` node (`crates/vlie-corpus/src/corpus/check/mod.rs:163-187`,
`REQ-8392`, `REQ-8078`, `REQ-8122`).

Upstream repositories fetched by `cargo xtask corpus download`
(`crates/vlie-corpus/src/corpus/mod.rs:96-155`):

| Language | Repository                  | Pinned ref                                 | Paths                                                                                                                |
| -------- | --------------------------- | ------------------------------------------ | -------------------------------------------------------------------------------------------------------------------- |
| Java     | openjdk/jdk                 | `db008b3396628199168463ea44de5402b936736e` | `test/langtools/tools/javac`, `test/langtools/jdk`, `test/jdk/java`, `test/jdk/sun`, `test/jdk/com`, `test/lib-test` |
| Java     | junit-team/junit5           | `r5.11.0`                                  | `jupiter-tests/src/test/java`, `documentation/src/test/java`                                                         |
| Java     | google/guava                | `v33.2.0`                                  | `guava-tests/test`                                                                                                   |
| Java     | spring-projects/spring-boot | `v3.3.0`                                   | `spring-boot-project/spring-boot/src/test/java`, `spring-boot-project/spring-boot-autoconfigure/src/test/java`       |
| Kotlin   | Upstream Kotlin compiler    | `v2.4.0`                                   | `compiler/testData`                                                                                                  |

The real-world projects under `tests/check-corpus/` run through
`vlie check` against per-project baselines as a separate false-positive
gate, outside this recovery gate. In `vlie-corpus`, `catch_unwind` wraps
lexing, parsing, and HIR `function_body` lowering
(`crates/vlie-corpus/src/corpus/check/hir.rs:62`).

## Failure paths

Malformed or incomplete source tokens produce error nodes and recovery
diagnostics without panicking; deeply nested syntax respects parser
recursion limits and emits structured diagnostics rather than exhausting
the stack. Salsa cancellation unwinds cleanly out of parse queries
without corrupting cached syntax trees.
