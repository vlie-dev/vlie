---
id: SPC-1520
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-5551,
    REQ-5552,
    REQ-5553,
    REQ-5554,
    REQ-5555,
    REQ-5556,
    REQ-5557,
    REQ-5558,
    REQ-5559,
    REQ-5560,
    REQ-5561,
    REQ-5562,
    REQ-5563,
    REQ-5564,
    REQ-5565,
    REQ-5566,
    REQ-5567,
    REQ-5568,
    REQ-5569,
    REQ-5570,
    REQ-5571,
    REQ-5572,
    REQ-5573,
    REQ-5574,
    REQ-5575,
    REQ-5576,
    REQ-5577,
    REQ-5578,
    REQ-5579,
    REQ-5580,
    REQ-5581,
    REQ-5582,
    REQ-5583,
    REQ-5584,
    REQ-5585,
    REQ-5586,
    REQ-5587,
    REQ-5588,
    REQ-5589,
    REQ-5590,
    REQ-5591,
    REQ-5592,
    REQ-5593,
    REQ-5594,
    REQ-5595,
    REQ-5596,
    REQ-5597,
    REQ-5598,
    REQ-5599,
    REQ-5600,
    REQ-5601,
    REQ-5602,
    REQ-5603,
    REQ-5604,
    REQ-5605,
    REQ-5606,
    REQ-5607,
    REQ-5608,
    REQ-5609,
    REQ-5610,
    REQ-5611,
    REQ-5612,
    REQ-5613,
    REQ-5614,
    REQ-5615,
    REQ-5616,
    REQ-5617,
    REQ-5618,
    REQ-5619,
    REQ-5620,
    REQ-5621,
    REQ-5622,
  ]
---

# Kotlin syntax diagnostics (theme 01)

## Status

| Field                         | Value                                                                                                                                     |
| ----------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------- |
| Implemented codes (`kind.rs`) | **73** (`72 Error`, `1 Warning` default / feature-gated `K01066`, `0 Information`, `0 Hint`): `K01001`–`K01073`                           |
| Emitting crate                | `vlie-parser` (`parser/kotlin/` and `parser/core/errors.rs` for 69 parser codes; `analysis/kotlin/syntax_shape.rs` for `K01064`–`K01067`) |

All 73 descriptors are declared in
`crates/vlie-common/src/diagnostics/kind.rs` with `Counterpart::Kotlinc`
(`SYNTAX` for grammar-recovery codes and named FIR factories for
`K01064`–`K01067` and `K01071`). Seventy-two use
`LevelRule::Fixed(Severity::Error)`, and `K01066` uses
`LevelRule::Gated`
(`Warning => Error @ "ForbidParenthesizedLhsInAssignments"`).

## Scope

Theme `01` (`syntax`) covers Kotlin grammar and syntactic-shape errors:
missing required tokens, unexpected tokens in declaration, statement,
expression, or type positions, malformed constructs, and
expression-versus-statement shape violations. The whole-catalog contract
lives in `SPC-1500`.

## Boundary

- Sixty-nine codes (`K01001`–`K01063`, `K01068`–`K01073`) are model
  by-products of the recursive-descent Kotlin parser
  (`crates/vlie-parser/src/parser/kotlin/`), recorded into the parse
  result as the CST is built, carried in `parser_diagnostics` and
  `full_cst.errors`, and surfaced by `syntax_diagnostics`.
- Body-level parser diagnostics such as `K01021`
  (`UnexpectedInStatement`) surface only through `full_cst` and
  `syntax_diagnostics`; diet parses (`parser_diagnostics`) stub
  non-inline function bodies.
- Four syntactic-shape codes (`K01064`–`K01067`) are emitted by syntax
  analysis (`crates/vlie-parser/src/analysis/kotlin/syntax_shape.rs`)
  over the green tree without resolution or CFG construction, and
  grouped in theme `01` by subject.
- `kotlinc` collapses most parser errors into generic
  `expecting '<tok>'` or `SYNTAX` reports; Vlie emits one
  context-specific code per grammar position so quick-fixes, editor
  tooling, and AI consumers receive exact syntactic context without
  parsing diagnostic text. The trade-off is that parser codes do not map
  1-to-1 to `kotlinc` keys. This split is revisited only if quick-fix
  and editor layers do not key on individual parser codes, or if
  maintaining `context_error_code` across grammar rules causes recurring
  wrong-code gold diffs. Java (`J`) and Kotlin (`K`) catalogs are
  separate (`SPC-0780`).

## Behaviour

Every code in this theme except `K01066` has fixed `Error` severity and
is non-configurable. `K01066` (`KWrappedLhsInAssignment`) defaults to
`Warning` (configurable and suppressible, counting its own check
executions when enabled) and escalates to non-configurable `Error` in
files where `ForbidParenthesizedLhsInAssignments` is enabled
(`REQ-3418`, `REQ-3425`).

### Shared parser mechanism

- Grammar rules set `context_error_code = Some(<kind>)` (or call
  `kt_expect_in(token, kind)`) before expecting a token or checking an
  identifier or body. When `kt_expect` or `kt_expect_in` fails, it
  reports the context diagnostic as a point at the preceding token’s
  end, or at the current token’s start when there is no preceding token
  (`crates/vlie-parser/src/parser/core/errors.rs`). A missing typealias
  `=` points at the current token, matching kotlinc. Block-close
  recovery and the trailing `while` header of a `do` loop use the same
  preceding-token anchor. The trailing header reports `K01011` for
  missing `while`, `K01007` for missing `(`, and `K01001` for missing
  `)`.
- `error_diagnostic` records at most one non-bump diagnostic per byte
  offset and caps parser errors at `MAX_ERRORS_PER_FILE` (100).
  `error_and_bump_context_diagnostic` wraps the unexpected token in an
  `ERROR` node and advances past it.

### Expected-token codes

| Code     | Name                            | Trigger                                                                                                                                                                                                                                                             | Message                                                                                                                  |
| -------- | ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------ |
| `K01001` | `ExpectedRParen`                | A `(`-opened group (condition, parameter list, call arguments after an argument, function-type parameters) meets another token where `)` is required; `kotlinc` `expecting ')'` (`REQ-5551`)                                                                        | `"A closing parenthesis ')' is required to close the '(' opened here. Add ')'."`                                         |
| `K01002` | `ExpectedRBracket`              | An index, annotation-array, bracketed destructuring, or `contract [...]` group meets another token where `]` is required; `kotlinc` `expecting ']'` (`REQ-5552`)                                                                                                    | `"A closing bracket ']' is required to close the '[' opened here. Add ']'."`                                             |
| `K01003` | `ExpectedRBrace`                | `kt_expect_block_close(had_content)` finds no `}` for a class, function, `when`, or lambda block; at EOF emits one diagnostic (`context_kind` when `had_content` is true, or `context_kind_or(KExpectedRBrace)` when empty); `kotlinc` `expecting '}'` (`REQ-5553`) | `"A closing brace '}' is required to close the block opened here. Add '}'."`                                             |
| `K01004` | `ExpectedDot`                   | An extension function or property receiver type (including a parenthesized receiver type in `06_function_declaration.rs` or `07_property_declaration.rs`) is missing `.` (or `?.`) before the member name (`REQ-5554`)                                              | `"A '.' is required to access a member of the parenthesized expression. Insert '.' before the member name."`             |
| `K01005` | `ExpectedArrow`                 | `parse_function_type` committed by a named-parameter pattern `IDENT : TYPE` finds no `->` (`REQ-5555`)                                                                                                                                                              | `"A lambda or function type requires '->' after its parameter list. Add '->' before the body."`                          |
| `K01006` | `ExpectedLBrace`                | A class, function, `init`, `try`, or `when` block is not followed by `{` (`REQ-5556`)                                                                                                                                                                               | `"A block body must start with '{'. Add '{' to open the body."`                                                          |
| `K01007` | `ExpectedLParen`                | A function, secondary constructor, class parameter list, `if`, `while`, or `for` is not followed by `(` (`REQ-5557`)                                                                                                                                                | `"'if', 'while', and 'for' must be followed by '(' enclosing the condition. Add '('."`                                   |
| `K01008` | `ExpectedGt`                    | A type-argument or type-parameter list reaches EOF or an illegal token before `>`; `kotlinc` `expecting '>'` (`REQ-5558`)                                                                                                                                           | `"A type argument list must be closed with '>'. Add '>'."`                                                               |
| `K01009` | `ExpectedIdentifier`            | A class, function, property, or type-parameter name position holds a non-`IDENT` token (`REQ-5559`)                                                                                                                                                                 | `"An identifier (name) is required here. Provide a valid name."`                                                         |
| `K01010` | `ExpectedType`                  | A required type, such as the one after a `:`, is missing: the next token is one the code around the type goes on from (`=`, `,`, `)`, `{`, a declaration), or stands on the next line (`REQ-5560`)                                                                  | `"A type is required here. Provide a type name, a nullable type 'T?', or a function type '(T) -> U'."`                   |
| `K01011` | `ExpectedWhileKeyword`          | A `do` body is not followed by `while` (`REQ-5561`)                                                                                                                                                                                                                 | `"A 'do' loop must end with 'while (condition)'. Add 'while (...)' after the body."`                                     |
| `K01012` | `ExpectedWhenArrow`             | A `when` entry condition is not followed by `->` (`REQ-5562`)                                                                                                                                                                                                       | `"A 'when' entry requires '->' between its condition and body. Add '->'."`                                               |
| `K01013` | `ExpectedClassName`             | `class` or `interface` is not followed by `IDENT` (`REQ-5563`)                                                                                                                                                                                                      | `"A class or interface declaration must have a name. Provide a name after 'class' or 'interface'."`                      |
| `K01014` | `ExpectedTypeAliasName`         | `typealias` is not followed by `IDENT` (`REQ-5564`)                                                                                                                                                                                                                 | `"A typealias must have a name. Provide a name after 'typealias'."`                                                      |
| `K01015` | `ExpectedPackageName`           | `package` is not followed by a token that can begin a dotted name (`REQ-5565`)                                                                                                                                                                                      | `"The 'package' directive must be followed by a package name. Provide the dotted package name."`                         |
| `K01016` | `ExpectedImportPath`            | `import` is not followed by a token that can begin an import path (`REQ-5566`)                                                                                                                                                                                      | `"An 'import' must be followed by a qualified name, optionally ending with '*' or 'as alias'. Provide the import path."` |
| `K01017` | `ExpectedConstructorDelegation` | A secondary constructor's `:` is followed by neither `this` nor `super` (`REQ-5567`)                                                                                                                                                                                | `"A secondary constructor must delegate with 'this(...)' or 'super(...)' after ':'. Add the delegation call."`           |
| `K01018` | `ExpectedEq`                    | A `typealias` declaration or full-form destructuring property is not followed by `=` (`REQ-5568`)                                                                                                                                                                   | `"A typealias requires '=' between the alias name and the aliased type. Add '='."`                                       |
| `K01019` | `ExpectedLabelName`             | `return@`, `break@`, or `continue@` is not followed by `IDENT` (`REQ-5569`)                                                                                                                                                                                         | `"A labeled jump ('return@', 'break@', 'continue@') needs a label name after '@'. Provide the label."`                   |

### Unexpected-token codes

| Code     | Name                                | Trigger                                                                                                                                                                                            | Message                                                                                                                                              |
| -------- | ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K01020` | `UnexpectedInDeclaration`           | A token at top-level declaration position is neither in the declaration-start set nor a modifier (`REQ-5570`)                                                                                      | `"This token cannot start a declaration. Use a declaration (class, fun, val, var, object, typealias) or a modifier."`                                |
| `K01021` | `UnexpectedInStatement`             | A token in a block starts no statement and no expression, whatever encloses the block (`REQ-5571`)                                                                                                 | `"This token cannot start a statement. Use a statement, expression, declaration, or control-flow construct."`                                        |
| `K01022` | `UnexpectedInExpression`            | No expression-start branch matches in `expressions/03_prefix_parsing.rs`, the Pratt loop, or a required expression after `=`, `by`, or an assignment operator (`parse_required_expr`) (`REQ-5572`) | `"This token cannot start an expression. Use a literal, identifier, operator, or control-flow expression."`                                          |
| `K01023` | `UnexpectedInType`                  | Any other token stands in the place of a required type and is skipped (`REQ-5573`)                                                                                                                 | `"This token cannot start a type. Use a type name, a function type '(T) -> U', or a nullable type 'T?'."`                                            |
| `K01024` | `UnexpectedInClassBody`             | A token inside a class body is not a valid member-declaration start, or an enum entry is followed by neither `,`, `;` nor `}` (`REQ-5574`)                                                         | `"This token is not valid inside a class body. Use a property, function, init block, companion object, or nested class."`                            |
| `K01025` | `UnexpectedInWhenBody`              | A token in a `when` body is not `else`, a condition start, `}`, or EOF (`REQ-5575`)                                                                                                                | `"This token is not valid in a 'when' body. Entries take the form 'condition -> body' or 'else -> body'."`                                           |
| `K01026` | `UnexpectedInWhenEntry`             | A token in a `when` entry cannot begin a condition (`REQ-5576`)                                                                                                                                    | `"This token is not valid as a 'when' condition. Use an expression, 'is Type', 'in range', or 'else'."`                                              |
| `K01027` | `UnexpectedInParameterList`         | A token cannot begin or continue a value parameter, or a `context(...)` list is empty (`REQ-5577`)                                                                                                 | `"This token is not valid in a parameter list. Parameters take the form 'name: Type' or 'modifier name: Type = default'."`                           |
| `K01028` | `UnexpectedInClassParameterList`    | A token cannot begin or continue a primary-constructor parameter (`REQ-5578`)                                                                                                                      | `"This token is not valid in a primary constructor parameter list. Class parameters take the form '(val/var)? name: Type (= default)?'."`            |
| `K01029` | `UnexpectedInTypeParameterList`     | A token cannot begin a type parameter (`REQ-5579`)                                                                                                                                                 | `"This token is not valid as a type parameter. Type parameters are identifiers, optionally with variance ('in'/'out') or bounds (': Type')."`        |
| `K01030` | `UnexpectedInTypeArgumentList`      | A token cannot begin a type argument (`REQ-5580`)                                                                                                                                                  | `"This token is not valid as a type argument. Use a type name, a nullable type, or '*' for a star projection."`                                      |
| `K01031` | `UnexpectedInAnnotationArgument`    | A token cannot continue an annotation argument list (`REQ-5581`)                                                                                                                                   | `"This token is not valid in an annotation argument list. Check for a missing comma or an extra token."`                                             |
| `K01032` | `UnexpectedInImport`                | A token cannot continue an import path, a segment or alias is missing at the end of the line, a star import has an alias, or an import follows a declaration or an annotation (`REQ-5582`)         | `"This token is not valid in an import path. Import paths are identifiers separated by '.', optionally ending with '*' or 'as Alias'."`              |
| `K01033` | `UnexpectedInSuperTypeList`         | A token cannot begin a supertype entry (`REQ-5583`)                                                                                                                                                | `"This token is not valid as a super type. Use a class or interface name, optionally with constructor arguments '(...)' or a delegation 'by expr'."` |
| `K01034` | `UnexpectedInForHeader`             | A token cannot continue a `for`-loop header (`REQ-5584`)                                                                                                                                           | `"This token is not valid in a for-loop header. Use 'for (val? name in iterable)' or 'for ((a, b) in iterable)'."`                                   |
| `K01035` | `UnexpectedInDestructuringPattern`  | A token cannot continue a destructuring component (`REQ-5585`)                                                                                                                                     | `"This token is not valid in a destructuring declaration. Components are identifiers or '_', optionally with a type annotation."`                    |
| `K01036` | `UnexpectedAfterCallableRef`        | After `::`, the token is not `IDENT`, `class`, or `<` (`REQ-5586`)                                                                                                                                 | `"After '::', provide a member name, 'class', or '<T>' for a generic reference (e.g. 'String::length', 'String::class', '::println')."`              |
| `K01037` | `UnexpectedInStringTemplate`        | Inside `${ ... }`, expression parsing fails and the token is not `}` (`REQ-5587`)                                                                                                                  | `"This token is not valid inside a string interpolation '${ }'. Provide a valid expression."`                                                        |
| `K01038` | `UnexpectedInLambdaParameters`      | A token cannot begin or continue a lambda parameter (`REQ-5588`)                                                                                                                                   | `"This token is not valid as a lambda parameter. Lambda parameters are identifiers with optional type annotations, e.g. '{ x: Int -> ... }'."`       |
| `K01039` | `UnexpectedInIfBody`                | No expression, statement or block follows an `if` condition or `else` (`REQ-5589`)                                                                                                                 | `"This token is not valid as the body of an 'if'. Provide an expression, a statement, or a block."`                                                  |
| `K01040` | `UnexpectedInWhileBody`             | The body after `while (condition)` fails to parse (`REQ-5590`)                                                                                                                                     | `"This token is not valid as the body of a 'while' loop. Provide a block or a single statement."`                                                    |
| `K01041` | `UnexpectedInForBody`               | The body after `for (header)` fails to parse (`REQ-5591`)                                                                                                                                          | `"This token is not valid as the body of a 'for' loop. Provide a block or a single statement."`                                                      |
| `K01042` | `UnexpectedInDoBody`                | The body after `do` fails to parse (`REQ-5592`)                                                                                                                                                    | `"This token is not valid as the body of a 'do-while' loop. Provide a block or a single statement."`                                                 |
| `K01043` | `UnexpectedInTryBlock`              | A statement inside a `try` block fails to parse (`REQ-5593`)                                                                                                                                       | `"This token is not valid inside a 'try' block. Provide a valid statement."`                                                                         |
| `K01044` | `UnexpectedInCatchClause`           | A `catch` parameter `(name: ExceptionType)` fails to parse (`REQ-5594`)                                                                                                                            | `"This token is not valid in a 'catch' clause. Use 'catch (name: ExceptionType)'."`                                                                  |
| `K01045` | `UnexpectedInPrimaryExpression`     | No primary-expression branch matches (`REQ-5595`)                                                                                                                                                  | `"This token cannot start an expression. Provide a literal, identifier, call, control-flow expression, or operator."`                                |
| `K01046` | `UnexpectedInWhenCondition`         | Inside a `when` condition, `is` has no type or `in` has no operand (`REQ-5596`)                                                                                                                    | `"This token is not valid in a 'when' condition. Use an expression, 'is Type', 'in range', or 'else'."`                                              |
| `K01047` | `UnexpectedInTypeConstraintList`    | A `where` bound after `:` fails to parse as a type, two constraints have no comma between them, or the declaration has no type parameters to constrain (`REQ-5597`)                                | `"This token is not valid in a 'where' clause. Constraints take the form 'T : TypeBound'; provide a valid type as the bound."`                       |
| `K01048` | `UnexpectedInCallArguments`         | A token cannot begin a call argument, or two arguments have no comma between them (`REQ-5598`)                                                                                                     | `"This token is not valid in an argument list. Arguments are expressions, named arguments 'name = expr', or spreads '*expr'."`                       |
| `K01049` | `UnexpectedInIndexArguments`        | A token inside `[...]` cannot begin an index expression (`REQ-5599`)                                                                                                                               | `"This token is not valid inside '[...]'. Provide a valid index expression."`                                                                        |
| `K01050` | `AnnotationWithoutName`             | After `@` and an optional `target:`, the token is not `IDENT`, or a bracketed list `@[]` is empty (`REQ-5600`)                                                                                     | `"'@' must be followed by an annotation name (an identifier). Provide a valid name after '@'."`                                                      |
| `K01051` | `UnexpectedInElvisExpression`       | After `?:`, parsing the fallback expression fails in the Pratt loop (`REQ-5601`)                                                                                                                   | `"After '?:', provide a fallback expression."`                                                                                                       |
| `K01052` | `UnexpectedInCheckExpression`       | After `is`/`!is` no type appears, or after `in`/`!in` no operand appears (`REQ-5602`)                                                                                                              | `"After 'is'/'!is', provide a type; after 'in'/'!in', provide a range or collection expression."`                                                    |
| `K01053` | `UnexpectedInAsExpression`          | After `as`/`as?`, `parse_type` fails (`REQ-5603`)                                                                                                                                                  | `"After 'as' or 'as?', provide a target type for the cast."`                                                                                         |
| `K01054` | `UnexpectedInRangeExpression`       | After `..`/`..<`, parsing the end expression fails (`REQ-5604`)                                                                                                                                    | `"After '..' or '..<', provide an end expression for the range."`                                                                                    |
| `K01055` | `UnexpectedInLambdaBody`            | A lambda-body statement fails to parse and the token is not `}` or EOF (`REQ-5605`)                                                                                                                | `"This token is not valid inside a lambda body. Provide a valid statement or expression."`                                                           |
| `K01056` | `UnexpectedInObjectLiteral`         | A token inside an anonymous object body cannot begin a member (`REQ-5606`)                                                                                                                         | `"This token is not valid inside an object body. Provide a property, function, or nested class declaration."`                                        |
| `K01057` | `UnexpectedInCollectionLiteral`     | A token inside a collection literal `[ ]` cannot begin an element (`REQ-5607`)                                                                                                                     | `"This token is not valid inside a collection literal '[ ]'. Provide valid elements."`                                                               |
| `K01058` | `UnexpectedInFunctionType`          | A token cannot begin a function-type parameter type (`REQ-5608`)                                                                                                                                   | `"This token is not valid in a function type parameter. Provide a type, e.g. '(Int, String) -> Boolean'."`                                           |
| `K01059` | `UnexpectedInDefinitelyNonNullType` | A side of `&` in a definitely-non-nullable type (`types/01_public_api.rs`) fails to parse as a user type (`REQ-5609`)                                                                              | `"A definitely-non-nullable type takes the form 'T & Any'. Provide valid type names on both sides of '&'."`                                          |
| `K01060` | `ExpectedDotBeforeFunType`          | In `types/01_public_api.rs` or `types/03_function_type.rs`, a receiver type is followed by `(` with no `.` (`REQ-5610`)                                                                            | `"A receiver function type needs a '.' between the receiver type and the parameter list: 'ReceiverType.(Params) -> ReturnType'. Add '.'."`           |
| `K01061` | `ExpectedIdentAfterDot`             | `.` is followed by no name and by no keyword that starts an expression. A name missing at the end of the line is reported there (`REQ-5611`)                                                       | `"After '.', provide a member name (property, method, or nested class). Remove the invalid token."`                                                  |
| `K01062` | `ExpectedIdentAfterSafeDot`         | `?.` is followed by no name and by no keyword that starts an expression. A name missing at the end of the line is reported there (`REQ-5612`)                                                      | `"After '?.', provide a member name (property, method, or nested class). Remove the invalid token."`                                                 |
| `K01063` | `ExpectedCatchOrFinally`            | In `expressions/08_try_expression.rs`, a `try` block is followed by neither `catch` nor `finally` (`REQ-5613`)                                                                                     | `"A 'try' must have at least one 'catch' clause or a 'finally' clause. Add 'catch (e: Exception) { }' or 'finally { }'."`                            |

### Additional parser codes

- **`K01068` `ThrowRequiresExpression`** (`REQ-5618`): `parse_primary`
  (`expressions/03_prefix_parsing.rs`) parses the operand of `throw`
  unconditionally with `parse_expr`, including across line breaks, and
  emits `K01068` when `parse_expr` returns `None` (no expression follows
  `throw`, such as before `}`, a declaration, or `else`). Anchored at
  the current token after `throw` (or EOF when nothing follows `throw`),
  wrapping an empty `ERROR` node. Message:
  `"'throw' requires an expression"`. No evident quick fix: the missing
  thrown expression cannot be inferred.
- **`K01069` `EmptyCallArgument`** (`REQ-5619`): The value-argument-list
  parser (`expressions/06_helpers.rs`) reaches `,` or `)` with no
  expression in the current slot; each empty slot is reported
  independently with message `"call argument is empty"`.
- **`K01070` `EmptyParenthesizedExpression`** (`REQ-5620`):
  `expressions/03_prefix_parsing.rs` encounters `)` immediately after
  `(` (`` is not a Kotlin expression). Message:
  `"parenthesized expression is empty"`.
- **`K01071` `ExpressionBodyIsDeclaration`** (`REQ-5621`): After a
  function's `=` (`declarations/06_function_declaration.rs`),
  `is_expression_body_declaration` starts on `@` and looks past
  annotations and modifier keywords to `class` or `interface`. Message:
  `"expression expected, but a declaration was found"`; `kotlinc`
  `EXPRESSION_EXPECTED`.
- **`K01072` `SpaceBeforeLabel`** (`REQ-5622`): `parse_label_ref`
  (`expressions/09_label.rs`) finds a space or comment between `return`,
  `break`, `continue`, `this` or `super` and the `@` of its label on the
  same line. The label still attaches to the keyword. An `@` on the next
  line starts an annotation. Message:
  `"A label reference must follow its keyword directly, as in 'return@label'. Remove the space or comment before '@'."`.
- **`K01073` `MissingStatementSeparator`** (`REQ-6951`):
  `recover_missing_separator` (`statements/00_block_and_dispatch.rs`)
  finds a token that starts a statement on the line where the statement
  before it ends, in a block, a lambda or a script, and
  `parse_property_decl` finds a declaration keyword or `@` in that place
  after a member or top-level property. The `;` after the expression
  body of a local function belongs to that function and separates
  nothing. A line break inside a comment ends no line. A token that
  starts no statement gets the code of the construct it stands in.
  Message:
  `"Two statements or declarations on one line need a ';' between them. Add ';', or start a new line."`.

### Syntax-analysis shape codes

Emitted by `crates/vlie-parser/src/analysis/kotlin/syntax_shape.rs`
during `syntax_check_diagnostics`:

- **`K01064` `SuperIsNotAnExpression`** (`REQ-5614`): A `KT_SUPER_EXPR`
  node is not the first child of a `KT_DOT_EXPR` (`super.member`) or
  `KT_SAFE_ACCESS_EXPR` (`super?.member`, which defers to `K12003` in
  `vlie-infer`), or no member follows it there (`super.`). Message:
  `"'super' cannot be used as a value. Only member access such as 'super.member' is allowed."`;
  `kotlinc` `SUPER_IS_NOT_AN_EXPRESSION`.
- **`K01065` `AssignmentInExpressionContext`** (`REQ-5615`): A
  `KT_ASSIGNMENT_STMT` or assignment-operator `KT_BINARY_EXPR` sits in a
  value-required position (`is_value_required`, shared with `K22004`).
  An annotated assignment inherits the value requirement of the position
  occupied by the annotation wrapper. Message:
  `"An assignment cannot be used as an expression. Use '==' for comparison, or assign on its own line."`;
  `kotlinc` `ASSIGNMENT_IN_EXPRESSION_CONTEXT`.
- **`K01066` `WrappedLhsInAssignment`** (`REQ-5616`, `REQ-3418`): The
  first child (left-hand side) of an assignment node is a
  `KT_PAREN_EXPR`. Level:
  `Warning => Error @ "ForbidParenthesizedLhsInAssignments"`
  (`LevelRule::Gated`); configurable where the feature is off and fixed
  at `Error` where the feature is on. Message:
  `"The left-hand side of an assignment cannot be parenthesized. Remove the parentheses."`;
  `kotlinc` `WRAPPED_LHS_IN_ASSIGNMENT_WARNING`,
  `WRAPPED_LHS_IN_ASSIGNMENT_ERROR`.
- **`K01067` `InvalidIfAsExpression`** (`REQ-5617`): A `KT_IF_EXPR`
  without `KT_ELSE_KW` sits in a value-required position
  (`is_value_required`). Message:
  `"An 'if' used as an expression must have an 'else' branch. Add 'else', or use the 'if' as a statement."`;
  `kotlinc` `INVALID_IF_AS_EXPRESSION`.

### Conditions

Conditions and exclusions for codes with explicit condition lists
(`REQ-3435`, `REQ-9433`):

| Code     | Condition                        | What the fixture shows / exclusion reason                                                                                                                                   |
| -------- | -------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K01068` | `missing-expression-at-brace`    | fires: `throw` followed by a line break and `}` (`ThrowMissingExpression.kt`)                                                                                               |
| `K01068` | `missing-expression-before-val`  | fires and recovery: `throw` followed by a line break and a local `val` declaration; the `val` and following statement still parse and analyze (`ThrowMissingExpression.kt`) |
| `K01068` | `missing-expression-before-else` | fires: `throw` as an `if` branch followed by a line break and `else` (`ThrowMissingExpression.kt`)                                                                          |
| `K01068` | `operand-after-line-break`       | near miss: `throw` followed by a line break (or comment and line break) and a valid expression (`ThrowOperandAfterLineBreakIsClean.kt`)                                     |
| `K01068` | -                                | unknown: parser rule reads tokens only; no name, type, or constant resolution                                                                                               |
| `K01068` | -                                | gate: unconditional across all Kotlin language versions                                                                                                                     |
| `K01068` | -                                | binary: parser rule reads source tokens only, never class files                                                                                                             |
| `K01068` | -                                | configured: fixed `Error` severity; non-configurable                                                                                                                        |
| `K01068` | -                                | suppressed: fixed `Error` severity; non-suppressible                                                                                                                        |

Conditions of the codes for a token out of place in a list, a header, an
annotation or a body (`REQ-3435`):

| Code     | Condition                                | Kind        | What the fixture shows / exclusion reason                                                                                                                    |
| -------- | ---------------------------------------- | ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `K01001` | `unclosed-if`                            | `fires`     | `if (flag` (`UnclosedHeaders.kt`)                                                                                                                            |
| `K01001` | `unclosed-while`                         | `fires`     | `while (flag` (`UnclosedHeaders.kt`)                                                                                                                         |
| `K01001` | `unclosed-do-while`                      | `fires`     | `do println(1) while (flag` (`UnclosedHeaders.kt`)                                                                                                           |
| `K01001` | `unclosed-for`                           | `fires`     | `for (x in list` (`UnclosedHeaders.kt`)                                                                                                                      |
| `K01001` | `function-after-unclosed-if`             | `fires`     | `if (flag` (`UnclosedHeaders.kt`)                                                                                                                            |
| `K01001` | `closed-header`                          | `near-miss` | a header over two lines with its `)` (`ListsHeadersAndBodiesAreClean.kt`)                                                                                    |
| `K01001` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`UnclosedHeaders.kt`)                                                                    |
| `K01001` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01001` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01001` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01007` | `while-without-parens`                   | `fires`     | `while { }` (`ConditionHeaderErrors.kt`)                                                                                                                     |
| `K01007` | `if-without-parens`                      | `fires`     | `if { }` (`ConditionHeaderErrors.kt`)                                                                                                                        |
| `K01007` | `do-while-without-parens`                | `fires`     | `do { } while flag` (`ConditionHeaderErrors.kt`)                                                                                                             |
| `K01007` | `missing-parens`                         | `fires`     | `for { }` (`ForHeaderErrors.kt`)                                                                                                                             |
| `K01007` | `parenthesis-on-next-line`               | `near-miss` | the `(` of an `if` on the next line (`ListsHeadersAndBodiesAreClean.kt`)                                                                                     |
| `K01007` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`ConditionHeaderErrors.kt`)                                                              |
| `K01007` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01007` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01007` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01010` | `parameter`                              | `fires`     | `fun parameter(value: ) {}` (`ExpectedType.kt`)                                                                                                              |
| `K01010` | `returned`                               | `fires`     | `fun returned(): {}` (`ExpectedType.kt`)                                                                                                                     |
| `K01010` | `property`                               | `fires`     | `val property: = 1` (`ExpectedType.kt`)                                                                                                                      |
| `K01010` | `constructor`                            | `fires`     | `class Constructor(val x: )` (`ExpectedType.kt`)                                                                                                             |
| `K01010` | `getter-type`                            | `fires`     | `val getter: Int get(): = 1` (`ExpectedType.kt`)                                                                                                             |
| `K01010` | `setter-parameter`                       | `fires`     | `set(value: ) {}` (`ExpectedType.kt`)                                                                                                                        |
| `K01010` | `loop`                                   | `fires`     | `for (x: in list) {}` (`ExpectedType.kt`)                                                                                                                    |
| `K01010` | `destructuring`                          | `fires`     | `val (a: , b) = p` (`ExpectedType.kt`)                                                                                                                       |
| `K01010` | `subject`                                | `fires`     | `when (val y: = x) { else -> {} }` (`ExpectedType.kt`)                                                                                                       |
| `K01010` | `lambda`                                 | `fires`     | `val lambda = { x: -> 1 }` (`ExpectedType.kt`)                                                                                                               |
| `K01010` | `catching`                               | `fires`     | `try {} catch (e: ) {}` (`ExpectedType.kt`)                                                                                                                  |
| `K01010` | `context`                                | `fires`     | `context(a: ) fun context() {}` (`ExpectedType.kt`)                                                                                                          |
| `K01010` | `type-on-next-line`                      | `near-miss` | a type on the line after its `:` (`ListsHeadersAndBodiesAreClean.kt`)                                                                                        |
| `K01010` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`ExpectedType.kt`)                                                                       |
| `K01010` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01010` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01010` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01011` | `missing-while`                          | `fires`     | `do {` (`ConditionHeaderErrors.kt`)                                                                                                                          |
| `K01011` | `nothing-after-do`                       | `fires`     | `do { }` (`ConditionHeaderErrors.kt`)                                                                                                                        |
| `K01011` | `while-on-next-line`                     | `near-miss` | the `while` of a `do` on the next line (`ListsHeadersAndBodiesAreClean.kt`)                                                                                  |
| `K01011` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`ConditionHeaderErrors.kt`)                                                              |
| `K01011` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01011` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01011` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01020` | `after-modifiers`                        | `fires`     | `public @Mark private 5` (`ModifiersWithoutDeclaration.kt`)                                                                                                  |
| `K01020` | `comparison-starts-line`                 | `fires`     | `==` at the start of a line (`ComparisonStartsLine.kt`)                                                                                                      |
| `K01020` | `right-operand`                          | `fires`     | the right operand after such a `==` (`ComparisonStartsLine.kt`)                                                                                              |
| `K01020` | `semicolon-between-declarations`         | `near-miss` | a `;` alone at the top level (`ListsHeadersAndBodiesAreClean.kt`)                                                                                            |
| `K01020` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`ModifiersWithoutDeclaration.kt`)                                                        |
| `K01020` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01020` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01020` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01021` | `stray-parenthesis`                      | `fires`     | `)` (`UnexpectedInStatement.kt`)                                                                                                                             |
| `K01021` | `in-a-member`                            | `fires`     | `]` (`UnexpectedInStatement.kt`)                                                                                                                             |
| `K01021` | `double-semicolon`                       | `fires`     | `init { println(1);; }` (`UnexpectedInStatement.kt`)                                                                                                         |
| `K01021` | `unmatched-brace`                        | `fires`     | a `}` that closes nothing, in a script (`ScriptSyntaxErrors.kt`)                                                                                             |
| `K01021` | `semicolon-alone`                        | `near-miss` | a `;` before and after a statement (`ListsHeadersAndBodiesAreClean.kt`)                                                                                      |
| `K01021` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`UnexpectedInStatement.kt`)                                                              |
| `K01021` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01021` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01021` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01022` | `empty-initializer`                      | `fires`     | an `=` with no expression after it (`UnexpectedInExpression_empty_initializer.kt`)                                                                           |
| `K01022` | `empty-if`                               | `fires`     | `if () { }` (`ConditionHeaderErrors.kt`)                                                                                                                     |
| `K01022` | `empty-while`                            | `fires`     | `while () { }` (`ConditionHeaderErrors.kt`)                                                                                                                  |
| `K01022` | `empty-do-while`                         | `fires`     | `do { } while ()` (`ConditionHeaderErrors.kt`)                                                                                                               |
| `K01022` | `empty-when`                             | `fires`     | `when () { else -> println(1) }` (`ConditionHeaderErrors.kt`)                                                                                                |
| `K01022` | `missing-range`                          | `fires`     | `for (i in ) { }` (`ForHeaderErrors.kt`)                                                                                                                     |
| `K01022` | `operand-on-next-line`                   | `near-miss` | an initializer on the line after its `=` (`ListsHeadersAndBodiesAreClean.kt`)                                                                                |
| `K01022` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`ConditionHeaderErrors.kt`)                                                              |
| `K01022` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01022` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01022` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01023` | `stray-parameter`                        | `fires`     | `fun strayParameter(value: 1) {}` (`ExpectedType.kt`)                                                                                                        |
| `K01023` | `stray-returned`                         | `fires`     | `fun strayReturned(): 1 {}` (`ExpectedType.kt`)                                                                                                              |
| `K01023` | `stray-property`                         | `fires`     | `val strayProperty: 1 = 1` (`ExpectedType.kt`)                                                                                                               |
| `K01023` | `stray-alias`                            | `fires`     | `typealias StrayAlias = 1` (`ExpectedType.kt`)                                                                                                               |
| `K01023` | `type-in-parentheses`                    | `near-miss` | a type that starts with a `(` (`ListsHeadersAndBodiesAreClean.kt`)                                                                                           |
| `K01023` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`ExpectedType.kt`)                                                                       |
| `K01023` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01023` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01023` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01024` | `keyword-before-arguments`               | `fires`     | `enum class WithArguments(val n: Int) { ONE(1), open(2) }` (`SoftKeywordEntryNames.kt`)                                                                      |
| `K01024` | `annotated-keyword-before-arguments`     | `fires`     | `enum class Annotated(val n: Int) { ONE(1), @Mark open(2) }` (`SoftKeywordEntryNames.kt`)                                                                    |
| `K01024` | `keyword-before-body`                    | `fires`     | `enum class WithBody { inline { } }` (`SoftKeywordEntryNames.kt`)                                                                                            |
| `K01024` | `after-modifiers`                        | `fires`     | `public @Mark private 5` in a class body (`ModifiersWithoutDeclaration.kt`)                                                                                  |
| `K01024` | `entry-outside-enum`                     | `fires`     | `class Plain { A }` (`EnumEntryInClassBody.kt`)                                                                                                              |
| `K01024` | `no-comma`                               | `fires`     | `enum class NoComma { X Y }` (`EnumBodyErrors.kt`)                                                                                                           |
| `K01024` | `no-semicolon`                           | `fires`     | `enum class NoSemicolon { X` (`EnumBodyErrors.kt`)                                                                                                           |
| `K01024` | `separated-entries`                      | `near-miss` | entries with commas, and a `;` before the members (`ListsHeadersAndBodiesAreClean.kt`)                                                                       |
| `K01024` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`EnumBodyErrors.kt`)                                                                     |
| `K01024` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01024` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01024` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01026` | `when-branch`                            | `fires`     | `when (x) { 1 -> }` (`MissingBodyOrOperand.kt`)                                                                                                              |
| `K01026` | `when-else`                              | `fires`     | `when (x) { else -> }` (`MissingBodyOrOperand.kt`)                                                                                                           |
| `K01026` | `empty-block`                            | `near-miss` | a branch whose body is `{}` (`ListsHeadersAndBodiesAreClean.kt`)                                                                                             |
| `K01026` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingBodyOrOperand.kt`)                                                               |
| `K01026` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01026` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01026` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01027` | `empty-context-list`                     | `fires`     | `context()` (`EmptyContextParameterList.kt`)                                                                                                                 |
| `K01027` | `parameters`                             | `fires`     | `}` (`MissingListSeparator.kt`)                                                                                                                              |
| `K01027` | `context-parameters`                     | `fires`     | `context(first: Int second: Int) fun contextParameters() {}` (`MissingListSeparator.kt`)                                                                     |
| `K01027` | `setter-parameter`                       | `fires`     | `set(first second) {}` (`MissingListSeparator.kt`)                                                                                                           |
| `K01027` | `trailing-comma`                         | `near-miss` | a comma after the last parameter (`ListsHeadersAndBodiesAreClean.kt`)                                                                                        |
| `K01027` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingListSeparator.kt`)                                                               |
| `K01027` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01027` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01027` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01029` | `kept-parameter-on-next-line`            | `fires`     | `class Two<A` (`ListElementsAfterMissingComma.kt`)                                                                                                           |
| `K01029` | `type-parameters`                        | `fires`     | `class TypeParameters<T U>` (`MissingListSeparator.kt`)                                                                                                      |
| `K01029` | `leading-type-parameter`                 | `fires`     | `class LeadingTypeParameter<, T>` (`MissingListSeparator.kt`)                                                                                                |
| `K01029` | `trailing-comma`                         | `near-miss` | a comma after the last type parameter (`ListsHeadersAndBodiesAreClean.kt`)                                                                                   |
| `K01029` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingListSeparator.kt`)                                                               |
| `K01029` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01029` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01029` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01030` | `kept-type-argument`                     | `fires`     | `val map: Map<Int String> = emptyMap()` (`ListElementsAfterMissingComma.kt`)                                                                                 |
| `K01030` | `kept-projection`                        | `fires`     | `val projection: MutableMap<Int out Number>? = null` (`ListElementsAfterMissingComma.kt`)                                                                    |
| `K01030` | `type-arguments`                         | `fires`     | `val typeArguments: Map<Int String>? = null` (`MissingListSeparator.kt`)                                                                                     |
| `K01030` | `leading-type-argument`                  | `fires`     | `}` (`MissingListSeparator.kt`)                                                                                                                              |
| `K01030` | `no-type-argument`                       | `fires`     | `}` (`MissingListSeparator.kt`)                                                                                                                              |
| `K01030` | `trailing-comma`                         | `near-miss` | a comma after the last type argument (`ListsHeadersAndBodiesAreClean.kt`)                                                                                    |
| `K01030` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingListSeparator.kt`)                                                               |
| `K01030` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01030` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01030` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01032` | `name-after-dot`                         | `fires`     | `import kotlin.` (`ImportErrors.kt`)                                                                                                                         |
| `K01032` | `alias-name`                             | `fires`     | `import kotlin.collections.List as` (`ImportErrors.kt`)                                                                                                      |
| `K01032` | `alias-of-star`                          | `fires`     | `import kotlin.collections.* as all` (`ImportErrors.kt`)                                                                                                     |
| `K01032` | `keyword-in-path`                        | `fires`     | `import kotlin.fun` (`ImportErrors.kt`)                                                                                                                      |
| `K01032` | `import-after-declaration`               | `fires`     | `import kotlin.String as Text` (`ImportErrors.kt`)                                                                                                           |
| `K01032` | `separator-on-next-line`                 | `near-miss` | a `.` and a `*` on the line after the name before them (`HeaderNamesOverSeveralLinesAreClean.kt`)                                                            |
| `K01032` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`ImportErrors.kt`)                                                                       |
| `K01032` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01032` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01032` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01034` | `missing-in`                             | `fires`     | `for (x) { println(1) }` (`ForHeaderErrors.kt`)                                                                                                              |
| `K01034` | `empty-header`                           | `fires`     | `for () { }` (`ForHeaderErrors.kt`)                                                                                                                          |
| `K01034` | `other-word`                             | `fires`     | `for (i of list) { }` (`ForHeaderErrors.kt`)                                                                                                                 |
| `K01034` | `unclosed-before-next`                   | `fires`     | `for (x` (`ForHeaderErrors.kt`)                                                                                                                              |
| `K01034` | `typed-loop-variable`                    | `near-miss` | a loop variable with a type before the `in` (`ListsHeadersAndBodiesAreClean.kt`)                                                                             |
| `K01034` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`ForHeaderErrors.kt`)                                                                    |
| `K01034` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01034` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01034` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01035` | `no-entry-in-declaration`                | `fires`     | `val () = pair` (`DestructuringEntryErrors.kt`)                                                                                                              |
| `K01035` | `annotation-only`                        | `fires`     | `val (@Mark) = pair` (`DestructuringEntryErrors.kt`)                                                                                                         |
| `K01035` | `annotation-before-comma`                | `fires`     | `val (@Mark, a) = pair` (`DestructuringEntryErrors.kt`)                                                                                                      |
| `K01035` | `literal-entry`                          | `fires`     | `val (b, 1) = pair` (`DestructuringEntryErrors.kt`)                                                                                                          |
| `K01035` | `no-entry-in-loop`                       | `fires`     | `for (() in pairs) {}` (`DestructuringEntryErrors.kt`)                                                                                                       |
| `K01035` | `annotation-only-in-loop`                | `fires`     | `for ((@Mark) in pairs) {}` (`DestructuringEntryErrors.kt`)                                                                                                  |
| `K01035` | `annotation-before-comma-in-loop`        | `fires`     | `for ((@Mark, a) in pairs) {}` (`DestructuringEntryErrors.kt`)                                                                                               |
| `K01035` | `literal-entry-in-loop`                  | `fires`     | `for ((b, 1) in pairs) {}` (`DestructuringEntryErrors.kt`)                                                                                                   |
| `K01035` | `no-entry-in-lambda`                     | `fires`     | `val none = { (): Pair<Int, Int> -> 1 }` (`DestructuringEntryErrors.kt`)                                                                                     |
| `K01035` | `annotation-only-in-lambda`              | `fires`     | `val onlyAnnotation = { (@Mark): Pair<Int, Int> -> 1 }` (`DestructuringEntryErrors.kt`)                                                                      |
| `K01035` | `annotation-before-comma-in-lambda`      | `fires`     | `val annotationFirst = { (@Mark, a): Pair<Int, Int> -> 1 }` (`DestructuringEntryErrors.kt`)                                                                  |
| `K01035` | `literal-entry-in-lambda`                | `fires`     | `val literal = { (b, 1): Pair<Int, Int> -> 1 }` (`DestructuringEntryErrors.kt`)                                                                              |
| `K01035` | `destructuring`                          | `fires`     | `val (a b) = p` (`MissingListSeparator.kt`)                                                                                                                  |
| `K01035` | `lambda-destructuring`                   | `fires`     | `val lambdaDestructuring = { (a b): Pair<Int, Int> -> 1 }` (`MissingListSeparator.kt`)                                                                       |
| `K01035` | `leading-entry`                          | `fires`     | `val (, b) = p` (`MissingListSeparator.kt`)                                                                                                                  |
| `K01035` | `no-entry`                               | `fires`     | `val () = p` (`MissingListSeparator.kt`)                                                                                                                     |
| `K01035` | `entries`                                | `near-miss` | soft keywords, annotations, types, a trailing comma and line breaks in the entries of a declaration, a loop and a lambda (`DestructuringEntriesAreClean.kt`) |
| `K01035` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`DestructuringEntryErrors.kt`)                                                           |
| `K01035` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01035` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01035` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01038` | `lambda-parameters`                      | `fires`     | `val lambdaParameters = { a: Int b: Int -> 1 }` (`MissingListSeparator.kt`)                                                                                  |
| `K01038` | `trailing-comma`                         | `near-miss` | a comma after the last lambda parameter (`ListsHeadersAndBodiesAreClean.kt`)                                                                                 |
| `K01038` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingListSeparator.kt`)                                                               |
| `K01038` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01038` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01038` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01039` | `after-if`                               | `fires`     | `if (x)` (`MissingBodyOrOperand.kt`)                                                                                                                         |
| `K01039` | `after-else`                             | `fires`     | `if (x) println(1) else` (`MissingBodyOrOperand.kt`)                                                                                                         |
| `K01039` | `empty-branch`                           | `near-miss` | a `;` as the whole branch (`ListsHeadersAndBodiesAreClean.kt`)                                                                                               |
| `K01039` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingBodyOrOperand.kt`)                                                               |
| `K01039` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01039` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01039` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01045` | `label`                                  | `fires`     | `l@` (`MissingBodyOrOperand.kt`)                                                                                                                             |
| `K01045` | `labeled-loop`                           | `near-miss` | a label with a loop after it (`ListsHeadersAndBodiesAreClean.kt`)                                                                                            |
| `K01045` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingBodyOrOperand.kt`)                                                               |
| `K01045` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01045` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01045` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01046` | `when-branch-before-next`                | `fires`     | a `->` with no condition before it (`MissingBodyOrOperand.kt`)                                                                                               |
| `K01046` | `when-guard`                             | `fires`     | `when (x) { is Int if -> println(1)` (`MissingBodyOrOperand.kt`)                                                                                             |
| `K01046` | `guard-with-condition`                   | `near-miss` | a guard with its condition (`ListsHeadersAndBodiesAreClean.kt`)                                                                                              |
| `K01046` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingBodyOrOperand.kt`)                                                               |
| `K01046` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01046` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01046` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01047` | `kept-constraint`                        | `fires`     | `fun <T, U> constrained(t: T, u: U) where T : Any U : Any {}` (`ListElementsAfterMissingComma.kt`)                                                           |
| `K01047` | `function`                               | `fires`     | `fun function(value: T) where T : Any {}` (`ConstraintsWithoutTypeParameters.kt`)                                                                            |
| `K01047` | `property`                               | `fires`     | `val property: Int where T : Any get() = 1` (`ConstraintsWithoutTypeParameters.kt`)                                                                          |
| `K01047` | `class`                                  | `fires`     | `class NoParameters where Int : Any` (`ConstraintsWithoutTypeParameters.kt`)                                                                                 |
| `K01047` | `anonymous-function`                     | `fires`     | `val anonymous = fun (x: Int) where Int : Any {}` (`ConstraintsWithoutTypeParameters.kt`)                                                                    |
| `K01047` | `constraints`                            | `fires`     | `class Constraints<T, U> where T : Any U : Any` (`MissingListSeparator.kt`)                                                                                  |
| `K01047` | `own-type-parameters`                    | `near-miss` | a function and a property with type parameters of their own (`ConstraintsWithoutTypeParameters.kt`)                                                          |
| `K01047` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`ConstraintsWithoutTypeParameters.kt`)                                                   |
| `K01047` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01047` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01047` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01048` | `arguments`                              | `fires`     | `arguments(1 2)` (`MissingListSeparator.kt`)                                                                                                                 |
| `K01048` | `named`                                  | `fires`     | `named(a = 1 b = 2)` (`MissingListSeparator.kt`)                                                                                                             |
| `K01048` | `trailing-comma`                         | `near-miss` | a comma after the last argument (`ListsHeadersAndBodiesAreClean.kt`)                                                                                         |
| `K01048` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingListSeparator.kt`)                                                               |
| `K01048` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01048` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01048` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01049` | `kept-index`                             | `fires`     | `fun indices(table: Array<IntArray>) = table[1 2]` (`ListElementsAfterMissingComma.kt`)                                                                      |
| `K01049` | `indices`                                | `fires`     | `println(a[1 2])` (`MissingListSeparator.kt`)                                                                                                                |
| `K01049` | `leading-index`                          | `fires`     | `println(a[, 1])` (`MissingListSeparator.kt`)                                                                                                                |
| `K01049` | `no-index`                               | `fires`     | `println(a[])` (`MissingListSeparator.kt`)                                                                                                                   |
| `K01049` | `trailing-comma`                         | `near-miss` | a comma after the last index (`ListsHeadersAndBodiesAreClean.kt`)                                                                                            |
| `K01049` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingListSeparator.kt`)                                                               |
| `K01049` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01049` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01049` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01050` | `empty-list`                             | `fires`     | `@[] fun emptyList() {}` (`MalformedAnnotations.kt`)                                                                                                         |
| `K01050` | `empty-list-on-type`                     | `fires`     | `val emptyListOnType: @[] Int = 1` (`MalformedAnnotations.kt`)                                                                                               |
| `K01050` | `nothing-on-type`                        | `fires`     | `val nothingOnType: @ = 1` (`MalformedAnnotations.kt`)                                                                                                       |
| `K01050` | `empty-targeted-list`                    | `fires`     | `class EmptyTargetedList(@get:[] val x: Int)` (`MalformedAnnotations.kt`)                                                                                    |
| `K01050` | `annotation-shapes`                      | `near-miss` | lists and generic annotations before every kind of declaration (`AnnotationShapesBeforeDeclarationsAreClean.kt`)                                             |
| `K01050` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MalformedAnnotations.kt`)                                                               |
| `K01050` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01050` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01050` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01058` | `kept-parameter`                         | `fires`     | `val function: (Int String) -> Unit = { _, _ -> }` (`ListElementsAfterMissingComma.kt`)                                                                      |
| `K01058` | `kept-context-type`                      | `fires`     | `val contextual: (context(Int String) () -> Unit)? = null` (`ListElementsAfterMissingComma.kt`)                                                              |
| `K01058` | `function-type`                          | `fires`     | `val functionType: ((Int String) -> Unit)? = null` (`MissingListSeparator.kt`)                                                                               |
| `K01058` | `trailing-comma`                         | `near-miss` | a comma after the last parameter type (`ListsHeadersAndBodiesAreClean.kt`)                                                                                   |
| `K01058` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingListSeparator.kt`)                                                               |
| `K01058` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01058` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01058` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01061` | `property`                               | `fires`     | `a.val` (`MissingMemberNameAfterDot.kt`)                                                                                                                     |
| `K01061` | `type`                                   | `fires`     | `a.class` (`MissingMemberNameAfterDot.kt`)                                                                                                                   |
| `K01061` | `operator`                               | `fires`     | `a.in` (`MissingMemberNameAfterDot.kt`)                                                                                                                      |
| `K01061` | `nothing`                                | `fires`     | `a.` (`MissingMemberNameAfterDot.kt`)                                                                                                                        |
| `K01061` | `declaration-on-next-line`               | `fires`     | `val second = first.` (`MissingMemberNameAfterDot.kt`)                                                                                                       |
| `K01061` | `statement-on-next-line`                 | `fires`     | `a.` (`MissingMemberNameAfterDot.kt`)                                                                                                                        |
| `K01061` | `name-on-next-line`                      | `near-miss` | a member name on the line after its `.` (`ListsHeadersAndBodiesAreClean.kt`)                                                                                 |
| `K01061` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingMemberNameAfterDot.kt`)                                                          |
| `K01061` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01061` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01061` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01062` | `safe`                                   | `fires`     | `a?.val` (`MissingMemberNameAfterDot.kt`)                                                                                                                    |
| `K01062` | `name-on-next-line`                      | `near-miss` | a member name on the line after its `?.` (`ListsHeadersAndBodiesAreClean.kt`)                                                                                |
| `K01062` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingMemberNameAfterDot.kt`)                                                          |
| `K01062` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01062` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01062` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01069` | `leading-argument`                       | `fires`     | `leadingArgument(, 1)` (`MissingListSeparator.kt`)                                                                                                           |
| `K01069` | `arguments-only`                         | `near-miss` | arguments with a comma after the last one (`ListsHeadersAndBodiesAreClean.kt`)                                                                               |
| `K01069` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`MissingListSeparator.kt`)                                                               |
| `K01069` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01069` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01069` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |
| `K01073` | `second-property`                        | `fires`     | `val a = 1 val b = 2` (`StatementsOnOneLine.kt`)                                                                                                             |
| `K01073` | `second-literal`                         | `fires`     | `1 2 3` (`StatementsOnOneLine.kt`)                                                                                                                           |
| `K01073` | `second-value-in-a-lambda`               | `fires`     | `{ 1 2 }` (`StatementsOnOneLine.kt`)                                                                                                                         |
| `K01073` | `call-after-a-class`                     | `fires`     | `class Local {} println(1)` (`StatementsOnOneLine.kt`)                                                                                                       |
| `K01073` | `second-member`                          | `fires`     | `val a = 1 val b = 2` (`StatementsOnOneLine.kt`)                                                                                                             |
| `K01073` | `second-top-level-property`              | `fires`     | `val first = 1 val second = 2` (`StatementsOnOneLine.kt`)                                                                                                    |
| `K01073` | `a-line-break-in-a-comment-ends-no-line` | `fires`     | a declaration after a comment that holds the line break (`StatementsOnOneLine.kt`)                                                                           |
| `K01073` | `after-expression-body`                  | `fires`     | `fun local() = 1; local()` (`StatementAfterLocalFunction.kt`)                                                                                                |
| `K01073` | `declaration-after-expression-body`      | `fires`     | `fun local() = 1; val x = local()` (`StatementAfterLocalFunction.kt`)                                                                                        |
| `K01073` | `semicolon-after-block-body`             | `near-miss` | a `;` after a local function with a block body (`StatementAfterLocalFunction.kt`)                                                                            |
| `K01073` | `code-after-the-fault`                   | `recovery`  | each fault is reported once and the declarations after it are kept (`StatementAfterLocalFunction.kt`)                                                        |
| `K01073` | -                                        | `unknown`   | the rule reads tokens only and resolves no name or type                                                                                                      |
| `K01073` | -                                        | `gate`      | the tokens are wrong at every supported language level                                                                                                       |
| `K01073` | -                                        | `binary`    | the rule reads source tokens, never a class file                                                                                                             |

## Failure paths

- Single-token `ERROR` nodes and a 256-unit fuel guard support recovery.
  A `package` directive in statement position is recovered as one
  `ERROR` node through the end of the statement (`SPC-0190`).
  `context_kind` in `crates/vlie-parser/src/parser/core/errors.rs`
  asserts in debug builds if `context_error_code` is unset. In release
  builds the expectation reports `K01020` as a catch-all (`REQ-7600`).
- `K01001`, `K01002`, `K01003`, `K01005`, `K01008`, `K01011`: the
  diagnostic is recorded without skipping a token; the node completes at
  the current offset and the enclosing rule resumes under the fuel
  guard.
- `K01004`, `K01060`: recorded without skipping; receiver parsing
  continues with the name or treats the preceding type as the
  function-type receiver.
- `K01006`, `K01007`, `K01009`, `K01012`–`K01019`, `K01050`: the
  offending token is wrapped in an `ERROR` node and skipped so the
  construct continues (an absent body parses as empty).
- `K01010`: an empty `ERROR` node takes the place of the type. `K01023`:
  the `ERROR` node there holds the skipped token. Both lower to an error
  type, so nothing is inferred in its place. `K01022`, `K01045`: the
  Pratt parser stops when no expression starts at the current token. The
  required-expression entry point after `=`, `by`, or a compound
  assignment operator emits `K01022` with an empty `ERROR` node and
  leaves the current token for the enclosing construct. HIR lowers a
  missing property initializer represented by this node as
  `Some(Expr::Missing)`. `K01059`: type parsing continues with the
  parsed side.
- For unexpected tokens, list, body, and clause codes `K01020`,
  `K01021`, `K01024`–`K01044`, `K01046`–`K01049`, and `K01055`–`K01058`
  wrap and bump the offending token and resume at the construct's
  synchronization set.
- `K01051`, `K01053`, `K01054`: the Pratt loop retains the left-hand
  side as the elvis, cast, or range result. `K01052`: the Pratt loop
  continues at the next token. `K01061`, `K01062`: the postfix loop
  continues on the base expression. `K01063`: the partial `try`
  expression is returned.
- `K01064`: the standalone `super` lowers as an error value. `K01065`:
  the assignment lowers so surrounding branches keep analyzing.
  `K01066`: the parentheses are unwrapped to reach the inner target.
  `K01067`: an error-typed `else` branch is synthesized so the `if`
  expression continues typing.
- `K01068`: `throw` stays as an `ERROR`-wrapped expression. `K01069`:
  the empty argument slot is skipped. `K01070`: the empty parentheses
  stay as an `ERROR` node. `K01071`: the declaration is parsed and
  attached for navigation while the function body types as an error
  expression. `K01072`: the label is parsed as if it followed the
  keyword directly. `K01073`: a keyword starts the next statement or
  declaration, and any other statement start is wrapped in an `ERROR`
  node with the tokens up to the end of the line, `;` or a brace.
