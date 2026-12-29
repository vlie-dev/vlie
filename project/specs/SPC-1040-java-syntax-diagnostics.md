---
id: SPC-1040
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-6873,
    REQ-5712,
    REQ-4101,
    REQ-4102,
    REQ-4103,
    REQ-4104,
    REQ-4105,
    REQ-4106,
    REQ-4107,
    REQ-4108,
    REQ-4109,
    REQ-4110,
    REQ-4111,
    REQ-4112,
    REQ-4115,
    REQ-4116,
    REQ-4117,
    REQ-4118,
    REQ-4119,
    REQ-4120,
    REQ-4121,
    REQ-4122,
    REQ-4123,
    REQ-4124,
    REQ-4125,
    REQ-6837,
    REQ-4126,
    REQ-4127,
    REQ-4128,
    REQ-4129,
    REQ-4130,
    REQ-4131,
    REQ-4132,
    REQ-4133,
    REQ-4134,
    REQ-4135,
    REQ-4136,
    REQ-4137,
    REQ-4138,
    REQ-4139,
    REQ-4140,
    REQ-4141,
    REQ-4142,
    REQ-4143,
    REQ-4144,
    REQ-4145,
    REQ-4146,
    REQ-4147,
    REQ-4148,
    REQ-4149,
    REQ-4150,
    REQ-4151,
    REQ-4152,
    REQ-4153,
    REQ-4154,
    REQ-4156,
    REQ-4157,
    REQ-4158,
    REQ-4159,
    REQ-4160,
    REQ-4161,
    REQ-4162,
    REQ-4163,
    REQ-4164,
    REQ-4165,
    REQ-4166,
    REQ-4168,
    REQ-4169,
    REQ-4170,
    REQ-4171,
    REQ-4172,
    REQ-5418,
    REQ-4175,
    REQ-4176,
    REQ-4177,
    REQ-4178,
    REQ-4179,
    REQ-4180,
    REQ-4181,
    REQ-4182,
    REQ-4183,
    REQ-4184,
    REQ-4185,
    REQ-4186,
    REQ-4187,
    REQ-4188,
    REQ-4189,
    REQ-4190,
    REQ-4191,
    REQ-4192,
    REQ-4193,
    REQ-4194,
    REQ-4195,
    REQ-4197,
    REQ-4198,
    REQ-5319,
    REQ-5320,
    REQ-5321,
    REQ-5322,
    REQ-5323,
    REQ-5324,
    REQ-5325,
    REQ-5326,
    REQ-5358,
    REQ-4196,
    REQ-4213,
    REQ-6800,
    REQ-6801,
    REQ-6802,
    REQ-6803,
    REQ-6815,
  ]
---

# Java syntax diagnostics (theme 01)

## Status

| Field                         | Value                                                                                                                                                                                                                                                                                                                                                                                        |
| ----------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implemented codes (`kind.rs`) | **101** descriptors (**100** `Error`, **1** `Warning`): `J01001`–`J01107` excluding 6 permanent sequence holes (`J01013`, `J01014`, `J01055`, `J01067`, `J01074`, `J01096`)                                                                                                                                                                                                                  |
| Unassigned sequence holes     | `J01013`, `J01014`, `J01055`, `J01067`, `J01074`, `J01096`                                                                                                                                                                                                                                                                                                                                   |
| Emitting crates               | `vlie-parser` (lexer for `J01102`, parser for `J01001`–`J01064`, `J01069`–`J01071`, `J01073`, `J01076`, `J01083`, `J01099`–`J01100`, CST validator for `J01025`, `J01065`–`J01068`, `J01072`, `J01075`, `J01077`–`J01082`, `J01084`–`J01095`, `J01101`, `J01103`–`J01104`, `J01106`, and `queries.rs` for `J01098`), `vlie-infer` (`J01072`, `J01105`, `J01107`), `vlie-analysis` (`J01097`) |

All 101 descriptors in theme `01` have `Counterpart::Javac` mappings in
`crates/vlie-common/src/diagnostics/kind.rs`, requirements in force, and
gold fixtures under `tests/diagnostics/java/01-syntax/`.

## Scope

Theme `01` covers Java syntactic diagnostics raised while building or
validating the lossless CST: missing tokens (expected), tokens that
cannot begin or continue a construct (unexpected or illegal start),
malformed syntactic constructs, and premature end of file. It defines
101 implemented codes (`J01001`–`J01107`, excluding the 6 unassigned
sequence holes `J01013`, `J01014`, `J01055`, `J01067`, `J01074`, and
`J01096`). The whole-catalog contract lives in `SPC-1000`.

## Boundary

- **Parser model by-products**: Codes `J01001`–`J01064`,
  `J01069`–`J01071`, `J01073`, `J01076`, `J01083`, `J01099`, and
  `J01100` are emitted during parsing and carried in
  `parser_diagnostics` (the `full_cst` output) so the error frontier
  orders them with surrounding syntax errors. Missing-token diagnostics
  use a distinct code per missing construct rather than one generic
  `ExpectedToken` code with an argument, so users can identify and
  toggle each condition independently (`REQ-9205`), and live in the
  parser rather than the CST validator because the CST records only what
  the parser read, never what a production required.
- **Lexer, CST validator, inference, and semantic codes**: `J01102` is
  emitted by the lexer (`vlie-parser/src/lexer/java/mod.rs`); `J01025`
  (interface fields), `J01065`–`J01068`, `J01072` (type positions),
  `J01075`, `J01077`–`J01082`, `J01084`–`J01095`, `J01101`,
  `J01103`–`J01104`, and `J01106` are checked by CST validator passes
  over the recovered tree; `J01072` (void operands/arguments), `J01105`,
  and `J01107` are emitted by type inference (`vlie-infer`); and
  `J01097` is emitted by semantic analysis
  (`vlie-analysis/src/semantic/java/context.rs`) because it checks
  against the declaring class.
- **Related themes**: Well-formed but illegal `var` usage belongs to
  theme `02` (`SPC-1060`); `break`, `continue`, and `yield` misuse
  inside switch expressions belongs to theme `19` (`SPC-1340`);
  annotated record patterns belong to theme `15` (`J15038`, `SPC-1320`).
- **Severities**: Every code in theme `01` has default severity `Error`
  except `J01098` (`level = Warning`, `lint = "always"`,
  `stage = Parser`). `syntax_diagnostics`
  (`crates/vlie-parser/src/queries.rs`) rewrites `J01083`'s extraneous
  semicolon before an import into `J01098` below Java 21; a file whose
  only parse finding is that semicolon counts as parsed so later stages
  run.
- **Stage gating (`SPC-0240`)**: Every parser and syntax-analysis code
  of theme `01` except `J01065`, `J01072`, `J01101`, `J01105`, and
  `J01107` belongs to `javac`'s lexer or parser stage, so an `Error`
  halts attribution and keeps only lexer and parser findings. `J01065`,
  `J01072` (except `void[]`, which `javac`'s parser rejects at `[`),
  `J01101`, `J01105`, and `J01107` are attribution-stage checks hidden
  by a failed parse. `J01078`, `J01080`, and `J01082` are syntax errors
  checked after their construct is read (so an inner syntax error hides
  them), whereas `J01068` is an ordinary parser error never hidden that
  way.
- **Recorded positions (`REQ-5353`)**: A code whose range covers a
  construct that does not hold `javac`'s reported position records that
  position in `Diagnostic::reported_at`. `javac`'s `accept` reports an
  expected token at the end of the preceding token, recorded by
  `J01005`, `J01006` (on a type declaration's name), `J01007` (in a
  parameter or `throws` clause), `J01035` (before `)`), `J01036`,
  `J01039`, `J01045` (after a primitive type), `J01048`, `J01049` (on an
  operator), `J01061`, and `J01040` (after a name). `J01018`, `J01024`,
  and `J01028` cover a `@` with no name and record its end; `J01041`,
  `J01047`, `J01050`–`J01052`, `J01056`, `J01058`, `J01059`, and
  `J01063` cover an annotation where a type or expression belongs and
  record the token after it. Because `javac` reads parentheses as an
  expression when an operand of `&` is not a type, `J01063` records the
  end of `)`; `J01017` after `,` records the end of `,`. A `(` opens a
  lambda only when `javac`'s `analyzeParens` reads one from the tokens
  inside, so `(123) ->`, `("x") ->`, and `(x + 1) ->` are parenthesized
  expressions and the following `->` triggers `J01001` at the end of `)`
  (`REQ-6802`). `J01040` after a primitive keyword records the keyword's
  start, `J01027` on `open` records the next token (where `javac`
  expects `module`), and `J01054` and `J01094` record the end of the
  name. `J01079`, `J01086`, `J01088`, `J01089`, and `J01092` record the
  token after their construct, `J01090` records the end of the created
  type, and `J01084` and `J01085` cover the trailing brackets after the
  name. An identifier after a field's complete declarator reports
  `J01001` for the missing `;` and reads the identifier as the next
  member's type rather than emitting `J01049`.
- **Parser helpers**: `expect_diagnostic(TOKEN, Kind)` fires when the
  current token is not the expected one; at EOF it replaces the
  production's code with `J01053 PrematureEOF` once per file
  (`premature_eof_emitted`), so unwinding every open production at EOF
  does not cascade duplicate errors. `error_diagnostic(Kind)` records a
  diagnostic without consuming; `error_and_bump_diagnostic(Kind)`
  records a diagnostic, wraps the token in an `ERROR` node, and consumes
  it.
- **Splitting `javac` umbrella keys**: Vlie intentionally splits
  `javac`'s umbrella syntax keys (`illegal.start.of.type`,
  `illegal.start.of.expr`, `expected`) into per-context codes
  (`J01027`–`J01052`, `J01056`–`J01063`) rather than mirroring `javac`
  1:1, because finer-grained codes enable sharper, condition- and
  context-specific diagnostics and fixes. As a trade-off, multiple Vlie
  codes map many-to-one onto a single `javac` umbrella key in
  `Counterpart::Javac`, so oracle pairing relies on many-to-one key
  mapping rather than 1:1 code identity. Collapse a split if a
  downstream consumer requires strict 1:1 mapping from Vlie codes to
  `javac` keys, or if the parser cannot reliably distinguish two split
  sibling conditions at the site, causing fixtures to fire the wrong
  sibling code.

## Behaviour

### Expected-token codes (parser)

| Code     | Name                      | Fires when                                                                                                                                                                                                                                                | javac ref                                                                                                                  | Req                |
| -------- | ------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------- | ------------------ |
| `J01001` | ExpectedSemicolon         | at a local-variable declaration, expression statement, `import`/`package`, or module directive terminator, `expect_diagnostic(SEMICOLON, ..)` sees no `;`                                                                                                 | `compiler.err.expected`                                                                                                    | REQ-4101           |
| `J01002` | ExpectedRParen            | after an `if`/`while`/`for`/`switch` header, parameter list, cast, call arguments, record header, try resource list, or annotation arguments, no `)`                                                                                                      | `compiler.err.expected`, `compiler.err.expected2`, `compiler.err.expected3`                                                | REQ-4102           |
| `J01003` | ExpectedRBracket          | after an array dimension or index expression with no `]`, or after `[` in a parameterized type qualifier with a nonempty dimension                                                                                                                        | `compiler.err.expected`                                                                                                    | REQ-4103           |
| `J01004` | ExpectedRBrace            | after a block, class, enum, or record body loop, no `}`                                                                                                                                                                                                   | `compiler.err.expected`, `compiler.err.premature.eof`, `compiler.err.illegal.start.of.expr`                                | REQ-4104           |
| `J01005` | ExpectedComma             | in an argument list, array initializer, or enumeration, another element starts where `,` is required                                                                                                                                                      | `compiler.err.expected`, `compiler.err.expected2`, `compiler.err.expected3`, `compiler.err.class.method.or.field.expected` | REQ-4105           |
| `J01006` | ExpectedIdent             | `parse_name` / `expect_diagnostic(IDENT, ..)` finds no `IDENT`; in a module's `provides` directive javac names the missing `with` instead                                                                                                                 | `compiler.err.expected`, `compiler.err.enum.constant.expected`, `compiler.err.premature.eof`, `compiler.err.expected.str`  | REQ-4106           |
| `J01007` | ExpectedType              | `parse_type` returns `None` at a field, parameter, cast, `extends`, or pattern position (including after pattern annotations or `final`)                                                                                                                  | `compiler.err.expected`, `compiler.err.illegal.start.of.expr`, `compiler.err.illegal.start.of.type`                        | REQ-4107           |
| `J01008` | ExpectedExpr              | A required expression is missing before a closing delimiter (`;`, `,`, `)`, or `}`), including a variable initializer, an assignment right-hand side, or an annotation element after a trailing comma. A variable initializer can also be missing at EOF. | `compiler.err.illegal.start.of.expr`, `compiler.err.premature.eof`                                                         | REQ-4108           |
| `J01009` | ExpectedColon             | a conditional expression's true branch is followed by a token other than `:`                                                                                                                                                                              | `compiler.err.expected`                                                                                                    | REQ-4109           |
| `J01010` | ExpectedArrow             | a `case` value list is followed by neither `->` nor `:`                                                                                                                                                                                                   | `compiler.err.expected2`, `compiler.err.not.stmt`                                                                          | REQ-4110           |
| `J01011` | ExpectedExtendsImplements | `parse_type` returns `None` after `extends`/`implements`                                                                                                                                                                                                  | `compiler.err.illegal.start.of.type`                                                                                       | REQ-4111           |
| `J01012` | ExpectedIn                | an enhanced `for` loop variable is followed by a token other than `:`                                                                                                                                                                                     | `compiler.err.expected`                                                                                                    | REQ-4112           |
| `J01015` | ExpectedDot               | a qualified-name identifier is followed by another identifier                                                                                                                                                                                             | `compiler.err.expected`                                                                                                    | REQ-4115           |
| `J01016` | ExpectedQualifiedName     | after `import`/`package`, `parse_name_ref` cannot read an initial identifier                                                                                                                                                                              | `compiler.err.expected`                                                                                                    | REQ-4116           |
| `J01017` | ExpectedLambdaParam       | a lambda `->` has no preceding `` or identifier-list parameter form                                                                                                                                                                                       | `compiler.err.expected`, `compiler.err.illegal.start.of.expr`                                                              | REQ-4117           |
| `J01018` | ExpectedAnnotationName    | `@` is followed by EOF or a token that cannot start an identifier                                                                                                                                                                                         | `compiler.err.expected`                                                                                                    | REQ-4118           |
| `J01019` | ExpectedMemberName        | in the class-body member loop, `parse_name(.., JExpectedMemberName)` finds a token that cannot name a recognized member, or a name followed by `{` outside a record's body                                                                                | `compiler.err.expected`                                                                                                    | REQ-4119, REQ-6815 |
| `J01020` | ExpectedModuleDirective   | in the module-body loop (`module_info.rs`), the token is none of the directive keywords                                                                                                                                                                   | `compiler.err.invalid.module.directive`                                                                                    | REQ-4120           |
| `J01021` | ExpectedLBrace            | a type, method, or block production sees no `{`, or, from the CST validator (`analysis/java/version_gates.rs`), a `permits` clause at a release that reads no clause                                                                                      | `compiler.err.expected`, `compiler.err.class.method.or.field.expected`                                                     | REQ-4121           |
| `J01022` | ExpectedLParen            | a control-statement keyword is not followed by `(`; or a member with a `void` result or type parameters has a token other than `(` after its name, reported at that token, ending the member                                                              | `compiler.err.expected`                                                                                                    | REQ-4122, REQ-6800 |
| `J01023` | ExpectedWhileKeyword      | a `do` body is followed by a token other than `while`                                                                                                                                                                                                     | `compiler.err.expected`, `compiler.err.illegal.start.of.expr`                                                              | REQ-4123           |
| `J01024` | ExpectedAt                | in a class body, `@` is followed by `(`, an integer literal, or an operator (such as `@(int)`, `@123`, or `@++`) rather than an annotation name, or an annotation-required position holds a token other than `@`                                          | `compiler.err.expected`, `compiler.err.dot.class.expected`                                                                 | REQ-4124           |
| `J01025` | ExpectedEq                | a declarator or for-init requiring `=` before the initializer holds another token, or an interface's field has no initializer (`analysis/java/type_decl.rs`)                                                                                              | `compiler.err.expected`                                                                                                    | REQ-4125, REQ-6837 |
| `J01026` | ExpectedGt                | a type-parameter list (`expect_diagnostic(GT, ..)`) or type-argument list (`error_diagnostic`) has no closing `>`                                                                                                                                         | `compiler.err.expected`, `compiler.err.expected2`, `compiler.err.class.method.or.field.expected`                           | REQ-4126           |
| `J01053` | PrematureEOF              | any `expect_diagnostic` reaches EOF with the expected token absent; emitted once, guarded by `premature_eof_emitted`                                                                                                                                      | `compiler.err.premature.eof`                                                                                               | REQ-4153           |
| `J01054` | MissingTypeInDeclaration  | in `03_local_variable_declaration.rs` or class-body parsing, after modifiers the token is `IDENT` (not `var`) and the next is `=`/`;`/`,`                                                                                                                 | `compiler.err.expected`                                                                                                    | REQ-4154           |
| `J01064` | YieldMissingValue         | in `parse_yield_stmt`, `expr_bp` returns `None` before the terminating `;`                                                                                                                                                                                | `compiler.err.illegal.start.of.expr`                                                                                       | REQ-4164           |

### Unexpected-token codes (parser)

Each code below fires when the named production cannot start or continue
its construct from the current token; unless stated, the parser calls
`error_and_bump_diagnostic`. Splitting javac's umbrella keys
(`illegal.start.of.type`, `illegal.start.of.expr`, `expected`) into
per-context codes is Vlie-specific.

| Code     | Name                          | Production and condition                                                                                                                                                           | javac ref                                                                                                                                                                              | Req      |
| -------- | ----------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | -------- |
| `J01027` | UnexpectedInDeclaration       | declaration dispatch: token starts no declaration form (`error_context_diagnostic` with this fallback), or `open` in `module_info.rs` is not followed by `module`                  | `compiler.err.statement.not.expected`, `compiler.err.class.method.or.field.expected`, `compiler.err.expected4`, `compiler.err.expected.module`, `compiler.err.expected.module.or.open` | REQ-4127 |
| `J01028` | UnexpectedInStatement         | statement dispatch: no statement form matches                                                                                                                                      | `compiler.err.expected`, `compiler.err.illegal.start.of.expr`                                                                                                                          | REQ-4128 |
| `J01029` | UnexpectedInExpression        | primary-expression dispatch finds a token that starts no expression, or a complete parameterized type operand has no method-reference suffix                                       | `compiler.err.illegal.start.of.expr`                                                                                                                                                   | REQ-4129 |
| `J01030` | UnexpectedInType              | type production: no type can start                                                                                                                                                 | `compiler.err.expected`, `compiler.err.illegal.start.of.type`                                                                                                                          | REQ-4130 |
| `J01031` | UnexpectedAfterCaseLabel      | switch label: after the value, neither `->`/`:` nor a statement start (`error_diagnostic`)                                                                                         | `compiler.err.illegal.start.of.expr`                                                                                                                                                   | REQ-4131 |
| `J01032` | UnexpectedColonInForEach      | for header committed to three clauses: `:` where `;` is required (`error_diagnostic`)                                                                                              | `compiler.err.expected`, `compiler.err.illegal.start.of.expr`                                                                                                                          | REQ-4132 |
| `J01033` | UnexpectedInClassBody         | class-body member loop (`04_class_body_and_members.rs`): token starts no member                                                                                                    | `compiler.err.illegal.start.of.type`                                                                                                                                                   | REQ-4133 |
| `J01034` | UnexpectedAfterMethodRef      | after `::`, neither identifier, `new`, nor type-argument start                                                                                                                     | `compiler.err.expected`                                                                                                                                                                | REQ-4134 |
| `J01035` | UnexpectedInAnnotationArg     | annotation argument: token cannot continue the element value                                                                                                                       | `compiler.err.expected`, `compiler.err.illegal.start.of.expr`                                                                                                                          | REQ-4135 |
| `J01036` | UnexpectedInImport            | import: token cannot continue the qualified path                                                                                                                                   | `compiler.err.expected`, `compiler.err.class.method.or.field.expected`                                                                                                                 | REQ-4136 |
| `J01037` | UnexpectedInRecordComponent   | record component (`06_record_components.rs`): token cannot continue a component                                                                                                    | `compiler.err.illegal.start.of.type`                                                                                                                                                   | REQ-4137 |
| `J01038` | UnexpectedInEnumBody          | enum body: before the `;` that ends the constants, an entry reads as a member (any token other than a name, `@`, or `<`), reported once per body and read whole (see `J01100`)     | `compiler.err.enum.constant.expected`                                                                                                                                                  | REQ-4138 |
| `J01039` | UnexpectedInModule            | module body: token cannot start a directive (bump-and-skip counterpart of `J01020`)                                                                                                | `compiler.err.expected`                                                                                                                                                                | REQ-4139 |
| `J01040` | UnexpectedInTypeParams        | type parameter (`02_type_parameters.rs`): token cannot begin a type parameter                                                                                                      | `compiler.err.expected`, `compiler.err.class.method.or.field.expected`                                                                                                                 | REQ-4140 |
| `J01041` | UnexpectedInRecordBody        | record-body member loop: token starts no member                                                                                                                                    | `compiler.err.illegal.start.of.type`                                                                                                                                                   | REQ-4141 |
| `J01042` | UnexpectedInSwitchBody        | switch body: neither a `case`/`default` label nor a statement, or a switch rule whose body is a statement other than a block, expression, or `throw` (such as `case 0 -> if (c);`) | `compiler.err.expected3`, `compiler.err.switch.case.unexpected.statement`                                                                                                              | REQ-4142 |
| `J01043` | UnexpectedInReturnStatement   | after `return`, expression parsing fails and the token is not `;`/`}`/EOF                                                                                                          | `compiler.err.illegal.start.of.expr`                                                                                                                                                   | REQ-4143 |
| `J01044` | UnexpectedInThrowStatement    | after `throw`, expression parsing fails and the token is not `;`/EOF                                                                                                               | `compiler.err.illegal.start.of.expr`                                                                                                                                                   | REQ-4144 |
| `J01045` | UnexpectedInParameterList     | parameter list (`05_parameter_lists.rs`): token cannot continue a parameter                                                                                                        | `compiler.err.expected`, `compiler.err.illegal.start.of.type`                                                                                                                          | REQ-4145 |
| `J01046` | UnexpectedInAssertStatement   | after `assert`, expression parsing fails and the token is not `:`/`;`/EOF                                                                                                          | `compiler.err.illegal.start.of.expr`                                                                                                                                                   | REQ-4146 |
| `J01047` | UnexpectedInTryBlock          | try-block statement loop: statement parsing fails                                                                                                                                  | `compiler.err.illegal.start.of.type`                                                                                                                                                   | REQ-4147 |
| `J01048` | UnexpectedInMethodDeclaration | method-body statement loop or header: unexpected token                                                                                                                             | `compiler.err.expected2`, `compiler.err.illegal.start.of.expr`, `compiler.err.illegal.start.of.type`, `compiler.err.premature.eof`                                                     | REQ-4148 |
| `J01049` | UnexpectedInFieldDeclaration  | field declaration: token cannot continue the declarator                                                                                                                            | `compiler.err.expected`, `compiler.err.illegal.start.of.type`                                                                                                                          | REQ-4149 |
| `J01050` | UnexpectedInIfBody            | after `if (condition)`, the body cannot be parsed                                                                                                                                  | `compiler.err.illegal.start.of.type`, `compiler.err.illegal.start.of.stmt`                                                                                                             | REQ-4150 |
| `J01051` | UnexpectedInWhileBody         | after `while (condition)`, the body cannot be parsed                                                                                                                               | `compiler.err.illegal.start.of.type`                                                                                                                                                   | REQ-4151 |
| `J01052` | UnexpectedInForBody           | after `for (...)`, the body cannot be parsed                                                                                                                                       | `compiler.err.illegal.start.of.type`                                                                                                                                                   | REQ-4152 |
| `J01056` | UnexpectedInTernaryExpression | conditional expression: the `?` or `:` branch fails                                                                                                                                | `compiler.err.illegal.start.of.expr`                                                                                                                                                   | REQ-4156 |
| `J01057` | UnexpectedInCastExpression    | cast: the operand or type inside parentheses fails                                                                                                                                 | `compiler.err.illegal.start.of.type`                                                                                                                                                   | REQ-4157 |
| `J01058` | UnexpectedInSwitchExpression  | switch-expression arrow body: statement or expression parsing fails                                                                                                                | `compiler.err.illegal.start.of.expr`                                                                                                                                                   | REQ-4158 |
| `J01059` | UnexpectedInPrimaryExpression | argument list or parenthesized expression: expression parsing fails                                                                                                                | `compiler.err.illegal.start.of.expr`                                                                                                                                                   | REQ-4159 |
| `J01060` | UnexpectedInTypeArgumentList  | type argument (`01_type_arguments.rs`): token cannot start a type argument                                                                                                         | `compiler.err.illegal.start.of.type`, `compiler.err.not.stmt`                                                                                                                          | REQ-4160 |
| `J01061` | UnexpectedInTypeParameterList | between type parameters: neither `,`, `>`, nor a parameter start                                                                                                                   | `compiler.err.expected`                                                                                                                                                                | REQ-4161 |
| `J01062` | UnexpectedInWildcardType      | wildcard: token where `?`, `extends`/`super`, or a bound type is required                                                                                                          | `compiler.err.expected`, `compiler.err.expected2`                                                                                                                                      | REQ-4162 |
| `J01063` | UnexpectedInIntersectionType  | after `&`, the token cannot start a type component                                                                                                                                 | `compiler.err.expected`, `compiler.err.illegal.start.of.expr`, `compiler.err.illegal.start.of.type`, `compiler.err.not.stmt`                                                           | REQ-4163 |

### Structural, lexer, and attribution syntax codes

| Code     | Name                                 | Emitting check and stage                                                                                     | Fires when                                                                                                                                                                                                                                                                                                                                                           | javac ref                                                                                                                                     | Req      |
| -------- | ------------------------------------ | ------------------------------------------------------------------------------------------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------- | -------- |
| `J01065` | MixedSwitchStyles                    | `MixedSwitchStyles` (`analysis/java/switch.rs`)                                                              | direct children of `SWITCH_BODY` include both a `SWITCH_CASE` (colon style) and a `SWITCH_RULE` (arrow style)                                                                                                                                                                                                                                                        | `compiler.err.switch.mixing.case.types`                                                                                                       | REQ-4165 |
| `J01066` | MixedLambdaParameterTypes            | `MixedLambdaParameterTypes` (`analysis/java/lambda.rs`)                                                      | each `PARAM` of `LAMBDA_EXPR` is classed `Var`, `Explicit`, or `Inferred`; the first sets the style, and a differing later parameter fires on the list                                                                                                                                                                                                               | `compiler.err.invalid.lambda.parameter.declaration`                                                                                           | REQ-4166 |
| `J01068` | TryWithoutCatchFinally               | `TryWithoutCatchFinally` (`analysis/java/try_catch.rs`)                                                      | `TryStmt` has no `catch_clauses`, no `finally_clause`, and no `resource_list`                                                                                                                                                                                                                                                                                        | `compiler.err.try.without.catch.finally.or.resource.decls`                                                                                    | REQ-4168 |
| `J01069` | CatchWithoutTry                      | parser (`statements/01_public_api.rs`)                                                                       | a statement starts with `catch`; reported at the keyword, and the clause reads whole into one `ERROR` node                                                                                                                                                                                                                                                           | `compiler.err.catch.without.try`                                                                                                              | REQ-4169 |
| `J01070` | FinallyWithoutTry                    | parser (`statements/01_public_api.rs`)                                                                       | a statement starts with `finally`; reported at the keyword, and the following block parses as a block                                                                                                                                                                                                                                                                | `compiler.err.finally.without.try`                                                                                                            | REQ-4170 |
| `J01071` | ElseWithoutIf                        | parser (`statements/01_public_api.rs`)                                                                       | a statement starts with `else` outside an `IfStmt`; reported at the keyword, and the following statement parses normally                                                                                                                                                                                                                                             | `compiler.err.else.without.if`                                                                                                                | REQ-4171 |
| `J01072` | VoidNotAllowedHere                   | `VoidNotAllowedHere` (`analysis/java/statement.rs`) and inference (`vlie-infer/src/walk/{flow,overload}.rs`) | `PRIMITIVE_TYPE` holding `VOID_KW` has a `LOCAL_VAR_DECL`, `FIELD_DECL`, `CAST_EXPR`, `PARAM`, or `ARRAY_TYPE` parent, or a `void` invocation is used as an operand or call argument                                                                                                                                                                                 | `compiler.err.void.not.allowed.here`, `compiler.err.expected`, `compiler.err.expected3`, `compiler.err.prob.found.req`                        | REQ-4172 |
| `J01073` | NotAStatement                        | parser (`parse_expr_stmt`)                                                                                   | an expression statement's expression is not `ASSIGN_EXPR`, `CALL_EXPR`, `NEW_EXPR`, `POSTFIX_EXPR`, or a `UNARY_EXPR` starting with `++`/`--`; reported over the expression before checking `;`; or a primitive or array type with no name after it stands as a statement or in a `for` initializer, which javac reads as an expression                              | `compiler.err.not.stmt`                                                                                                                       | REQ-5418 |
| `J01075` | StatementNotExpected                 | `TypeDeclInStatementPosition` (`analysis/java/statement.rs`)                                                 | a `CLASS_DECL`, `INTERFACE_DECL`, `ENUM_DECL`, or `RECORD_DECL` has an `IF_STMT`, `WHILE_STMT`, `DO_WHILE_STMT`, `FOR_STMT`, `FOR_EACH_STMT`, or `LABELED_STMT` parent (JLS §14.5)                                                                                                                                                                                   | `compiler.err.class.not.allowed`                                                                                                              | REQ-4175 |
| `J01076` | OrphanedCaseOrDefault                | parser (`statements/01_public_api.rs`)                                                                       | a statement starts with `case` or `default`; reported at the keyword. Among a block's statements, everything up to the block's closing brace reads as switch block statement groups in one `ERROR` node, as javac's `block()` reads it, and a `break` in them leaves a switch statement. Elsewhere, the label alone reads into the `ERROR` node                      | `compiler.err.orphaned`                                                                                                                       | REQ-4176 |
| `J01077` | VariableNotAllowed                   | CST validator (`analysis/java/statement.rs`)                                                                 | a local variable declaration is the direct body of an `if`, `else`, loop, or labeled statement rather than inside a block (JLS §14.4)                                                                                                                                                                                                                                | `compiler.err.variable.not.allowed`                                                                                                           | REQ-4177 |
| `J01078` | ArrayCreationDimensionAndInitializer | CST validator (`analysis/java/structure.rs`)                                                                 | an array creation specifies both a dimension size and an initializer (JLS §15.10.1)                                                                                                                                                                                                                                                                                  | `compiler.err.illegal.array.creation.both.dimension.and.initialization`                                                                       | REQ-4178 |
| `J01079` | ArrayDimensionMissing                | CST validator (`analysis/java/structure.rs`)                                                                 | an array creation gives neither a first dimension size nor an initializer (JLS §15.10.1)                                                                                                                                                                                                                                                                             | `compiler.err.array.dimension.missing`                                                                                                        | REQ-4179 |
| `J01080` | ArrayCreationWithDiamond             | CST validator (`analysis/java/structure.rs`)                                                                 | an array creation's element type uses diamond `<>` (JLS §15.10.1)                                                                                                                                                                                                                                                                                                    | `compiler.err.cannot.create.array.with.diamond`                                                                                               | REQ-4180 |
| `J01081` | DefaultLabelNotAllowed               | CST validator (`analysis/java/structure.rs`)                                                                 | `default` appears in a case label list other than `case null, default` (JLS §14.11.1)                                                                                                                                                                                                                                                                                | `compiler.err.default.label.not.allowed`                                                                                                      | REQ-4181 |
| `J01082` | GuardNotAllowed                      | CST validator (`analysis/java/structure.rs`)                                                                 | a `when` guard follows a case label that is not a pattern (JLS §14.11.1)                                                                                                                                                                                                                                                                                             | `compiler.err.guard.not.allowed`                                                                                                              | REQ-4182 |
| `J01083` | ExtraneousSemicolon                  | parser (`02_compilation_unit.rs`)                                                                            | a `;` stands before an import declaration at release 21+ (JLS §7.3)                                                                                                                                                                                                                                                                                                  | `compiler.err.extraneous.semicolon`                                                                                                           | REQ-4183 |
| `J01084` | VarargsAndOldArraySyntax             | CST validator (`analysis/java/structure.rs`)                                                                 | a variable-arity parameter has brackets after its name (JLS §8.4.1)                                                                                                                                                                                                                                                                                                  | `compiler.err.varargs.and.old.array.syntax`                                                                                                   | REQ-4184 |
| `J01085` | RecordComponentOldArraySyntax        | CST validator (`analysis/java/structure.rs`)                                                                 | a record component has brackets after its name (JLS §8.10.1)                                                                                                                                                                                                                                                                                                         | `compiler.err.record.component.and.old.array.syntax`                                                                                          | REQ-4185 |
| `J01086` | ReceiverArrayOrVarargs               | CST validator (`analysis/java/structure.rs`)                                                                 | a receiver parameter is declared as an array or variable arity (JLS §8.4)                                                                                                                                                                                                                                                                                            | `compiler.err.array.and.receiver`, `compiler.err.varargs.and.receiver`                                                                        | REQ-4186 |
| `J01087` | RestrictedTypeNotAllowed             | CST validator (`analysis/java/structure.rs`)                                                                 | a restricted identifier (`var`, `yield`, `record`, `sealed`, or `permits`) names a type, or `var` declares an array (JLS §3.9)                                                                                                                                                                                                                                       | `compiler.err.restricted.type.not.allowed`, `compiler.err.restricted.type.not.allowed.here`, `compiler.err.restricted.type.not.allowed.array` | REQ-4187 |
| `J01088` | AnnotationOnClassLiteral             | CST validator (`analysis/java/structure.rs`)                                                                 | the type of a class literal is annotated (JLS §15.8.2)                                                                                                                                                                                                                                                                                                               | `compiler.err.no.annotations.on.dot.class`                                                                                                    | REQ-4188 |
| `J01089` | DotClassExpected                     | CST validator (`analysis/java/structure.rs`)                                                                 | a primitive type or reference array type (`String[]`) stands where an expression is required, without `.class` (JLS §15.8.2, `REQ-4196`)                                                                                                                                                                                                                             | `compiler.err.dot.class.expected`                                                                                                             | REQ-4189 |
| `J01090` | CreationArgumentsExpected            | CST validator (`analysis/java/structure.rs`)                                                                 | `new T` has neither an argument list nor array dimensions (JLS §15.9)                                                                                                                                                                                                                                                                                                | `compiler.err.expected2`, `compiler.err.expected`                                                                                             | REQ-4190 |
| `J01091` | DimensionAfterEmptyBrackets          | CST validator (`analysis/java/structure.rs`)                                                                 | an array creation specifies a dimension size after an empty `[]` (JLS §15.10.1)                                                                                                                                                                                                                                                                                      | `compiler.err.expected`                                                                                                                       | REQ-4191 |
| `J01092` | TypeArgumentsWithoutQualifier        | CST validator (`analysis/java/structure.rs`)                                                                 | a method call with explicit type arguments has no qualifier (JLS §15.12)                                                                                                                                                                                                                                                                                             | `compiler.err.illegal.start.of.expr`                                                                                                          | REQ-4192 |
| `J01093` | NonSealedSpelling                    | CST validator (`analysis/java/structure.rs`)                                                                 | `non`, `-`, and `sealed` are separated by whitespace where `non-sealed` belongs (JLS §3.9)                                                                                                                                                                                                                                                                           | `compiler.err.class.method.or.field.expected`, `compiler.err.expected`                                                                        | REQ-4193 |
| `J01094` | UnnamedVariableWithoutInitializer    | CST validator (`analysis/java/structure.rs`)                                                                 | an unnamed local variable `_` has no initializer (JLS §14.4)                                                                                                                                                                                                                                                                                                         | `compiler.err.expected`                                                                                                                       | REQ-4194 |
| `J01095` | CompactSourceFileWithPackage         | CST validator (`analysis/java/structure.rs`)                                                                 | a compact source file declares a package (JLS §7.3)                                                                                                                                                                                                                                                                                                                  | `compiler.err.implicit.class.should.not.have.package.declaration`                                                                             | REQ-4195 |
| `J01097` | IncorrectReceiverType                | semantic analysis (`vlie-analysis/src/semantic/java/context.rs`)                                             | a receiver parameter's type is not the class declaring the method (JLS §8.4), recorded at javac's position for the type (an array's first dimension or a class type's last `.` or `<`, `REQ-4197`); a name qualified by another class reports `J07012`                                                                                                               | `compiler.err.incorrect.receiver.type`                                                                                                        | REQ-4197 |
| `J01098` | JExtraneousSemicolonBeforeImport     | `syntax_diagnostics` (`vlie-parser/src/queries.rs`, `Warning`, `lint = "always"`)                            | the `J01083` semicolon before an import when the target release is below Java 21                                                                                                                                                                                                                                                                                     | `compiler.warn.extraneous.semicolon`                                                                                                          | REQ-4198 |
| `J01099` | ThisAsIdentifier                     | parser (`08_helpers.rs`, `02_public_api.rs`)                                                                 | `this` stands where a declaration's name belongs outside a receiver parameter (JLS §8.4), or follows the `.` after an expression that is not a name, where javac reads it as the selected identifier rather than a qualified `this` (JLS §15.8.4); reported at `this`, which is read as the name                                                                     | `compiler.err.this.as.identifier`                                                                                                             | REQ-5319 |
| `J01100` | EnumConstantNotExpected              | parser (`07_enum_body.rs`)                                                                                   | after the `;` ending an enum's constants, an entry reads as a constant (a name other than the enum's followed by `(`, `{`, `,`, or `;`); reported once per body at the first such constant (JLS §8.9)                                                                                                                                                                | `compiler.err.enum.constant.not.expected`                                                                                                     | REQ-5320 |
| `J01101` | AnnotationValueMustBeNameValue       | CST validator (`analysis/java/structure.rs`), attribution stage                                              | an annotation with two or more elements has a bare value instead of `name = value` (JLS §9.7.1); reported at each element with a real source range, recorded at javac's value position (`REQ-5321`); empty recovery elements are covered by the syntax diagnostic                                                                                                    | `compiler.err.annotation.value.must.be.name.value`                                                                                            | REQ-5321 |
| `J01102` | IllegalDot                           | lexer (`lexer/java/mod.rs`)                                                                                  | two dots `..` that do not begin `...` (JLS §3.11); lexed as one lost token                                                                                                                                                                                                                                                                                           | `compiler.err.illegal.dot`                                                                                                                    | REQ-5322 |
| `J01103` | InvalidMethodDeclaration             | CST validator (`analysis/java/structure.rs`)                                                                 | a member written `name(...)` with no result type in a class, enum, or record whose name differs, or in an anonymous class or compact source file; reported at the name (JLS §8.4)                                                                                                                                                                                    | `compiler.err.invalid.meth.decl.ret.type.req`                                                                                                 | REQ-5323 |
| `J01104` | InvalidYield                         | CST validator (`analysis/java/structure.rs`)                                                                 | from release 14, an unqualified call of a method named `yield`, `yield(a, b)`, `yield`, or `yield(x)` in an expression (JLS §3.9); reported at `yield`                                                                                                                                                                                                               | `compiler.err.invalid.yield`                                                                                                                  | REQ-5324 |
| `J01105` | PatternExpected                      | inference (`vlie-infer/src/walk/kind_check.rs`), attribution stage                                           | a switch label's constant is a name resolving to a type, such as `case String:` (JLS §14.11.1); reported in place of `J08006`                                                                                                                                                                                                                                        | `compiler.err.pattern.expected`                                                                                                               | REQ-5325 |
| `J01106` | UnderscoreWithBrackets               | CST validator (`analysis/java/version_gates.rs`)                                                             | from release 22, array brackets follow the `_` declaring an unnamed variable, as `int[] _[]` (JLS §6.1)                                                                                                                                                                                                                                                              | `compiler.err.use.of.underscore.not.allowed.with.brackets`                                                                                    | REQ-5326 |
| `J01107` | IllegalParenthesizedExpression       | inference (`vlie-infer/src/context.rs`), attribution stage                                                   | a name in parentheses resolves to a type (`is_type_name`), as `(Integer).toString(1)` (JLS §15.8.5); `BodySourceMap::parenthesized` tracks parenthesized expressions; reported over the parenthesized form at `(` (parenthesized package names such as `(java).lang` are outside this check because inference does not record package resolutions for path prefixes) | `compiler.err.illegal.parenthesized.expression`                                                                                               | REQ-4213 |

### Messages

- `J01001`:
  `"A semicolon is required to end this statement. Add ';' after the expression."`
- `J01002`:
  `"A closing parenthesis ')' is required to close this '(' construct. Add ')'."`
- `J01003`:
  `"A closing bracket ']' is required to close the array dimension. Add ']' after the index expression."`
- `J01004`:
  `"A closing brace '}' is required to close this block. Add '}'."`
- `J01005`:
  `"A comma is required to separate elements in this list. Add ',' between the items."`
- `J01006`:
  `"An identifier (name) is required here. Provide a valid name."`
- `J01007`:
  `"A type name is required here (e.g. a class or interface name). Provide a valid type."`
- `J01008`:
  `"An expression is required here (e.g. a variable, literal, or method call). Provide a valid expression."`
- `J01009`:
  `"A colon ':' is required here (e.g. in a ternary expression or enhanced-for loop). Add ':'."`
- `J01010`:
  `"An arrow '->' is required here (e.g. in a lambda or switch rule). Add '->'."`
- `J01011`:
  `"The keyword 'extends' or 'implements' is required here after the class/interface name. Add the appropriate keyword and a type."`
- `J01012`:
  `"A colon ':' is required between the variable and the iterable in a for-each loop. Add ':'."`
- `J01015`:
  `"A dot '.' is required here to continue a qualified name or member access. Add '.'."`
- `J01016`:
  `"A qualified name (e.g. java.lang.String) is required here. Provide a valid name."`
- `J01017`:
  `"A lambda parameter (identifier or parameter list) is required here. Provide a valid lambda parameter."`
- `J01018`:
  `"An annotation name is required after '@'. Provide the name of the annotation type."`
- `J01019`:
  `"A member name is required here after '.'. Provide a valid field or method name."`
- `J01020`:
  `"A module directive (requires, exports, opens, uses, provides) is required here. Provide a valid directive."`
- `J01021`:
  `"An opening brace '{' is required here to start a block or body. Add '{'."`
- `J01022`: `"An opening parenthesis '(' is required here. Add '('."`
- `J01023`:
  `"The keyword 'while' is required here to close a do-while loop. Add 'while (...);'."`
- `J01024`:
  `"An '@' is required here to start an annotation. Add '@' followed by the annotation name."`
- `J01025`:
  `"An '=' is required here (e.g. in a variable declaration or annotation element). Add '='."`
- `J01026`:
  `"A closing '>' is required to close the type argument list. Add '>'."`
- `J01027`:
  `"This token cannot appear here in a declaration. Remove it or fix the surrounding declaration syntax."`
- `J01028`:
  `"This token cannot start or continue a statement here. Remove it or fix the surrounding statement syntax."`
- `J01029`:
  `"This token cannot appear in an expression here. Remove it or fix the expression syntax."`
- `J01030`:
  `"This token cannot appear in a type here. Remove it or provide a valid type."`
- `J01031`:
  `"This token is not valid after a case label. Add ':' or '->' and a statement or expression."`
- `J01032`:
  `"A ':' is not valid here in a for statement. Use '=', ';', or switch to a for-each loop."`
- `J01033`:
  `"This token cannot appear directly in a class body. Remove it or wrap it in a valid member declaration."`
- `J01034`:
  `"This token cannot appear after '::' in a method reference. Provide a valid method name."`
- `J01035`:
  `"This token cannot appear in an annotation argument. Provide a valid constant expression or annotation."`
- `J01036`:
  `"This token cannot appear in an import declaration. Fix the import path."`
- `J01037`:
  `"This token cannot appear in a record component. Provide a valid component type and name."`
- `J01038`:
  `"This token cannot appear directly in an enum body. Remove it or wrap it in a valid enum member."`
- `J01039`:
  `"This token cannot appear in a module declaration. Use a valid module directive."`
- `J01040`:
  `"This token cannot appear in a type parameter. Provide a valid type parameter (e.g. 'T extends Foo')."`
- `J01041`:
  `"This token cannot appear directly in a record body. Remove it or wrap it in a valid record member."`
- `J01042`:
  `"This token cannot appear directly in a switch body. Use 'case' or 'default' labels."`
- `J01043`:
  `"This token cannot appear in a return statement. Fix or remove the return expression."`
- `J01044`:
  `"This token cannot appear in a throw statement. Provide a valid throwable expression."`
- `J01045`:
  `"This token cannot appear in a parameter list. Provide valid parameter declarations."`
- `J01046`:
  `"This token cannot appear in an assert statement. Provide a valid boolean expression."`
- `J01047`:
  `"This token cannot appear directly in a try block. Use valid statements inside the try body."`
- `J01048`:
  `"This token cannot appear in a method declaration. Fix the return type, name, or parameter list."`
- `J01049`:
  `"This token cannot appear in a field declaration. Fix the field type, name, or initializer."`
- `J01050`:
  `"This token cannot appear as the body of an if statement. Provide a valid statement."`
- `J01051`:
  `"This token cannot appear as the body of a while loop. Provide a valid statement."`
- `J01052`:
  `"This token cannot appear as the body of a for loop. Provide a valid statement."`
- `J01053`:
  `"The file ended while the parser was still reading a construct. Complete or close the unfinished code."`
- `J01054`:
  `"A type is missing in this declaration. Provide a valid type before the variable or field name."`
- `J01056`:
  `"This token cannot appear in a ternary expression. Provide valid condition, then-value, and else-value."`
- `J01057`:
  `"This token cannot appear in a cast expression. Provide a valid type inside '(' ')'."`
- `J01058`:
  `"This token cannot appear in a switch expression. Use valid case rules or statements."`
- `J01059`:
  `"This token cannot start or continue a primary expression. Provide a valid literal, name, or parenthesized expression."`
- `J01060`:
  `"This token cannot appear in a type argument list. Provide valid type arguments inside '<' '>'."`
- `J01061`:
  `"This token cannot appear between type parameters. Provide valid type parameter declarations."`
- `J01062`:
  `"This token cannot appear in a wildcard type. Use '? extends T' or '? super T'."`
- `J01063`:
  `"This token cannot appear in an intersection type. Separate type bounds with '&'."`
- `J01064`:
  `"A 'yield' statement in a switch expression requires a value. Add an expression after 'yield'."`
- `J01065`:
  `"A switch block cannot mix ':' (traditional) and '->' (rule) styles. Use one style consistently."`
- `J01066`:
  `"A lambda parameter list cannot mix typed and untyped parameters. Either provide types for all parameters or omit types for all."`
- `J01068`:
  `"A 'try' block must have at least one 'catch' clause, a 'finally' clause, or a resource declaration. Add one."`
- `J01069`:
  `"A 'catch' block must follow a 'try' block. Add a matching 'try' or remove the 'catch'."`
- `J01070`:
  `"A 'finally' block must follow a 'try' block. Add a matching 'try' or remove the 'finally'."`
- `J01071`:
  `"An 'else' clause must follow an 'if' statement. Add a matching 'if' or remove the 'else'."`
- `J01072`:
  `"The type 'void' cannot be used in this position. Use a concrete type instead."`
- `J01073`:
  `"This expression cannot be used as a statement. Only assignments, calls, increments, decrements, object creations, and lambda calls are valid statements."`
- `J01075`:
  `"A type declaration is not allowed as the body of a control-flow statement. Wrap it in a block '{ ... }', or move it out."`
- `J01076`:
  `"A 'case' or 'default' label appears outside a 'switch' block. Move it inside a 'switch' or remove it."`
- `J01077`–`J01095` and `J01097`–`J01107`: each uses the message
  template in `crates/vlie-common/src/diagnostics/kind.rs` (for example,
  `J01077`'s
  `"A variable declaration is not allowed as the body of a control-flow statement. Wrap it in a block '{ ... }'."`);
  `J01087` interpolates the restricted identifier and `J01097`
  interpolates the declaring class.

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                              | What the fixture shows                                                                                                                                                                                                                                      |
| -------- | ------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J01001` | `local-variable-declaration`                           | a local variable declaration ends at `}` with no `;`                                                                                                                                                                                                        |
| `J01001` | `field-declaration`                                    | a field declaration ends at `}` with no `;`                                                                                                                                                                                                                 |
| `J01001` | `expression-statement`                                 | a method call statement ends at `}` with no `;`                                                                                                                                                                                                             |
| `J01001` | `package-declaration`                                  | a package declaration runs into `class` with no `;`                                                                                                                                                                                                         |
| `J01001` | `module-directive`                                     | a `requires` directive ends at the module's `}` with no `;`                                                                                                                                                                                                 |
| `J01001` | `next-token-on-a-later-line`                           | a field's initializer ends its line with no `;`, reported at the line's end, where javac reports it                                                                                                                                                         |
| `J01001` | `import-before-declaration`                            | an import's name is followed by a class, an annotated class or another import with no `;`, which read as declarations of their own                                                                                                                          |
| `J01001` | `annotation-after-import-name`                         | an import's name is followed by an annotation, which reads as the modifiers of a declaration                                                                                                                                                                |
| `J01001` | `parenthesized-operand-before-arrow`                   | a variable's initializer is a parenthesized literal, string or operator expression followed by `->`, which javac reads as no lambda                                                                                                                         |
| `J01001` | `annotated-type-in-statement`                          | near miss: a local, an enhanced `for` variable and a cast whose qualified, generic or array type carries annotations inside it, as `Outer<T>.@A Inner x`                                                                                                    |
| `J01001` | `incomplete-statement`                                 | a name alone on a line before a declaration, and an initializer with no `;`                                                                                                                                                                                 |
| `J01001` | `incomplete-declaration`                               | a field and local declarations cut short before their name or `;`; the declarations after them are checked                                                                                                                                                  |
| `J01001` | `checks-past-a-syntax-error`                           | a field without its `;` leaves the members after it to the declaration, type, annotation, exception and jump checks                                                                                                                                         |
| `J01002` | `parameter-list`                                       | a method parameter list runs into the body's `{`                                                                                                                                                                                                            |
| `J01002` | `if-condition`                                         | an `if` condition runs into the body's `{`                                                                                                                                                                                                                  |
| `J01002` | `parenthesized-expression`                             | a parenthesized expression ends at `;`                                                                                                                                                                                                                      |
| `J01002` | `parenthesized-primitive-class-literal`                | near miss: `(byte[].class == c)` and `(int.class == c)`, where `)` doesn't close the primitive type, are parenthesized class literals, not casts                                                                                                            |
| `J01002` | `call-arguments`                                       | a call's argument list ends at `;`                                                                                                                                                                                                                          |
| `J01002` | `record-header`                                        | a record header runs into the body's `{`                                                                                                                                                                                                                    |
| `J01002` | `try-resource-declarators`                             | a try resource declares a second variable after a comma, with an explicit type and with `var` at release 9, where a resource declares one variable (JLS 14.20.3)                                                                                            |
| `J01003` | `array-creation-dimension`                             | an array creation's dimension expression ends at `;`                                                                                                                                                                                                        |
| `J01003` | `array-index`                                          | an array access index ends at `;`                                                                                                                                                                                                                           |
| `J01003` | `nonempty-parameterized-type-dimension`                | a parameterized method-reference qualifier has an expression after its opening array bracket                                                                                                                                                                |
| `J01004` | `class-body-at-eof`                                    | the file ends inside a class body                                                                                                                                                                                                                           |
| `J01004` | `method-body-at-eof`                                   | the file ends inside a method body                                                                                                                                                                                                                          |
| `J01004` | `open-member-body-before-access-modifier`              | A member body lacks its closing brace before an access modifier. Vlie reports at the modifier and retains the member’s annotation and modifier prefix (`SPC-0440`). Javac can read an annotated member as a local declaration.                              |
| `J01004` | `file-ends-in-an-unclosed-comment`                     | a class body ends in a comment that is never closed, reported at the end of the file, where the comment ends                                                                                                                                                |
| `J01004` | `array-initializer`                                    | an array initializer ends at `;` instead of `}`                                                                                                                                                                                                             |
| `J01005` | `parameter-list`                                       | two parameters with no `,` between them                                                                                                                                                                                                                     |
| `J01005` | `array-initializer`                                    | array initializer elements with no `,` between them                                                                                                                                                                                                         |
| `J01005` | `call-arguments`                                       | two call arguments with no `,` between them                                                                                                                                                                                                                 |
| `J01005` | `incomplete-call`                                      | a call left open after a `,`, before a declaration on the next line                                                                                                                                                                                         |
| `J01006` | `number-as-class-name`                                 | a class named by an integer literal                                                                                                                                                                                                                         |
| `J01006` | `number-as-interface-name`                             | an interface named by an integer literal                                                                                                                                                                                                                    |
| `J01006` | `number-as-enum-name`                                  | an enum named by an integer literal                                                                                                                                                                                                                         |
| `J01006` | `provides-without-with`                                | a module's `provides` names its service and ends with no `with`, where javac expects `with`                                                                                                                                                                 |
| `J01006` | `member-select-without-name`                           | `next().;`, a member access with no name after its `.`, which reports no failed member lookup                                                                                                                                                               |
| `J01007` | `statement-starting-with-equals`                       | a statement that starts with `=`                                                                                                                                                                                                                            |
| `J01007` | `untyped-constructor-parameter`                        | a constructor parameter with a name and no type                                                                                                                                                                                                             |
| `J01007` | `empty-throws-clause`                                  | a `throws` clause with no type before the body                                                                                                                                                                                                              |
| `J01007` | `annotation-before-a-loop-or-label-body`               | an annotation where the body of a `do` or a label starts                                                                                                                                                                                                    |
| `J01008` | `empty-initializer`                                    | an empty field or local variable initializer, a missing initializer in a `for` header or a try resource, or an assignment operator with no right-hand side                                                                                                  |
| `J01008` | `missing-right-operand`                                | a binary `+` with no right operand before `;`                                                                                                                                                                                                               |
| `J01008` | `initializer-at-eof`                                   | the file ends after a field's `=`                                                                                                                                                                                                                           |
| `J01008` | `prefix-operator-without-operand`                      | a prefix `++`, `-` or `+` is followed by `)`, `;` or `,`, where its operand belongs                                                                                                                                                                         |
| `J01008` | `reported-at-the-token-after-the-second`               | `var a = 1, b = 1 + ) x;`, where the error at `)` hides `J02001`                                                                                                                                                                                            |
| `J01008` | `annotation-before-a-value`                            | an annotation before a literal or before `;`, where only a type may follow it                                                                                                                                                                               |
| `J01008` | `missing-argument`                                     | an argument is missing before `,` or `)`, or its left operand before an operator; the call keeps its number of arguments                                                                                                                                    |
| `J01008` | `missing-where-one-is-required`                        | each construct that takes an expression has none: a condition, a loop header, an `assert`, an index, an array element, a lambda body, a conditional's branch and a guard                                                                                    |
| `J01008` | `operand-missing-in-each-check`                        | a check whose operand the parser found missing, a mismatch, an annotation's value, a `switch` result or a thrown value, reports nothing about it                                                                                                            |
| `J01009` | `missing-conditional-colon`                            | a conditional expression's second operand is followed by a third with no `:`                                                                                                                                                                                |
| `J01010` | `statement-after-case-value`                           | a `case` value is followed by a statement with neither `:` nor `->`                                                                                                                                                                                         |
| `J01010` | `value-after-default`                                  | `default` in a switch expression is followed by a value with neither `:` nor `->`                                                                                                                                                                           |
| `J01010` | `guard-begins-with-parenthesized-expression`           | near miss: a `when` guard is `!(…)`, `(!(…))`, `(b)`, `(b) && …`, `(b) ? …` or a cast before `->` or `:`, read as no lambda                                                                                                                                 |
| `J01010` | `guard-holds-lambda-argument`                          | near miss: a `when` guard passes `x -> …` or `(x) -> …` as a method argument                                                                                                                                                                                |
| `J01010` | `guard-holds-typed-lambda`                             | near miss: a `when` guard holds ` -> …` or a lambda declaring its parameter types, in a cast or a conditional operand                                                                                                                                       |
| `J01010` | `guard-holds-lambda-in-nested-body`                    | near miss: a `when` guard holds `x -> …` in an array initializer, an anonymous class body, a lambda body or a switch body                                                                                                                                   |
| `J01011` | `empty-class-extends`                                  | a class `extends` clause with no type                                                                                                                                                                                                                       |
| `J01011` | `empty-implements`                                     | an `implements` clause with no type                                                                                                                                                                                                                         |
| `J01011` | `empty-interface-extends`                              | an interface `extends` clause with no type                                                                                                                                                                                                                  |
| `J01012` | `missing-for-each-colon`                               | an enhanced `for` variable is followed by the iterable with no `:`                                                                                                                                                                                          |
| `J01015` | `trailing-dot-in-import`                               | an import's name ends in `.` before `;`                                                                                                                                                                                                                     |
| `J01015` | `trailing-dot-in-package`                              | a package name ends in `.` before `;`                                                                                                                                                                                                                       |
| `J01016` | `empty-import`                                         | `import ;`                                                                                                                                                                                                                                                  |
| `J01016` | `empty-static-import`                                  | `import static ;`                                                                                                                                                                                                                                           |
| `J01016` | `number-in-static-import`                              | a static import whose name is an integer literal                                                                                                                                                                                                            |
| `J01016` | `empty-package`                                        | `package ;`                                                                                                                                                                                                                                                 |
| `J01016` | `number-in-package`                                    | a package declaration whose name is an integer literal                                                                                                                                                                                                      |
| `J01017` | `number-lambda-parameter`                              | a lambda whose parameter after a name and a `,` is an integer literal                                                                                                                                                                                       |
| `J01017` | `operator-lambda-parameter`                            | a lambda whose parameter after a name and a `,` is an operator                                                                                                                                                                                              |
| `J01018` | `at-before-closing-brace`                              | `@` at the end of a line, followed by the class body's `}`                                                                                                                                                                                                  |
| `J01018` | `at-before-literal`                                    | `@` at the end of a line, followed by `true`                                                                                                                                                                                                                |
| `J01019` | `missing-name-before-brace`                            | a member's type is followed by the class body's `}` with no name                                                                                                                                                                                            |
| `J01019` | `number-as-member-name`                                | a field named by an integer literal                                                                                                                                                                                                                         |
| `J01019` | `operator-as-member-name`                              | a field named by an operator                                                                                                                                                                                                                                |
| `J01019` | `type-before-body`                                     | a name followed by `{` in a class or an enum body, the class's own name included; near miss: a record's compact constructor                                                                                                                                 |
| `J01020` | `unknown-directive`                                    | a module body holds a word that is no directive keyword                                                                                                                                                                                                     |
| `J01021` | `class-body`                                           | a class header is followed by a member with no `{`                                                                                                                                                                                                          |
| `J01021` | `enum-body`                                            | an enum header is followed by its constants with no `{`                                                                                                                                                                                                     |
| `J01021` | `permits-without-a-sealing-modifier-below-release-17`  | a `permits` clause on a class or interface with neither `sealed` nor `non-sealed` at release 16                                                                                                                                                             |
| `J01022` | `if-without-parenthesis`                               | `if` is followed by its condition with no `(`                                                                                                                                                                                                               |
| `J01022` | `while-without-parenthesis`                            | `while` is followed by its condition with no `(`                                                                                                                                                                                                            |
| `J01022` | `switch-without-parenthesis`                           | `switch` is followed by its selector with no `(`                                                                                                                                                                                                            |
| `J01022` | `for-without-parenthesis`                              | `for` is followed by its header with no `(`                                                                                                                                                                                                                 |
| `J01022` | `method-name-without-parameter-list`                   | a member with a `void` result or type parameters has a `;`, `{`, `=` or other token after its name, or after the place of its missing name, where its `(` belongs                                                                                           |
| `J01023` | `parenthesis-after-do-body`                            | a `do` body is followed by a parenthesized condition with no `while`                                                                                                                                                                                        |
| `J01023` | `statement-after-do-body`                              | a `do` body is followed by an `if` statement                                                                                                                                                                                                                |
| `J01024` | `parenthesis-after-at`                                 | `@` is followed by `(`                                                                                                                                                                                                                                      |
| `J01024` | `number-after-at`                                      | `@` is followed by an integer literal                                                                                                                                                                                                                       |
| `J01024` | `operator-after-at`                                    | `@` is followed by an operator                                                                                                                                                                                                                              |
| `J01025` | `element-pair-without-equals`                          | an annotation's element name is followed by its value with no `=`                                                                                                                                                                                           |
| `J01025` | `interface-field-without-initializer`                  | an interface's or annotation interface's field declarator, the first, a later one or one with brackets after its name, ends at a `;` or `,` with no initializer, which the CST validator reports at that token (REQ-6837)                                   |
| `J01025` | `field-with-initializer-or-in-class`                   | near miss: interface and annotation interface fields with initializers, methods and elements, and fields without one in a class, nested in an interface or not                                                                                              |
| `J01026` | `unclosed-type-arguments`                              | a field type's type-argument list runs into the field name with no `>`                                                                                                                                                                                      |
| `J01026` | `unclosed-type-parameters`                             | a class's type-parameter list runs into a field with no `>`                                                                                                                                                                                                 |
| `J01027` | `statement-in-class-body`                              | a `return` or `break` statement directly in a class body                                                                                                                                                                                                    |
| `J01027` | `statement-at-top-level`                               | a `return` statement at the top level of a file                                                                                                                                                                                                             |
| `J01027` | `misspelled-class-keyword`                             | `clas Checks { }`, reported once, at `clas`, the rest of the declaration being the same fault                                                                                                                                                               |
| `J01027` | `annotations-at-end-of-input`                          | near miss: a file ends in annotations with no declaration, which javac 25 accepts                                                                                                                                                                           |
| `J01027` | `annotations-before-semicolon`                         | annotations at the top level are followed by `;`, so they modify no declaration; javac attributes none of them                                                                                                                                              |
| `J01028` | `bare-at-sign`                                         | a statement that starts with `@` and no annotation name                                                                                                                                                                                                     |
| `J01028` | `shift-operator`                                       | a statement that starts with `>>` or `>>>`                                                                                                                                                                                                                  |
| `J01028` | `static-local-type`                                    | a local record declaration that starts with `static`, which no block statement can (JLS 14.3)                                                                                                                                                               |
| `J01029` | `binary-operator-at-start`                             | an initializer that starts with a binary operator                                                                                                                                                                                                           |
| `J01029` | `nested-type-arguments-before-method-reference`        | near miss: a method reference whose qualifier ends in nested type arguments (`>>` or `>>>`) before `::`                                                                                                                                                     |
| `J01029` | `parameterized-type-without-reference`                 | a parameterized type with array dimensions stands in expression position without `::`                                                                                                                                                                       |
| `J01030` | `annotation-without-type-parameter`                    | a type-parameter list holding only an annotation                                                                                                                                                                                                            |
| `J01030` | `shift-operator-as-member-type`                        | a class member that starts with `>>`                                                                                                                                                                                                                        |
| `J01031` | `annotation-after-case-value`                          | a `case` value is followed by an annotation before `:`                                                                                                                                                                                                      |
| `J01031` | `operator-as-case-value`                               | a `case` label whose value is an operator                                                                                                                                                                                                                   |
| `J01032` | `colon-in-basic-for`                                   | a three-clause `for` header separates its condition and update with `:`                                                                                                                                                                                     |
| `J01033` | `number-in-class-body`                                 | an integer literal directly in a class body                                                                                                                                                                                                                 |
| `J01033` | `operator-in-class-body`                               | an operator directly in a class body                                                                                                                                                                                                                        |
| `J01034` | `nothing-after-double-colon`                           | a method reference ends at `::`                                                                                                                                                                                                                             |
| `J01034` | `number-after-double-colon`                            | a method reference names an integer literal after `::`                                                                                                                                                                                                      |
| `J01034` | `operator-after-double-colon`                          | a method reference names an operator after `::`                                                                                                                                                                                                             |
| `J01035` | `name-after-element-value`                             | an annotation argument's value is followed by a name                                                                                                                                                                                                        |
| `J01035` | `operator-as-element-value`                            | an annotation argument that is an operator                                                                                                                                                                                                                  |
| `J01036` | `number-in-import-path`                                | an integer literal as a segment of an import's name                                                                                                                                                                                                         |
| `J01036` | `stray-token-before-declaration`                       | an identifier after an import's name, with a `record` declaration after it, which reads as its own declaration                                                                                                                                              |
| `J01037` | `annotation-after-component-name`                      | a record component's name is followed by an annotation                                                                                                                                                                                                      |
| `J01037` | `number-as-component`                                  | an integer literal in place of a record component                                                                                                                                                                                                           |
| `J01038` | `number-as-first-constant`                             | an integer literal in place of an enum's first constant                                                                                                                                                                                                     |
| `J01038` | `number-after-constants`                               | an integer literal after an enum's constants                                                                                                                                                                                                                |
| `J01038` | `operator-after-constants`                             | an operator after an enum's constants                                                                                                                                                                                                                       |
| `J01039` | `number-in-module-body`                                | an integer literal in a module body                                                                                                                                                                                                                         |
| `J01039` | `annotation-on-directive`                              | an annotation before a module directive                                                                                                                                                                                                                     |
| `J01039` | `type-after-the-module`                                | a type declaration after a module descriptor's declaration, reported where the declaration ends                                                                                                                                                             |
| `J01040` | `annotation-after-primitive`                           | a type-parameter list holding a primitive type and an annotation                                                                                                                                                                                            |
| `J01040` | `annotation-after-name`                                | a type parameter's name is followed by an annotation                                                                                                                                                                                                        |
| `J01041` | `number-in-record-body`                                | an integer literal directly in a record body                                                                                                                                                                                                                |
| `J01041` | `annotation-without-member`                            | an annotation in a record body with no member after it                                                                                                                                                                                                      |
| `J01042` | `annotation-in-switch-body`                            | an annotation in a switch body with no label                                                                                                                                                                                                                |
| `J01042` | `number-in-switch-body`                                | an integer literal in a switch body with no label                                                                                                                                                                                                           |
| `J01042` | `operator-in-switch-body`                              | an operator in a switch body with no label                                                                                                                                                                                                                  |
| `J01043` | `annotation-before-value`                              | an annotation between `return` and its value                                                                                                                                                                                                                |
| `J01044` | `annotation-before-value`                              | an annotation between `throw` and its value                                                                                                                                                                                                                 |
| `J01045` | `operator-as-parameter-name`                           | a parameter whose name is an operator                                                                                                                                                                                                                       |
| `J01045` | `number-as-parameter`                                  | an integer literal in place of a parameter                                                                                                                                                                                                                  |
| `J01045` | `operator-as-parameter`                                | an operator in place of a parameter                                                                                                                                                                                                                         |
| `J01046` | `annotation-before-condition`                          | an annotation between `assert` and its condition                                                                                                                                                                                                            |
| `J01047` | `annotation-without-statement`                         | a try block holding an annotation and no statement                                                                                                                                                                                                          |
| `J01048` | `annotation-before-body`                               | an annotation between a method's parameter list and its body                                                                                                                                                                                                |
| `J01048` | `number-before-body`                                   | an integer literal between a method's parameter list and its body                                                                                                                                                                                           |
| `J01048` | `operator-before-body`                                 | an operator between a method's parameter list and its body                                                                                                                                                                                                  |
| `J01049` | `annotation-after-name`                                | a field's name is followed by an annotation                                                                                                                                                                                                                 |
| `J01049` | `operator-after-name`                                  | a field's name is followed by an operator                                                                                                                                                                                                                   |
| `J01050` | `annotation-as-body`                                   | an `if` whose body is an annotation alone                                                                                                                                                                                                                   |
| `J01051` | `annotation-as-body`                                   | a `while` whose body is an annotation alone                                                                                                                                                                                                                 |
| `J01052` | `annotation-as-body`                                   | a `for` whose body is an annotation alone                                                                                                                                                                                                                   |
| `J01053` | `eof-in-parameter-list`                                | the file ends inside a method's parameter list                                                                                                                                                                                                              |
| `J01053` | `eof-after-unicode-identifier`                         | a field declaration ends after a multibyte identifier and the diagnostic is a point at EOF                                                                                                                                                                  |
| `J01054` | `final-local-without-type`                             | a `final` local variable with a name and no type                                                                                                                                                                                                            |
| `J01054` | `final-field-without-type`                             | a `final` field with a name and no type                                                                                                                                                                                                                     |
| `J01054` | `final-var`                                            | near miss: a `final var` local, which javac compiles                                                                                                                                                                                                        |
| `J01056` | `annotation-in-then-branch`                            | an annotation alone as a conditional expression's second operand                                                                                                                                                                                            |
| `J01056` | `annotation-in-else-branch`                            | an annotation alone as a conditional expression's third operand                                                                                                                                                                                             |
| `J01057` | `annotation-after-cast-type`                           | a cast's type is followed by an annotation inside the parentheses                                                                                                                                                                                           |
| `J01058` | `annotation-as-default-rule-body`                      | a switch expression's `default ->` rule whose body is an annotation alone                                                                                                                                                                                   |
| `J01058` | `annotation-as-case-rule-body`                         | a switch expression's `case ->` rule whose body is an annotation alone                                                                                                                                                                                      |
| `J01059` | `annotation-as-argument`                               | a call argument that is an annotation alone                                                                                                                                                                                                                 |
| `J01059` | `annotated-method-reference`                           | near miss: `@A T::new` as a first and a later argument and in parentheses, which `JavacParser.term3` reads as a method reference, and annotated brackets after an enhanced `for` variable's name (REQ-5712)                                                 |
| `J01059` | `annotation-in-parentheses`                            | a parenthesized expression that starts with an annotation                                                                                                                                                                                                   |
| `J01060` | `number-as-type-argument`                              | an integer literal as the only type argument                                                                                                                                                                                                                |
| `J01060` | `number-as-later-type-argument`                        | an integer literal as the second type argument                                                                                                                                                                                                              |
| `J01060` | `operator-as-type-argument`                            | an operator as a type argument                                                                                                                                                                                                                              |
| `J01061` | `number-as-first-type-parameter`                       | an integer literal as a type-parameter list's first entry                                                                                                                                                                                                   |
| `J01061` | `number-after-comma`                                   | an integer literal after a type parameter and `,`                                                                                                                                                                                                           |
| `J01062` | `annotation-after-question-mark`                       | a wildcard's `?` is followed by an annotation                                                                                                                                                                                                               |
| `J01062` | `number-after-question-mark`                           | a wildcard's `?` is followed by an integer literal                                                                                                                                                                                                          |
| `J01062` | `operator-after-question-mark`                         | a wildcard's `?` is followed by an operator                                                                                                                                                                                                                 |
| `J01063` | `number-after-ampersand`                               | an intersection cast's `&` is followed by an integer literal                                                                                                                                                                                                |
| `J01063` | `annotation-after-ampersand`                           | an intersection cast's `&` is followed by an annotation alone                                                                                                                                                                                               |
| `J01063` | `operator-after-ampersand`                             | an intersection cast's `&` is followed by an operator                                                                                                                                                                                                       |
| `J01064` | `yield-without-value`                                  | `yield;` in a switch-expression rule block                                                                                                                                                                                                                  |
| `J01065` | `colon-then-arrow`                                     | a switch statement has a `:` label, then a `->` rule                                                                                                                                                                                                        |
| `J01065` | `arrow-then-colon`                                     | a switch has a `->` rule, then a `:` label                                                                                                                                                                                                                  |
| `J01065` | `nested-switch-other-style`                            | near miss: an arrow rule's block holds a colon-style switch, which javac compiles                                                                                                                                                                           |
| `J01065` | `after-failed-parse`                                   | mixed styles in a file whose parse failed, which javac reports past the parse error                                                                                                                                                                         |
| `J01066` | `explicit-then-implicit`                               | an explicitly typed lambda parameter, then an implicitly typed one                                                                                                                                                                                          |
| `J01066` | `implicit-then-explicit`                               | an implicitly typed lambda parameter, then an explicitly typed one                                                                                                                                                                                          |
| `J01066` | `var-with-explicit`                                    | a `var` lambda parameter, then an explicitly typed one                                                                                                                                                                                                      |
| `J01066` | `var-with-implicit`                                    | a `var` lambda parameter, then an implicitly typed one                                                                                                                                                                                                      |
| `J01066` | `all-var`                                              | near miss: every lambda parameter is `var`, which javac compiles                                                                                                                                                                                            |
| `J01066` | `typed-with-vararg`                                    | near miss: every lambda parameter is typed and the last is variable arity, which javac compiles                                                                                                                                                             |
| `J01068` | `no-catch-finally-or-resources`                        | a `try` block with no `catch`, no `finally` and no resources                                                                                                                                                                                                |
| `J01068` | `resources-only`                                       | near miss: a try-with-resources with no `catch` or `finally`, which javac compiles                                                                                                                                                                          |
| `J01068` | `syntax-error-in-body`                                 | `try { int x = 1 + ; }`, reported beside the syntax error in its body, because javac's parser reports it as an ordinary error                                                                                                                               |
| `J01068` | `beside-later-stage-errors`                            | a `try {}` beside a type mismatch, which is reported too                                                                                                                                                                                                    |
| `J01069` | `catch-as-statement`                                   | a `catch` clause in a block with no `try` before it                                                                                                                                                                                                         |
| `J01069` | `catch-followed-by-finally`                            | an orphaned `catch` with a `finally` after it                                                                                                                                                                                                               |
| `J01070` | `finally-as-statement`                                 | a `finally` clause in a block with no `try` before it                                                                                                                                                                                                       |
| `J01070` | `finally-after-orphaned-catch`                         | an orphaned `finally` after an orphaned `catch`                                                                                                                                                                                                             |
| `J01071` | `else-starts-block`                                    | `else` as the first token of a block                                                                                                                                                                                                                        |
| `J01071` | `else-after-non-if-statement`                          | `else` after a statement that is no `if`                                                                                                                                                                                                                    |
| `J01071` | `else-after-empty-statement`                           | `else` after an `if` whose body is followed by an empty statement `;`                                                                                                                                                                                       |
| `J01071` | `else-takes-its-statement`                             | `else g(1);`, where the statement is no second fault                                                                                                                                                                                                        |
| `J01072` | `void-parameter`                                       | a method parameter of type `void`                                                                                                                                                                                                                           |
| `J01072` | `void-cast`                                            | a cast to `void`                                                                                                                                                                                                                                            |
| `J01072` | `void-array-parameter`                                 | a method parameter of type `void[]`                                                                                                                                                                                                                         |
| `J01072` | `method-return-type`                                   | near miss: `void` as a method's return type and in `void.class`, which javac compiles                                                                                                                                                                       |
| `J01072` | `void-operand`                                         | a `void` method invocation as an operand of string concatenation, numeric `+` and `==`, reported by inference at the operand                                                                                                                                |
| `J01072` | `void-argument`                                        | a `void` method invocation as a method's argument, reported at the argument, with no overload diagnostic                                                                                                                                                    |
| `J01072` | `signature-polymorphic-void-argument`                  | a `void` method invocation as an argument of a signature-polymorphic call, reported at the argument, with no overload diagnostic                                                                                                                            |
| `J01072` | `after-failed-parse`                                   | a `void` parameter and a cast to `void` in a file whose parse failed, which javac reports past the parse error                                                                                                                                              |
| `J01072` | `void-array-beside-later-stage-errors`                 | a `void[]` parameter, a syntax error of javac's parser at its `[`, beside a type mismatch, which is reported too                                                                                                                                            |
| `J01073` | `binary-expression`                                    | a binary expression as a statement                                                                                                                                                                                                                          |
| `J01073` | `literal`                                              | a string or boolean literal as a statement                                                                                                                                                                                                                  |
| `J01073` | `name`                                                 | a bare variable name as a statement                                                                                                                                                                                                                         |
| `J01073` | `names-an-unresolved-variable`                         | `x + 1;` with `x` undeclared, which javac reports at the `+` and at the name                                                                                                                                                                                |
| `J01073` | `unary-operator-expression`                            | `-a;` and `!b;`, which javac rejects as statements                                                                                                                                                                                                          |
| `J01073` | `array-creation`                                       | `new int[3];` and `new int[] {1};`, which javac rejects as statements                                                                                                                                                                                       |
| `J01073` | `statement-expressions`                                | near miss: increments, an assignment, a call and a creation as statements                                                                                                                                                                                   |
| `J01073` | `annotated-type-argument-with-array-value`             | near miss: fields and locals typed `List<@TypeAnnotation(integers = {1}) T>`, an annotation's `{...}` element value inside a type argument, which javac's `JavacParser` reads as a declaration, beside a `<` and `>` comparison                             |
| `J01073` | `annotated-lambda-parameter-with-array-value`          | near miss: lambdas whose explicitly typed parameter carries `@Tag({"-a", "b"})`, with a block and an expression body, beside a parenthesized array creation with an initializer                                                                             |
| `J01073` | `missing-semicolon-is-a-second-fault`                  | `1 + 2` with no `;`, which also reports `J01001`                                                                                                                                                                                                            |
| `J01073` | `type-without-a-name`                                  | `int ;`, `int = 5;`, `String[] ;` and `for (int ; ; )`: a primitive or array type with no name after it; near miss: class literals and an array constructor reference                                                                                       |
| `J01075` | `class-as-if-body`                                     | a class declaration as an `if` body                                                                                                                                                                                                                         |
| `J01075` | `interface-as-while-body`                              | an interface declaration as a `while` body                                                                                                                                                                                                                  |
| `J01075` | `enum-as-for-each-body`                                | an enum declaration as an enhanced `for` body                                                                                                                                                                                                               |
| `J01075` | `class-as-labeled-body`                                | a class declaration as a labeled statement's body                                                                                                                                                                                                           |
| `J01075` | `class-as-do-body`                                     | a class declaration as a `do` body                                                                                                                                                                                                                          |
| `J01075` | `class-in-block-body`                                  | near miss: a class declared inside an `if` body's block, which javac compiles                                                                                                                                                                               |
| `J01076` | `case-in-block`                                        | a `case` label in a method block                                                                                                                                                                                                                            |
| `J01076` | `default-in-block`                                     | a `default` label in a method block                                                                                                                                                                                                                         |
| `J01076` | `case-and-default-in-one-run`                          | `case 1: default: break;` in a method block, one fault                                                                                                                                                                                                      |
| `J01076` | `groups-read-to-the-closing-brace`                     | a `case` label followed by statements and a `default` group, one fault                                                                                                                                                                                      |
| `J01077` | `declaration-as-an-if-body`                            | `if (flag) int count = 1;`                                                                                                                                                                                                                                  |
| `J01077` | `declaration-in-a-block-body`                          | near miss: the declaration inside the `if`'s block                                                                                                                                                                                                          |
| `J01077` | `declaration-over-several-lines`                       | a declaration with its annotation, type and name on lines of their own                                                                                                                                                                                      |
| `J01078` | `size-and-initializer`                                 | `new int[2] {1, 2}`                                                                                                                                                                                                                                         |
| `J01078` | `initializer-without-size`                             | near miss: `new int[] {1, 2}`                                                                                                                                                                                                                               |
| `J01078` | `syntax-error-in-initializer`                          | near miss: `new int[1] {1 + , 2}`, where javac's syntax error in the initializer comes first and hides the check                                                                                                                                            |
| `J01079` | `neither-size-nor-initializer`                         | `new int[]`                                                                                                                                                                                                                                                 |
| `J01079` | `size-without-initializer`                             | near miss: `new int[2]`                                                                                                                                                                                                                                     |
| `J01080` | `diamond-array-creation`                               | `new ArrayList<>[2]`                                                                                                                                                                                                                                        |
| `J01080` | `wildcard-array-creation`                              | near miss: `new List<?>[2]`                                                                                                                                                                                                                                 |
| `J01080` | `syntax-error-in-dimension`                            | near miss: `new ArrayList<>[2 + ]`, where javac's syntax error in the dimension comes first and hides the check                                                                                                                                             |
| `J01081` | `default-among-constant-labels`                        | `case 1, default ->`                                                                                                                                                                                                                                        |
| `J01081` | `bare-case-default`                                    | `case default:` and `case default ->`, which hold no `null` label                                                                                                                                                                                           |
| `J01081` | `case-null-default`                                    | near miss: `case null, default ->`                                                                                                                                                                                                                          |
| `J01082` | `guard-after-a-constant`                               | `case 1 when x > 0 ->`                                                                                                                                                                                                                                      |
| `J01082` | `guard-after-a-pattern`                                | near miss: `case Integer i when i > 0 ->`                                                                                                                                                                                                                   |
| `J01082` | `syntax-error-in-guard`                                | near miss: `case 1 when x + ->`, where javac's syntax error at the `->` comes first and hides the check                                                                                                                                                     |
| `J01083` | `semicolon-before-an-import`                           | a `;` between the package declaration and an import                                                                                                                                                                                                         |
| `J01083` | `semicolon-before-module`                              | a `;` before a module descriptor's declaration                                                                                                                                                                                                              |
| `J01083` | `semicolon-after-a-type`                               | near miss: a `;` after a type declaration                                                                                                                                                                                                                   |
| `J01098` | `semicolon-before-import-below-release-21`             | with release 17, a `;` after an import that another import follows                                                                                                                                                                                          |
| `J01084` | `brackets-after-a-varargs-name`                        | `int... values[]`                                                                                                                                                                                                                                           |
| `J01084` | `brackets-before-the-ellipsis`                         | near miss: `int[]... rows`                                                                                                                                                                                                                                  |
| `J01085` | `brackets-after-a-component-name`                      | `record Samples(int values[])`                                                                                                                                                                                                                              |
| `J01085` | `brackets-after-the-component-type`                    | near miss: `record Samples(int[] values)`                                                                                                                                                                                                                   |
| `J01086` | `varargs-receiver`                                     | `Receivers... this`                                                                                                                                                                                                                                         |
| `J01086` | `plain-receiver`                                       | near miss: `Shapes this`                                                                                                                                                                                                                                    |
| `J01087` | `class-named-var`                                      | `class var {}`                                                                                                                                                                                                                                              |
| `J01087` | `var-as-a-local-type`                                  | near miss: `var d = 1;`                                                                                                                                                                                                                                     |
| `J01088` | `annotated-class-literal`                              | `@Marked String.class`                                                                                                                                                                                                                                      |
| `J01088` | `unannotated-class-literal`                            | near miss: `String.class`                                                                                                                                                                                                                                   |
| `J01089` | `primitive-type-as-a-value`                            | `Object type = int;`                                                                                                                                                                                                                                        |
| `J01089` | `primitive-array-type-as-a-value`                      | `int size = int[] + 3;`                                                                                                                                                                                                                                     |
| `J01089` | `reference-array-type-as-a-value`                      | `Object one = String[] + 3;` and `java.lang.String[][] + 3`                                                                                                                                                                                                 |
| `J01089` | `reference-array-type-in-a-class-literal-or-reference` | near miss: `String[].class`, `java.lang.String[][].class`, `String[]::new` and an array access                                                                                                                                                              |
| `J01089` | `primitive-class-literal`                              | near miss: `int.class`                                                                                                                                                                                                                                      |
| `J01090` | `creation-without-arguments`                           | `new Object;`                                                                                                                                                                                                                                               |
| `J01090` | `creation-with-arguments`                              | near miss: `new Object`                                                                                                                                                                                                                                     |
| `J01091` | `size-after-empty-brackets`                            | `new int[][2]`                                                                                                                                                                                                                                              |
| `J01091` | `sizes-from-the-first-dimension`                       | near miss: `new int[2][]`                                                                                                                                                                                                                                   |
| `J01092` | `unqualified-call-with-type-arguments`                 | `<String>id("a")`                                                                                                                                                                                                                                           |
| `J01092` | `qualified-call-with-type-arguments`                   | near miss: `this.<String>id("a")`                                                                                                                                                                                                                           |
| `J01093` | `non-sealed-with-spaces`                               | `non - sealed class Square`                                                                                                                                                                                                                                 |
| `J01093` | `non-sealed-as-one-keyword`                            | near miss: `non-sealed class Square`                                                                                                                                                                                                                        |
| `J01094` | `unnamed-local-without-initializer`                    | `int _;`                                                                                                                                                                                                                                                    |
| `J01094` | `unnamed-local-with-initializer`                       | near miss: `int _ = 1;`                                                                                                                                                                                                                                     |
| `J01095` | `package-in-a-compact-source-file`                     | `package tools;` before a top-level `void main`                                                                                                                                                                                                             |
| `J01095` | `compact-source-file-without-package`                  | near miss: a compact source file with an import and no package                                                                                                                                                                                              |
| `J01097` | `receiver-of-another-type`                             | `void wrongType(String this)` in `class Receivers`                                                                                                                                                                                                          |
| `J01097` | `receiver-of-the-declaring-class`                      | near miss: `void receiver(Shapes this)` in `class Shapes`                                                                                                                                                                                                   |
| `J01097` | `array-receiver-type`                                  | `Receivers[] this`, `Receivers[][] this` and `Receivers @A [] this`, reported at the first dimension                                                                                                                                                        |
| `J01097` | `parameterized-receiver-type`                          | `java.util.List<String> this`, reported at the `<`                                                                                                                                                                                                          |
| `J01097` | `varargs-receiver-type`                                | `void varargs(Receivers... this)`, whose type is the array `Receivers[]`, which javac reports at the `...` beside `varargs.and.receiver`                                                                                                                    |
| `J01099` | `this-as-field-name`                                   | `Object this;` as a field                                                                                                                                                                                                                                   |
| `J01099` | `receiver-parameter`                                   | near miss: `void run(Receivers this)`                                                                                                                                                                                                                       |
| `J01099` | `this-after-primary-selector`                          | `next().` on the line before `this.reset();`, where `this` is the call's selected name                                                                                                                                                                      |
| `J01099` | `qualified-this`                                       | near miss: `Outer.this.value`, a qualified `this` after a name                                                                                                                                                                                              |
| `J01100` | `constant-after-members-began`                         | `RED;` after the `;` that ends an enum's constants                                                                                                                                                                                                          |
| `J01100` | `constructor-after-semicolon`                          | near miss: the enum's constructor `Sizes(int weight)` after its constants                                                                                                                                                                                   |
| `J01038` | `member-before-semicolon`                              | `void draw {}` among an enum's constants, before their `;`                                                                                                                                                                                                  |
| `J01101` | `value-without-name-among-several`                     | `@Label("x", color = "red")`                                                                                                                                                                                                                                |
| `J01101` | `comparison-among-several`                             | `@Anno(name == "fred", address = "there")`, at the `==`, beside `J06004` for `name`                                                                                                                                                                         |
| `J01101` | `single-value`                                         | near miss: `@Label("x")` and `@Label(value = "y", color = "red")`                                                                                                                                                                                           |
| `J01102` | `two-dots`                                             | `Object.. args` as a parameter                                                                                                                                                                                                                              |
| `J01103` | `method-without-result-type`                           | `run {}` in `class Tasks`                                                                                                                                                                                                                                   |
| `J01103` | `anonymous-class-method-without-result-type`           | `go {}` in an anonymous class                                                                                                                                                                                                                               |
| `J01103` | `constructors`                                         | near miss: constructors of a class, a nested class and an enum, and a record's compact constructor                                                                                                                                                          |
| `J01104` | `unqualified-call-with-arguments`                      | `yield(1, 2);` calling a method `yield`                                                                                                                                                                                                                     |
| `J01104` | `unqualified-call-in-an-expression`                    | `int x = yield(3);`                                                                                                                                                                                                                                         |
| `J01104` | `unqualified-call-without-arguments`                   | `yield;`                                                                                                                                                                                                                                                    |
| `J01104` | `qualified-call`                                       | near miss: `this.yield(1, 2)` and `Steps.yield`                                                                                                                                                                                                             |
| `J01104` | `yield-of-a-parenthesized-lambda`                      | near miss: `yield (a, b) -> ..` and `yield -> ..` in a switch expression's block, the `->` after `)` making each a lambda (REQ-6873)                                                                                                                        |
| `J01105` | `type-name-as-case-constant`                           | `case String:` in a switch on an `Object`                                                                                                                                                                                                                   |
| `J01106` | `unnamed-local-with-brackets`                          | `int[] _[] = …;`                                                                                                                                                                                                                                            |
| `J01107` | `type-name-in-parentheses`                             | `(Integer).toString(123)` and `(java.lang.Integer).MAX_VALUE`                                                                                                                                                                                               |
| `J01107` | `value-in-parentheses`                                 | near miss: a constant, a field, operands, a cast and a literal in parentheses                                                                                                                                                                               |
| `J01027` | `open-before-class`                                    | `open class Shapes {}` in an ordinary compilation unit, which javac reports as `compiler.err.expected.module`                                                                                                                                               |
| `J01027` | `malformed-open-module-header`                         | a module descriptor's `open` is followed by a malformed keyword before the module name, such as `open modul com.example { }`, where javac reports `compiler.err.expected.module`                                                                            |
| `J01027` | `open-without-module`                                  | a module descriptor's `open` is followed by a qualified name and `{`, not `module`, where javac expects `module`; the name is still read as the module's                                                                                                    |
| `J01027` | `open-incomplete-name`                                 | a module descriptor's `open` is followed by an incomplete qualified name without `{` (such as `open com.example`), which preserves the name and reports `compiler.err.expected.module` once                                                                 |
| `J01027` | `open-name-before-semicolon`                           | a module descriptor's `open` is followed by a qualified name and `;` without `{` (such as `open com.example;`), which preserves the name, consumes `;` silently into an `ERROR` node, and reports `compiler.err.expected.module` once                       |
| `J01027` | `open-name-trailing-dot`                               | a module descriptor's `open` is followed by a qualified name ending in `.` (such as `open com.example.`), which preserves the valid name segments, consumes the trailing `.` silently into an `ERROR` node, and reports `compiler.err.expected.module` once |
| `J01027` | `malformed-open-module-header-semicolon`               | a module descriptor's `open` is followed by a malformed keyword, qualified name, and `;` (such as `open modul com.example;`), which preserves the name, consumes `;` silently into an `ERROR` node, and reports `compiler.err.expected.module` once         |
| `J01027` | `malformed-module-header`                              | a module descriptor starts with a malformed header keyword such as `modul com.example { }`, where javac reports `compiler.err.expected.module.or.open`                                                                                                      |
| `J01027` | `open-before-brace`                                    | a module descriptor's `open` is followed directly by `{`, where javac reports `compiler.err.expected.module`                                                                                                                                                |
| `J01027` | `open-before-semicolon`                                | a module descriptor's `open` is followed directly by `;`, where javac reports `compiler.err.expected.module`                                                                                                                                                |
| `J01053` | `open-at-eof`                                          | a module descriptor ends immediately after `open`, where javac reports `compiler.err.premature.eof`                                                                                                                                                         |
| `J01050` | `closing-brace-as-if-body`                             | `if (true) }`, which javac reports as `compiler.err.illegal.start.of.stmt`                                                                                                                                                                                  |
| `J01042` | `if-as-switch-rule-body`                               | `case 0 -> if (true);`, which javac reports as `compiler.err.switch.case.unexpected.statement`                                                                                                                                                              |
| `J01048` | `annotation-after-constructor-type-parameters`         | an annotation between a constructor's type parameters and its name                                                                                                                                                                                          |
| `J01007` | `modifiers-without-pattern-type`                       | a record pattern component of only an annotation or only `final`, in `instanceof` and in a case label                                                                                                                                                       |
| `J01007` | `annotated-pattern-variables`                          | near miss: annotations and `final` on type patterns, explicitly typed and `var`, top level, in case labels and nested                                                                                                                                       |
| `J01007` | `modified-unnamed-patterns`                            | near miss: annotations and `final` ahead of an unnamed pattern, in a record pattern and as a whole case label                                                                                                                                               |
| `J01007` | `parenthesized-case-constant`                          | near miss: `case (4):`, `case (K):`, `case ((5)):`, `case (6), 7:`, `case ('s'):` and `case ("a") ->`, parenthesized constants a pattern can't start, since a pattern starts with a type                                                                    |

## Failure paths

### Parser recovery

Recovery is fuel-bounded and emit-and-continue: a failed production
records a diagnostic, wraps the offending span in an `ERROR` node when
it consumes a token, and keeps building the tree so later siblings still
parse.

| Codes                                                                          | Recovery                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                |
| ------------------------------------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J01001`, `J01002`, `J01003`, `J01006`, `J01009`, `J01022`, `J01023`, `J01024` | recorded at the current offset without consuming a token and with no synthetic token inserted; the node closes and the parent resumes at the unchanged cursor, bounded by the fuel guard; `J01002` uses no skip-to-sync helper; `J01006` closes the name node empty; `J01009` closes the conditional with an empty false branch                                                                                                                                                                                                                                         |
| `J01004`, `J01021`, `J01026`                                                   | no synthetic closer or opener; the body or list closes at the cursor (`J01021` treats the body as empty); for `J01004` at EOF the body stays open and `J01053` is emitted once; `>>`/`>>>` splitting is handled by token splitting, not this path                                                                                                                                                                                                                                                                                                                       |
| `J01005`                                                                       | deduplicated once per offset; the list loop continues as if the comma were present                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J01007`                                                                       | the type slot stays empty and the enclosing construct resumes at the unchanged cursor                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `J01008`                                                                       | variable initializers and missing binary or assignment operands leave an empty `ERROR` node and preserve the delimiter for the enclosing construct                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J01010`                                                                       | the switch-rule production continues into the arm body                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J01011`                                                                       | the empty supertype clause closes and the header continues into the body brace                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J01012`                                                                       | the for-header closes and the loop body parses                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J01015`                                                                       | the name production keeps consuming segments                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                            |
| `J01016`                                                                       | the import node closes with an empty name; the top-level loop resumes, ending on the next `;`                                                                                                                                                                                                                                                                                                                                                                                                                                                                           |
| `J01017`                                                                       | an empty parameter list is assumed; the cursor passes `->` and the body parses                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |
| `J01018`                                                                       | the annotation node closes with no name; the modifier loop resumes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                      |
| `J01019`, `J01033`                                                             | the member loop skips toward the next member-start token or `}`                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| `J01020`                                                                       | the token is wrapped in an `ERROR` node and the directive loop resumes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |
| `J01025`                                                                       | the production parses an initializer anyway so the declarator closes                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                    |
| `J01027`–`J01063` (unexpected-token codes)                                     | the token is wrapped in an `ERROR` node and consumed; the enclosing loop resumes toward its next separator or closer; in a module header after `open`, `J01027` leaves a recognizable qualified name or `{` unconsumed (reading valid `IDENT ('.' IDENT)*` segments without cascading dot or member-name errors), wraps a trailing `.` before `{` in an `ERROR` node, and when no `{` follows, consumes any remaining header tokens silently into one bounded `ERROR` node stopping after `;` or before a subsequent module declaration (or stops at EOF with `J01053`) |
| `J01053`                                                                       | no synthetic closers; open constructs close at the cursor and the partial CST is returned                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| `J01054`                                                                       | no token is consumed for the type; a `DECLARATOR` opens from the name and its initializer parses                                                                                                                                                                                                                                                                                                                                                                                                                                                                        |
| `J01064`                                                                       | the missing expression is wrapped in an explicit `ERROR` node so `YIELD_STMT` lowers cleanly; the statement expects its `;`                                                                                                                                                                                                                                                                                                                                                                                                                                             |

### One error per fault

A Java parse reports one error per fault, where `javac`'s parser reports
one key (`REQ-9767`, `REQ-8087`). Three rules in the parser enforce this
without post-hoc dropping:

- **The error frontier**: Every syntax error has an anchor—the start of
  the offending token, or for a missing token (`expect_diagnostic`), the
  end of the preceding token. An error whose anchor is not past the
  furthest anchor so far is suppressed, and every error (reported or
  suppressed) advances the frontier. A lexer fault counts as an error at
  its position once the parser reaches its token. A token lost to a
  lexer fault (unclosed literal, bad escape, `..`, or stray character)
  is not read as an operand, whereas a fault in a numeric literal or
  Unicode escape leaves the literal usable as an operand. At EOF, a
  missing token is anchored after the last token (`J01053`), and an
  unclosed comment at EOF counts as its own trailing token. Missing
  tokens and EOF errors report as empty point ranges;
  `error_and_bump_diagnostic` advances the frontier to the consumed
  token's end. Keywords written as names (`J01099`, `J27020`, `J27021`)
  bypass the frontier, matching javac. An annotation before an operand
  that is no type moves the frontier back to the annotation
  (`move_error_mark_back`), where javac reports a second error of the
  fault, so the token missing after the annotation is reported too.
- **Resynchronization**: After a construct ends inside a fault, the
  enclosing loop skips tokens silently up to a valid start token: a
  class, interface, record, or enum body stops at `;` (consumed), a
  brace, a modifier, `@`, `<`, a primitive type, `void`, `class`,
  `interface`, `enum`, or a name; a block also stops at a statement
  keyword; a compilation unit stops at `class`, `interface`, `enum`,
  `@`, `public`, `final`, `abstract`, or `;`. A class body missing `{`
  skips to a member start and opens only at `{`; an enum body reads its
  entries regardless. A parameter list skips to `)`, a module body skips
  to `}`, and an import after a trailing `.` skips to `;`. One skip
  passes at most 50 tokens (`MAX_RECOVERY_TOKENS`). When a skip stops at
  that budget the parser reports nothing for the tokens left, which
  belong to the same fault, until it passes a `;`, `{`, or `}`, so a
  fault longer than 50 tokens still gives one error.
- **Constructs read whole**: A complete parameterized type selected as a
  method-reference qualifier without `::` reports `J01029` at the next
  token. If its array bracket opens onto an index expression, the parser
  reports `J01003` after the opening bracket and reads the index as part
  of the erroneous operand. A statement starting with `catch`,
  `finally`, `else`, `case`, or `default` reports at its keyword and
  reads its clause whole (`J01069`, `J01070`, `J01071`, `J01076`). A
  statement or initializer starting with an infix or assignment operator
  reads the operation with its left operand missing (`J01007` at `=`,
  `J01028`/`J01029` otherwise). A `case` label followed by a statement
  reports `J01010` and reads the following statements. A `<` followed by
  a type argument and a name opens type arguments missing `>`
  (`J01026`), and a bare `@` leaves the following token to the
  declaration. An instance initializer in a record reads whole
  (`J14005`), and enum entries classify as constant or member by their
  leading tokens (`J01038`, `J01100`).

Recovery keeps the parts a broken construct has, in the shape javac's
tree gives them, so the stages after the parser check what is there and
read an empty `ERROR` node as an error value where a part is missing:

- **Local variables**: a declaration whose type is missing reads the
  name as the type and leaves its declarator without a `NAME`
  (`J01054`). Each comma opens a `DECLARATOR`, named or not.
- **Parameter lists**: a parameter followed by neither `,` nor `)` ends
  the list and the method's header. A method left without a body reports
  `J02016` at its name beside the syntax error, and the tokens after it
  read as the next member.
- **Fields**: a field whose name is missing keeps its type and continues
  at its `,` or `=`.
- **Bodies of statements**: an annotation where the body of an `if`, a
  loop or a `try` starts is a `LOCAL_VAR_DECL` of a `MODIFIER_LIST` and
  an empty `ERROR` node, which declares nothing. A stray `:` after the
  condition of a `for` ends the loop with an empty body.
- **Operands**: an operator without a left operand is an operation whose
  left operand is an empty `ERROR` node. `::` without a name and a
  module directive, an `import` or a type parameter without its name
  hold one too, and an annotation before a value is one, with the value
  beside it.
- **Arguments**: an argument missing before `,`, `)` or `;` is an empty
  `ERROR` node with `J01008`, so the call keeps the number of arguments
  javac counts.
- **Lost tokens**: a modifier list steps over a token its lexer lost and
  the token after it, reporting neither.
- **Member bodies**: a body left open ends at an access modifier with
  `J01004`, and at a `static` before a type declaration at a statement's
  start with `J01028`, in both parse modes.

The lexer reads `'` followed by a line terminator as one character
literal closed by the next `'` (`J00009`), an unclosed text block's
lines after the first as code (`J00018`), and a text-block opener with
trailing text on its line as the opener alone (`J00019`). A `'` whose
character no `'` follows ends after that character, and the text after
it is code.

### CST validator recovery

The CST validator checks (`J01065`–`J01068`, `J01072`, `J01075`,
`J01077`–`J01095`, `J01101`, `J01103`–`J01104`, `J01106`) perform no
tree recovery: the parser produces a complete, error-recovered CST, each
check appends its diagnostics, and the single pre-order walk continues
over the whole tree (`REQ-1273`).

### Unassigned sequence holes and related rules

- **Permanent holes (`J01013`, `J01014`, `J01055`, `J01067`, `J01074`,
  `J01096`)**: All six are permanently unassigned holes in
  `crates/vlie-common/src/diagnostics/kind.rs`:
- **`J01013` and `J01014` (`ExpectedPackage`, `ExpectedImport`)**:
  Permanently unassigned because `parse_compilation_unit` enters
  `parse_package_decl` and `parse_import_decl` only once the `package`
  or `import` keyword is present, making keyword-expectation diagnostics
  unreachable. The only reachable failure is a missing or malformed
  qualified name after the keyword, which `J01016 ExpectedQualifiedName`
  owns for both `package` and `import` declarations. As a trade-off,
  sharing `J01016` across both declarations means its message cannot
  name whether the malformed name belongs to a `package` or `import`
  declaration, and leaves permanent holes at `J01013` and `J01014`.
  Revisit only if the parser adds a recovery path that enters `package`
  or `import` parsing without its keyword (making a keyword-expectation
  site reachable), or if users or corpus feedback show that sharing
  `J01016` across `import` and `package` prevents telling which
  declaration is malformed.
- **`J01055` (`AnnotationWithoutTargetType`)**: Permanently unassigned
  and never reassigned because no parser path produces a distinct
  "annotation without a following type" diagnostic for malformed
  annotation names, and `J01018 ExpectedAnnotationName` reports the
  missing-name fault more specifically. A dedicated code is justified
  only if a parser path produces a well-formed annotation with no
  following construct that context-specific rules do not already cover:
  top-level trailing annotations at EOF are accepted per `javac` 25
  (`J01027` near miss), top-level annotations before `;` report
  `J01027`, record-body dangling annotations report `J01041`, and
  `try`/`if`/`while`/`for` dangling annotations report
  `J01047`/`J01050`/`J01051`/`J01052`.
- **`J01074` (duplicate orphaned `default` slot)**: Permanently
  unassigned because orphaned `case` and orphaned `default` share one
  `javac` key (`compiler.err.orphaned`) and one recovery path under
  `J01076 OrphanedCaseOrDefault`, while `J01081 DefaultLabelNotAllowed`
  owns the distinct `compiler.err.default.label.not.allowed` rule inside
  a switch case label list (and duplicate `default` inside a switch
  belongs to `J22005`). Split orphaned `default` out of `J01076` only if
  it requires distinct parser recovery or a fix where a shared message
  misleads.
- **`J01067` and `J01096`**: Permanently unassigned; `J27014`
  (`SPC-1480`) maps `compiler.err.intf.not.allowed.here`.
- **Annotated record patterns**:
  `compiler.err.record.patterns.annotations.not.allowed` is implemented
  in theme `15` as `J15038 AnnotatedRecordPattern` (`SPC-1320`,
  `stage = Parser`).
