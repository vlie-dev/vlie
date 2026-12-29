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

| Field                         | Value                                                                                                                              |
| ----------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- |
| Implemented codes (`kind.rs`) | **73** (`72 Error`, `1 Warning` default / feature-gated `K01066`, `0 Information`, `0 Hint`): `K01001`–`K01073`                    |
| Emitting crate                | `vlie-parser` (`parser/kotlin/` and `parser/core.rs` for 69 parser codes; `analysis/kotlin/syntax_shape.rs` for `K01064`–`K01067`) |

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
  1-to-1 to `kotlinc` keys. Java (`J`) and Kotlin (`K`) catalogs are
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
  (`crates/vlie-parser/src/parser/core.rs`). A missing typealias `=`
  points at the current token, matching kotlinc. Block-close recovery,
  the trailing `while` header of a `do` loop, and a missing member name
  after `.` or `?.`, label name, package name, import path, constructor
  delegation call, `catch` or `finally` clause and `when` body use the
  same preceding-token anchor.
- A required delimiter or keyword names its own code, so the code of an
  enclosing block or construct never stands in for it.
- A `:` that introduces a declared type calls for one: every such
  position parses it through `parse_type_clause` or
  `expect_declared_type` (`types/01_public_api.rs`).
- As in kotlinc, `super<` with no `>` after its type is not a qualifier:
  the `<` is the comparison operator.
- As in kotlinc, a `while`, `do` or `for` without its `(` reads no
  condition or header, and a `do` loop without `while` reads no
  condition. A `when` entry whose condition read nothing gets `K01025`,
  or `K01026` after a comma, instead of `K01012`.
- `error_diagnostic` records at most one non-bump diagnostic per byte
  offset and caps parser errors at `MAX_ERRORS_PER_FILE` (100).
  `error_and_bump_context_diagnostic` wraps the unexpected token in an
  `ERROR` node and advances past it.

### Expected-token codes

| Code     | Name                            | Trigger                                                                                                                                                                                                                                                                        | Message                                                                                                                  |
| -------- | ------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ------------------------------------------------------------------------------------------------------------------------ |
| `K01001` | `ExpectedRParen`                | A `(`-opened group (condition, loop header, `when` subject, parameter list, `catch` header, accessor parameter, call arguments, destructuring, context list, parenthesized or function type) meets another token where `)` is required; `kotlinc` `expecting ')'` (`REQ-5551`) | `"A closing parenthesis ')' is required to close the '(' opened here. Add ')'."`                                         |
| `K01002` | `ExpectedRBracket`              | An index, annotation-array, bracketed destructuring, or `contract [...]` group meets another token where `]` is required; `kotlinc` `expecting ']'` (`REQ-5552`)                                                                                                               | `"A closing bracket ']' is required to close the '[' opened here. Add ']'."`                                             |
| `K01003` | `ExpectedRBrace`                | `kt_expect_block_close(had_content)` finds no `}` for a class, function, `when`, or lambda block; at EOF emits one diagnostic (`context_kind` when `had_content` is true, or `context_kind_or(KExpectedRBrace)` when empty); `kotlinc` `expecting '}'` (`REQ-5553`)            | `"A closing brace '}' is required to close the block opened here. Add '}'."`                                             |
| `K01004` | `ExpectedDot`                   | An extension function or property receiver type, parenthesized or not, is not followed by `.` (or `?.`) before the member name (`REQ-5554`)                                                                                                                                    | `"A '.' is required to access a member of the parenthesized expression. Insert '.' before the member name."`             |
| `K01005` | `ExpectedArrow`                 | `parse_function_type` committed by a named-parameter pattern `IDENT : TYPE` finds no `->` (`REQ-5555`)                                                                                                                                                                         | `"A lambda or function type requires '->' after its parameter list. Add '->' before the body."`                          |
| `K01006` | `ExpectedLBrace`                | A class body, `init`, `try`, `catch`, `finally`, or `when` is not followed by `{` (`REQ-5556`)                                                                                                                                                                                 | `"A block body must start with '{'. Add '{' to open the body."`                                                          |
| `K01007` | `ExpectedLParen`                | A function, anonymous function, primary or secondary constructor, `catch`, `if`, `while`, `do`-loop `while`, or `for` is not followed by `(` (`REQ-5557`)                                                                                                                      | `"'if', 'while', and 'for' must be followed by '(' enclosing the condition. Add '('."`                                   |
| `K01008` | `ExpectedGt`                    | A type-argument or type-parameter list in a type or declaration position reaches EOF or an illegal token before `>`; `kotlinc` `expecting '>'` (`REQ-5558`)                                                                                                                    | `"A type argument list must be closed with '>'. Add '>'."`                                                               |
| `K01009` | `ExpectedIdentifier`            | A class, function, property, or type-parameter name position holds a non-`IDENT` token (`REQ-5559`)                                                                                                                                                                            | `"An identifier (name) is required here. Provide a valid name."`                                                         |
| `K01010` | `ExpectedType`                  | A position that calls for a type, such as after the `:` of a property, backing field, parameter, accessor, `catch` parameter, loop variable, lambda parameter, destructuring entry, `when` subject or return type, holds a token outside the type-start set (`REQ-5560`)       | `"A type is required here. Provide a type name, a nullable type 'T?', or a function type '(T) -> U'."`                   |
| `K01011` | `ExpectedWhileKeyword`          | A `do` body is not followed by `while` (`REQ-5561`)                                                                                                                                                                                                                            | `"A 'do' loop must end with 'while (condition)'. Add 'while (...)' after the body."`                                     |
| `K01012` | `ExpectedWhenArrow`             | A `when` entry condition, or `else`, is not followed by `->` (`REQ-5562`)                                                                                                                                                                                                      | `"A 'when' entry requires '->' between its condition and body. Add '->'."`                                               |
| `K01013` | `ExpectedClassName`             | `class` or `interface` is not followed by `IDENT` (`REQ-5563`)                                                                                                                                                                                                                 | `"A class or interface declaration must have a name. Provide a name after 'class' or 'interface'."`                      |
| `K01014` | `ExpectedTypeAliasName`         | `typealias` is not followed by `IDENT` (`REQ-5564`)                                                                                                                                                                                                                            | `"A typealias must have a name. Provide a name after 'typealias'."`                                                      |
| `K01015` | `ExpectedPackageName`           | `package` is not followed by a token that can begin a dotted name (`REQ-5565`)                                                                                                                                                                                                 | `"The 'package' directive must be followed by a package name. Provide the dotted package name."`                         |
| `K01016` | `ExpectedImportPath`            | `import` is not followed by a token that can begin an import path (`REQ-5566`)                                                                                                                                                                                                 | `"An 'import' must be followed by a qualified name, optionally ending with '*' or 'as alias'. Provide the import path."` |
| `K01017` | `ExpectedConstructorDelegation` | A secondary constructor's `:` is followed by neither `this` nor `super` (`REQ-5567`)                                                                                                                                                                                           | `"A secondary constructor must delegate with 'this(...)' or 'super(...)' after ':'. Add the delegation call."`           |
| `K01018` | `ExpectedEq`                    | A `typealias` declaration or full-form destructuring property is not followed by `=` (`REQ-5568`)                                                                                                                                                                              | `"A typealias requires '=' between the alias name and the aliased type. Add '='."`                                       |
| `K01019` | `ExpectedLabelName`             | `return@`, `break@`, or `continue@` is not followed by `IDENT` (`REQ-5569`)                                                                                                                                                                                                    | `"A labeled jump ('return@', 'break@', 'continue@') needs a label name after '@'. Provide the label."`                   |

### Unexpected-token codes

| Code     | Name                                | Trigger                                                                                                                                                                                            | Message                                                                                                                                              |
| -------- | ----------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------- |
| `K01020` | `UnexpectedInDeclaration`           | A token at top-level declaration position is neither in the declaration-start set nor a modifier (`REQ-5570`)                                                                                      | `"This token cannot start a declaration. Use a declaration (class, fun, val, var, object, typealias) or a modifier."`                                |
| `K01021` | `UnexpectedInStatement`             | The block-statement dispatcher (`statements/00_block_and_dispatch.rs`) finds no statement or expression start (`REQ-5571`)                                                                         | `"This token cannot start a statement. Use a statement, expression, declaration, or control-flow construct."`                                        |
| `K01022` | `UnexpectedInExpression`            | No expression-start branch matches in `expressions/03_prefix_parsing.rs`, the Pratt loop, or a required expression after `=`, `by`, or an assignment operator (`parse_required_expr`) (`REQ-5572`) | `"This token cannot start an expression. Use a literal, identifier, operator, or control-flow expression."`                                          |
| `K01023` | `UnexpectedInType`                  | No grammar position reports it: a type position that holds no type start reports `K01010` (`REQ-5573`)                                                                                             | `"This token cannot start a type. Use a type name, a function type '(T) -> U', or a nullable type 'T?'."`                                            |
| `K01024` | `UnexpectedInClassBody`             | A token inside a class body is not a valid member-declaration start (`REQ-5574`)                                                                                                                   | `"This token is not valid inside a class body. Use a property, function, init block, companion object, or nested class."`                            |
| `K01025` | `UnexpectedInWhenBody`              | A token in a `when` body is not `else`, a condition start, `}`, or EOF (`REQ-5575`)                                                                                                                | `"This token is not valid in a 'when' body. Entries take the form 'condition -> body' or 'else -> body'."`                                           |
| `K01026` | `UnexpectedInWhenEntry`             | A token in a `when` entry cannot begin a condition (`REQ-5576`)                                                                                                                                    | `"This token is not valid as a 'when' condition. Use an expression, 'is Type', 'in range', or 'else'."`                                              |
| `K01027` | `UnexpectedInParameterList`         | A token cannot begin or continue a value parameter, or a `context(...)` list is empty (`REQ-5577`)                                                                                                 | `"This token is not valid in a parameter list. Parameters take the form 'name: Type' or 'modifier name: Type = default'."`                           |
| `K01028` | `UnexpectedInClassParameterList`    | A token cannot begin or continue a primary-constructor parameter (`REQ-5578`)                                                                                                                      | `"This token is not valid in a primary constructor parameter list. Class parameters take the form '(val/var)? name: Type (= default)?'."`            |
| `K01029` | `UnexpectedInTypeParameterList`     | A token cannot begin a type parameter (`REQ-5579`)                                                                                                                                                 | `"This token is not valid as a type parameter. Type parameters are identifiers, optionally with variance ('in'/'out') or bounds (': Type')."`        |
| `K01030` | `UnexpectedInTypeArgumentList`      | A token cannot begin a type argument (`REQ-5580`)                                                                                                                                                  | `"This token is not valid as a type argument. Use a type name, a nullable type, or '*' for a star projection."`                                      |
| `K01031` | `UnexpectedInAnnotationArgument`    | A token cannot continue an annotation argument list (`REQ-5581`)                                                                                                                                   | `"This token is not valid in an annotation argument list. Check for a missing comma or an extra token."`                                             |
| `K01032` | `UnexpectedInImport`                | A token cannot continue an import path (`REQ-5582`)                                                                                                                                                | `"This token is not valid in an import path. Import paths are identifiers separated by '.', optionally ending with '*' or 'as Alias'."`              |
| `K01033` | `UnexpectedInSuperTypeList`         | A token cannot begin a supertype entry (`REQ-5583`)                                                                                                                                                | `"This token is not valid as a super type. Use a class or interface name, optionally with constructor arguments '(...)' or a delegation 'by expr'."` |
| `K01034` | `UnexpectedInForHeader`             | A token cannot continue a `for`-loop header (`REQ-5584`)                                                                                                                                           | `"This token is not valid in a for-loop header. Use 'for (val? name in iterable)' or 'for ((a, b) in iterable)'."`                                   |
| `K01035` | `UnexpectedInDestructuringPattern`  | A token cannot continue a destructuring component (`REQ-5585`)                                                                                                                                     | `"This token is not valid in a destructuring declaration. Components are identifiers or '_', optionally with a type annotation."`                    |
| `K01036` | `UnexpectedAfterCallableRef`        | After `::`, the token is not `IDENT`, `class`, or `<` (`REQ-5586`)                                                                                                                                 | `"After '::', provide a member name, 'class', or '<T>' for a generic reference (e.g. 'String::length', 'String::class', '::println')."`              |
| `K01037` | `UnexpectedInStringTemplate`        | Inside `${ ... }`, expression parsing fails and the token is not `}` (`REQ-5587`)                                                                                                                  | `"This token is not valid inside a string interpolation '${ }'. Provide a valid expression."`                                                        |
| `K01038` | `UnexpectedInLambdaParameters`      | A token cannot begin or continue a lambda parameter (`REQ-5588`)                                                                                                                                   | `"This token is not valid as a lambda parameter. Lambda parameters are identifiers with optional type annotations, e.g. '{ x: Int -> ... }'."`       |
| `K01039` | `UnexpectedInIfBody`                | After an `if` condition, the body fails to parse and the token is not `else`, `}`, or EOF (`REQ-5589`)                                                                                             | `"This token is not valid as the body of an 'if'. Provide an expression, a statement, or a block."`                                                  |
| `K01040` | `UnexpectedInWhileBody`             | The body after `while (condition)` fails to parse (`REQ-5590`)                                                                                                                                     | `"This token is not valid as the body of a 'while' loop. Provide a block or a single statement."`                                                    |
| `K01041` | `UnexpectedInForBody`               | The body after `for (header)` fails to parse (`REQ-5591`)                                                                                                                                          | `"This token is not valid as the body of a 'for' loop. Provide a block or a single statement."`                                                      |
| `K01042` | `UnexpectedInDoBody`                | The body after `do` fails to parse (`REQ-5592`)                                                                                                                                                    | `"This token is not valid as the body of a 'do-while' loop. Provide a block or a single statement."`                                                 |
| `K01043` | `UnexpectedInTryBlock`              | A statement inside a `try` block fails to parse (`REQ-5593`)                                                                                                                                       | `"This token is not valid inside a 'try' block. Provide a valid statement."`                                                                         |
| `K01044` | `UnexpectedInCatchClause`           | A `catch` parameter `(name: ExceptionType)` fails to parse (`REQ-5594`)                                                                                                                            | `"This token is not valid in a 'catch' clause. Use 'catch (name: ExceptionType)'."`                                                                  |
| `K01045` | `UnexpectedInPrimaryExpression`     | No primary-expression branch matches (`REQ-5595`)                                                                                                                                                  | `"This token cannot start an expression. Provide a literal, identifier, call, control-flow expression, or operator."`                                |
| `K01046` | `UnexpectedInWhenCondition`         | Inside a `when` condition, `is` has no type or `in` has no operand (`REQ-5596`)                                                                                                                    | `"This token is not valid in a 'when' condition. Use an expression, 'is Type', 'in range', or 'else'."`                                              |
| `K01047` | `UnexpectedInTypeConstraintList`    | A `where` bound after `:` fails to parse as a type (`REQ-5597`)                                                                                                                                    | `"This token is not valid in a 'where' clause. Constraints take the form 'T : TypeBound'; provide a valid type as the bound."`                       |
| `K01048` | `UnexpectedInCallArguments`         | A token cannot begin a call argument (`REQ-5598`)                                                                                                                                                  | `"This token is not valid in an argument list. Arguments are expressions, named arguments 'name = expr', or spreads '*expr'."`                       |
| `K01049` | `UnexpectedInIndexArguments`        | A token inside `[...]` cannot begin an index expression (`REQ-5599`)                                                                                                                               | `"This token is not valid inside '[...]'. Provide a valid index expression."`                                                                        |
| `K01050` | `AnnotationWithoutName`             | After `@` and an optional `target:`, the token is not `IDENT` (`REQ-5600`)                                                                                                                         | `"'@' must be followed by an annotation name (an identifier). Provide a valid name after '@'."`                                                      |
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
| `K01061` | `ExpectedIdentAfterDot`             | In `expressions/04_postfix_suffixes.rs`, `.` is not followed by `IDENT` (`REQ-5611`)                                                                                                               | `"After '.', provide a member name (property, method, or nested class). Remove the invalid token."`                                                  |
| `K01062` | `ExpectedIdentAfterSafeDot`         | In `expressions/04_postfix_suffixes.rs`, `?.` is not followed by `IDENT` (`REQ-5612`)                                                                                                              | `"After '?.', provide a member name (property, method, or nested class). Remove the invalid token."`                                                 |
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
  after a member or top-level property. A line break inside a comment
  ends no line. A token that starts no statement gets the code of the
  construct it stands in. Message:
  `"Two statements or declarations on one line need a ';' between them. Add ';', or start a new line."`.

### Syntax-analysis shape codes

Emitted by `crates/vlie-parser/src/analysis/kotlin/syntax_shape.rs`
during `syntax_check_diagnostics`:

- **`K01064` `SuperIsNotAnExpression`** (`REQ-5614`): A `KT_SUPER_EXPR`
  node, in any number of parentheses, is not the receiver of a member
  call. A receiver is the first child of a `KT_DOT_EXPR`
  (`super.member`) or `KT_SAFE_ACCESS_EXPR` (`super?.member`, which
  defers to `K12003` in `vlie-infer`) with a member after it (`super.`
  has none), of an index or range expression, or of an arithmetic or
  ordering binary expression; the operand of a unary operator; or the
  right operand of `in` and `!in`. Message:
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
| `K01009` | `unexpected-token`               | fires and recovery: a number as a property, function or object name; the initializer, body and next declaration still parse (`ExpectedIdentifier_unexpected_token.kt`)      |
| `K01009` | `name-left-out`                  | fires: `val`, `object` or `fun` with no name before `=` or `{` (`ExpectedIdentifier_name_left_out.kt`)                                                                      |
| `K01009` | `name-not-required`              | near miss: a companion object, an object literal and an anonymous function (`ExpectedIdentifier_name_not_required_negative.kt`)                                             |
| `K01009` | -                                | unknown: parser rule reads tokens only; no name, type, or constant resolution                                                                                               |
| `K01009` | -                                | gate: unconditional across all Kotlin language versions                                                                                                                     |
| `K01009` | -                                | binary: parser rule reads source tokens only, never class files                                                                                                             |
| `K01009` | -                                | configured: fixed `Error` severity; non-configurable                                                                                                                        |
| `K01009` | -                                | suppressed: fixed `Error` severity; non-suppressible                                                                                                                        |
| `K01013` | `unexpected-token`               | fires and recovery: a number in place of a class or interface name; the body and next declaration still parse (`ExpectedClassName_unexpected_token.kt`)                     |
| `K01013` | `name-left-out`                  | fires and recovery: `class` before `{` or before a declaration on the next line, which still parses (`ExpectedClassName_name_left_out.kt`)                                  |
| `K01013` | `soft-keyword-name`              | near miss: a soft keyword or a quoted keyword names a class or interface (`ExpectedClassName_soft_keyword_name_negative.kt`)                                                |
| `K01013` | -                                | unknown: parser rule reads tokens only; no name, type, or constant resolution                                                                                               |
| `K01013` | -                                | gate: unconditional across all Kotlin language versions                                                                                                                     |
| `K01013` | -                                | binary: parser rule reads source tokens only, never class files                                                                                                             |
| `K01013` | -                                | configured: fixed `Error` severity; non-configurable                                                                                                                        |
| `K01013` | -                                | suppressed: fixed `Error` severity; non-suppressible                                                                                                                        |
| `K01014` | `unexpected-token`               | fires and recovery: a number in place of an alias name; the aliased type still parses (`ExpectedTypeAliasName_unexpected_token.kt`)                                         |
| `K01014` | `name-left-out`                  | fires: `typealias` before `=` (`ExpectedTypeAliasName_name_left_out.kt`)                                                                                                    |
| `K01014` | `soft-keyword-name`              | near miss: a soft keyword or a quoted keyword names an alias (`ExpectedClassName_soft_keyword_name_negative.kt`)                                                            |
| `K01014` | -                                | unknown: parser rule reads tokens only; no name, type, or constant resolution                                                                                               |
| `K01014` | -                                | gate: unconditional across all Kotlin language versions                                                                                                                     |
| `K01014` | -                                | binary: parser rule reads source tokens only, never class files                                                                                                             |
| `K01014` | -                                | configured: fixed `Error` severity; non-configurable                                                                                                                        |
| `K01014` | -                                | suppressed: fixed `Error` severity; non-suppressible                                                                                                                        |
| `K01068` | `missing-expression-at-brace`    | fires: `throw` followed by a line break and `}` (`ThrowMissingExpression.kt`)                                                                                               |
| `K01068` | `missing-expression-before-val`  | fires and recovery: `throw` followed by a line break and a local `val` declaration; the `val` and following statement still parse and analyze (`ThrowMissingExpression.kt`) |
| `K01068` | `missing-expression-before-else` | fires: `throw` as an `if` branch followed by a line break and `else` (`ThrowMissingExpression.kt`)                                                                          |
| `K01068` | `operand-after-line-break`       | near miss: `throw` followed by a line break (or comment and line break) and a valid expression (`ThrowOperandAfterLineBreakIsClean.kt`)                                     |
| `K01068` | -                                | unknown: parser rule reads tokens only; no name, type, or constant resolution                                                                                               |
| `K01068` | -                                | gate: unconditional across all Kotlin language versions                                                                                                                     |
| `K01068` | -                                | binary: parser rule reads source tokens only, never class files                                                                                                             |
| `K01068` | -                                | configured: fixed `Error` severity; non-configurable                                                                                                                        |
| `K01068` | -                                | suppressed: fixed `Error` severity; non-suppressible                                                                                                                        |

Expected-token codes:

| Code     | Condition                   | Kind        | What the fixture shows                                                                                                           |
| -------- | --------------------------- | ----------- | -------------------------------------------------------------------------------------------------------------------------------- |
| `K01001` | `call-arguments`            | `fires`     | the fault in the call arguments form (`ExpectedRParen_call_arguments.kt`)                                                        |
| `K01001` | `catch-header`              | `fires`     | the fault in the catch header form (`ExpectedRParen_catch_header.kt`)                                                            |
| `K01001` | `class-parameter-list`      | `fires`     | the fault in the class parameter list form (`ExpectedRParen_class_parameter_list.kt`)                                            |
| `K01001` | `destructuring`             | `fires`     | the fault in the destructuring form (`ExpectedRParen_destructuring.kt`)                                                          |
| `K01001` | `do-while-condition`        | `fires`     | the fault in the do while condition form (`ExpectedRParen_do_while_condition.kt`)                                                |
| `K01001` | `for-header`                | `fires`     | the fault in the for header form (`ExpectedRParen_for_header.kt`)                                                                |
| `K01001` | `function-type-parameters`  | `fires`     | the fault in the function type parameters form (`ExpectedRParen_function_type_parameters.kt`)                                    |
| `K01001` | `if-condition`              | `fires`     | the fault in the if condition form (`ExpectedRParen_if_condition.kt`)                                                            |
| `K01001` | `parameter-list`            | `fires`     | the fault in the parameter list form (`ExpectedRParen_parameter_list.kt`)                                                        |
| `K01001` | `parenthesized-expression`  | `fires`     | the fault in the parenthesized expression form (`ExpectedRParen_parenthesized_expression.kt`)                                    |
| `K01001` | `parenthesized-type`        | `fires`     | the fault in the parenthesized type form (`ExpectedRParen_parenthesized_type.kt`)                                                |
| `K01001` | `setter-parameter`          | `fires`     | the fault in the setter parameter form (`ExpectedRParen_setter_parameter.kt`)                                                    |
| `K01001` | `when-subject`              | `fires`     | the fault in the when subject form (`ExpectedRParen_when_subject.kt`)                                                            |
| `K01001` | `while-condition`           | `fires`     | the fault in the while condition form (`ExpectedRParen_while_condition.kt`)                                                      |
| `K01001` | `closed-groups`             | `near-miss` | correct code: closed groups (`ExpectedRParen_closed_groups.kt`)                                                                  |
| `K01001` | `closed-headers`            | `near-miss` | correct code: closed headers (`ExpectedRParen_closed_headers.kt`)                                                                |
| `K01001` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedRParen_call_arguments.kt`)           |
| `K01001` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01001` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01001` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01002` | `annotation-array`          | `fires`     | the fault in the annotation array form (`ExpectedRBracket_annotation_array.kt`)                                                  |
| `K01002` | `annotation-list`           | `fires`     | the fault in the annotation list form (`ExpectedRBracket_annotation_list.kt`)                                                    |
| `K01002` | `destructuring`             | `fires`     | the fault in the destructuring form (`ExpectedRBracket_destructuring.kt`)                                                        |
| `K01002` | `file-annotation-list`      | `fires`     | the fault in the file annotation list form (`ExpectedRBracket_file_annotation_list.kt`)                                          |
| `K01002` | `index`                     | `fires`     | the fault in the index form (`ExpectedRBracket_index.kt`)                                                                        |
| `K01002` | `lambda-destructuring`      | `fires`     | the fault in the lambda destructuring form (`ExpectedRBracket_lambda_destructuring.kt`)                                          |
| `K01002` | `closed-annotation-lists`   | `near-miss` | correct code: closed annotation lists (`ExpectedRBracket_closed_annotation_lists.kt`)                                            |
| `K01002` | `closed-brackets`           | `near-miss` | correct code: closed brackets (`ExpectedRBracket_closed_brackets.kt`)                                                            |
| `K01002` | `malformed-contract`        | `fires`     | the `]` is missing after the effects of an accessor's `contract` clause (`UnclosedAccessorContract.kt`)                          |
| `K01002` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedRBracket_destructuring.kt`)          |
| `K01002` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01002` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01002` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01004` | `function-receiver`         | `fires`     | the fault in the function receiver form (`ExpectedDot_function_receiver.kt`)                                                     |
| `K01004` | `property-receiver`         | `fires`     | the fault in the property receiver form (`ExpectedDot_property_receiver.kt`)                                                     |
| `K01004` | `dotted-receiver`           | `near-miss` | correct code: dotted receiver (`ExpectedDot_dotted_receiver.kt`)                                                                 |
| `K01004` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedDot_function_receiver.kt`)           |
| `K01004` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01004` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01004` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01005` | `named-function-type`       | `fires`     | the fault in the named function type form (`ExpectedArrow_named_function_type.kt`)                                               |
| `K01005` | `arrow-present`             | `near-miss` | correct code: arrow present (`ExpectedArrow_arrow_present.kt`)                                                                   |
| `K01005` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedArrow_named_function_type.kt`)       |
| `K01005` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01005` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01005` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01006` | `catch-body`                | `fires`     | the fault in the catch body form (`ExpectedLBrace_catch_body.kt`)                                                                |
| `K01006` | `finally-block`             | `fires`     | the fault in the finally block form (`ExpectedLBrace_finally_block.kt`)                                                          |
| `K01006` | `init-block`                | `fires`     | the fault in the init block form (`ExpectedLBrace_init_block.kt`)                                                                |
| `K01006` | `try-block`                 | `fires`     | the fault in the try block form (`ExpectedLBrace_try_block.kt`)                                                                  |
| `K01006` | `when-body`                 | `fires`     | the fault in the when body form (`ExpectedLBrace_when_body.kt`)                                                                  |
| `K01006` | `braced-bodies`             | `near-miss` | correct code: braced bodies (`ExpectedLBrace_braced_bodies.kt`)                                                                  |
| `K01006` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedLBrace_finally_block.kt`)            |
| `K01006` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01006` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01006` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01007` | `anonymous-function`        | `fires`     | the fault in the anonymous function form (`ExpectedLParen_anonymous_function.kt`)                                                |
| `K01007` | `catch`                     | `fires`     | the fault in the catch form (`ExpectedLParen_catch.kt`)                                                                          |
| `K01007` | `do-while`                  | `fires`     | the fault in the do while form (`ExpectedLParen_do_while.kt`)                                                                    |
| `K01007` | `for`                       | `fires`     | the fault in the for form (`ExpectedLParen_for.kt`)                                                                              |
| `K01007` | `function`                  | `fires`     | the fault in the function form (`ExpectedLParen_function.kt`)                                                                    |
| `K01007` | `if`                        | `fires`     | the fault in the if form (`ExpectedLParen_if.kt`)                                                                                |
| `K01007` | `primary-constructor`       | `fires`     | the fault in the primary constructor form (`ExpectedLParen_primary_constructor.kt`)                                              |
| `K01007` | `secondary-constructor`     | `fires`     | the fault in the secondary constructor form (`ExpectedLParen_secondary_constructor.kt`)                                          |
| `K01007` | `while`                     | `fires`     | the fault in the while form (`ExpectedLParen_while.kt`)                                                                          |
| `K01007` | `other-headers`             | `near-miss` | correct code: other headers (`ExpectedLParen_other_headers.kt`)                                                                  |
| `K01007` | `parenthesized-conditions`  | `near-miss` | correct code: parenthesized conditions (`ExpectedLParen_parenthesized_conditions.kt`)                                            |
| `K01007` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedLParen_function.kt`)                 |
| `K01007` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01007` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01007` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01008` | `type-arguments`            | `fires`     | the fault in the type arguments form (`ExpectedGt_type_arguments.kt`)                                                            |
| `K01008` | `type-parameters`           | `fires`     | the fault in the type parameters form (`ExpectedGt_type_parameters.kt`)                                                          |
| `K01008` | `closed-angle-brackets`     | `near-miss` | correct code: closed angle brackets (`ExpectedGt_closed_angle_brackets.kt`)                                                      |
| `K01008` | `super-comparison`          | `near-miss` | correct code: super comparison (`ExpectedGt_super_comparison.kt`)                                                                |
| `K01008` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedGt_type_parameters.kt`)              |
| `K01008` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01008` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01008` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01010` | `anonymous-function-return` | `fires`     | the fault in the anonymous function return form (`ExpectedType_anonymous_function_return.kt`)                                    |
| `K01010` | `backing-field`             | `fires`     | the fault in the backing field form (`ExpectedType_backing_field.kt`)                                                            |
| `K01010` | `catch-parameter`           | `fires`     | the fault in the catch parameter form (`ExpectedType_catch_parameter.kt`)                                                        |
| `K01010` | `class-parameter`           | `fires`     | the fault in the class parameter form (`ExpectedType_class_parameter.kt`)                                                        |
| `K01010` | `destructuring-entry`       | `fires`     | the fault in the destructuring entry form (`ExpectedType_destructuring_entry.kt`)                                                |
| `K01010` | `getter-parameter`          | `fires`     | the fault in the getter parameter form (`ExpectedType_getter_parameter.kt`)                                                      |
| `K01010` | `lambda-parameter`          | `fires`     | the fault in the lambda parameter form (`ExpectedType_lambda_parameter.kt`)                                                      |
| `K01010` | `local-property`            | `fires`     | the fault in the local property form (`ExpectedType_local_property.kt`)                                                          |
| `K01010` | `loop-variable`             | `fires`     | the fault in the loop variable form (`ExpectedType_loop_variable.kt`)                                                            |
| `K01010` | `parameter`                 | `fires`     | the fault in the parameter form (`ExpectedType_parameter.kt`)                                                                    |
| `K01010` | `property`                  | `fires`     | the fault in the property form (`ExpectedType_property.kt`)                                                                      |
| `K01010` | `return`                    | `fires`     | the fault in the return form (`ExpectedType_return.kt`)                                                                          |
| `K01010` | `setter-parameter`          | `fires`     | the fault in the setter parameter form (`ExpectedType_setter_parameter.kt`)                                                      |
| `K01010` | `setter-return`             | `fires`     | the fault in the setter return form (`ExpectedType_setter_return.kt`)                                                            |
| `K01010` | `when-subject`              | `fires`     | the fault in the when subject form (`ExpectedType_when_subject.kt`)                                                              |
| `K01010` | `optional-clauses-absent`   | `near-miss` | correct code: optional clauses absent (`ExpectedType_optional_clauses_absent.kt`)                                                |
| `K01010` | `types-present`             | `near-miss` | correct code: types present (`ExpectedType_types_present.kt`)                                                                    |
| `K01010` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedType_class_parameter.kt`)            |
| `K01010` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01010` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01010` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01011` | `do-body`                   | `fires`     | the fault in the do body form (`ExpectedWhileKeyword_do_body.kt`)                                                                |
| `K01011` | `while-on-next-line`        | `near-miss` | correct code: while on next line (`ExpectedWhileKeyword_while_on_next_line.kt`)                                                  |
| `K01011` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedWhileKeyword_do_body.kt`)            |
| `K01011` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01011` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01011` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01012` | `condition`                 | `fires`     | the fault in the condition form (`ExpectedWhenArrow_condition.kt`)                                                               |
| `K01012` | `else`                      | `fires`     | the fault in the else form (`ExpectedWhenArrow_else.kt`)                                                                         |
| `K01012` | `arrows-present`            | `near-miss` | correct code: arrows present (`ExpectedWhenArrow_arrows_present.kt`)                                                             |
| `K01012` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedWhenArrow_condition.kt`)             |
| `K01012` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01012` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01012` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01013` | `class`                     | `fires`     | the fault in the class form (`ExpectedClassName_class.kt`)                                                                       |
| `K01013` | `interface`                 | `fires`     | the fault in the interface form (`ExpectedClassName_interface.kt`)                                                               |
| `K01013` | `named`                     | `near-miss` | correct code: named (`ExpectedClassName_named.kt`)                                                                               |
| `K01013` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedClassName_class.kt`)                 |
| `K01013` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01013` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01013` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01014` | `missing`                   | `fires`     | the fault in the missing form (`ExpectedTypeAliasName_missing.kt`)                                                               |
| `K01014` | `named`                     | `near-miss` | correct code: named (`ExpectedTypeAliasName_named.kt`)                                                                           |
| `K01014` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedTypeAliasName_missing.kt`)           |
| `K01014` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01014` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01014` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01015` | `missing`                   | `fires`     | the fault in the missing form (`ExpectedPackageName_missing.kt`)                                                                 |
| `K01015` | `trailing-dot`              | `fires`     | the fault in the trailing dot form (`ExpectedPackageName_trailing_dot.kt`)                                                       |
| `K01015` | `dotted-name`               | `near-miss` | correct code: dotted name (`ExpectedPackageName_dotted_name.kt`)                                                                 |
| `K01015` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedPackageName_missing.kt`)             |
| `K01015` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01015` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01015` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01016` | `missing`                   | `fires`     | the fault in the missing form (`ExpectedImportPath_missing.kt`)                                                                  |
| `K01016` | `qualified-path`            | `near-miss` | correct code: qualified path (`ExpectedImportPath_qualified_path.kt`)                                                            |
| `K01016` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedImportPath_missing.kt`)              |
| `K01016` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01016` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01016` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01017` | `missing`                   | `fires`     | the fault in the missing form (`ExpectedConstructorDelegation_missing.kt`)                                                       |
| `K01017` | `this-or-super`             | `near-miss` | correct code: this or super (`ExpectedConstructorDelegation_this_or_super.kt`)                                                   |
| `K01017` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedConstructorDelegation_missing.kt`)   |
| `K01017` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01017` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01017` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01018` | `full-form-destructuring`   | `fires`     | the fault in the full form destructuring form (`ExpectedEq_full_form_destructuring.kt`)                                          |
| `K01018` | `typealias-bounds`          | `fires`     | the fault in the typealias bounds form (`ExpectedEq_typealias_bounds.kt`)                                                        |
| `K01018` | `typealias-missing`         | `fires`     | the fault in the typealias missing form (`ExpectedEq_typealias_missing.kt`)                                                      |
| `K01018` | `equals-present`            | `near-miss` | correct code: equals present (`ExpectedEq_equals_present.kt`)                                                                    |
| `K01018` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedEq_full_form_destructuring.kt`)      |
| `K01018` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01018` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01018` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01019` | `break`                     | `fires`     | the fault in the break form (`ExpectedLabelName_break.kt`)                                                                       |
| `K01019` | `continue`                  | `fires`     | the fault in the continue form (`ExpectedLabelName_continue.kt`)                                                                 |
| `K01019` | `return`                    | `fires`     | the fault in the return form (`ExpectedLabelName_return.kt`)                                                                     |
| `K01019` | `named-label`               | `near-miss` | correct code: named label (`ExpectedLabelName_named_label.kt`)                                                                   |
| `K01019` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedLabelName_break.kt`)                 |
| `K01019` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01019` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01019` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01060` | `property-type`             | `fires`     | the fault in the property type form (`ExpectedDotBeforeFunType_property_type.kt`)                                                |
| `K01060` | `suspend-receiver`          | `fires`     | the fault in the suspend receiver form (`ExpectedDotBeforeFunType_suspend_receiver.kt`)                                          |
| `K01060` | `dotted-function-type`      | `near-miss` | correct code: dotted function type (`ExpectedDotBeforeFunType_dotted_function_type.kt`)                                          |
| `K01060` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedDotBeforeFunType_property_type.kt`)  |
| `K01060` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01060` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01060` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01061` | `member-access`             | `fires`     | the fault in the member access form (`ExpectedIdentAfterDot_member_access.kt`)                                                   |
| `K01061` | `member-on-next-line`       | `near-miss` | correct code: member on next line (`ExpectedIdentAfterDot_member_on_next_line.kt`)                                               |
| `K01061` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedIdentAfterDot_member_access.kt`)     |
| `K01061` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01061` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01061` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01062` | `member-access`             | `fires`     | the fault in the member access form (`ExpectedIdentAfterSafeDot_member_access.kt`)                                               |
| `K01062` | `member-on-next-line`       | `near-miss` | correct code: member on next line (`ExpectedIdentAfterSafeDot_member_on_next_line.kt`)                                           |
| `K01062` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedIdentAfterSafeDot_member_access.kt`) |
| `K01062` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01062` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01062` | -                           | `binary`    | the parser reads source tokens only                                                                                              |
| `K01063` | `bare-try`                  | `fires`     | the fault in the bare try form (`ExpectedCatchOrFinally_bare_try.kt`)                                                            |
| `K01063` | `clause-on-next-line`       | `near-miss` | correct code: clause on next line (`ExpectedCatchOrFinally_clause_on_next_line.kt`)                                              |
| `K01063` | `declaration-after-fault`   | `recovery`  | the declaration after the fault is still analyzed, and the fault is reported once (`ExpectedCatchOrFinally_bare_try.kt`)         |
| `K01063` | -                           | `unknown`   | the parser rule resolves no name, type or constant                                                                               |
| `K01063` | -                           | `gate`      | reported at every language version                                                                                               |
| `K01063` | -                           | `binary`    | the parser reads source tokens only                                                                                              |

## Failure paths

- Single-token `ERROR` nodes and a 256-unit fuel guard support recovery.
  A `package` directive in statement position is recovered as one
  `ERROR` node through the end of the statement (`SPC-0190`).
  `context_kind` in `crates/vlie-parser/src/parser/core.rs` asserts in
  debug builds if `context_error_code` is unset. In release builds the
  expectation reports `K01020` as a catch-all (`REQ-7600`).
- `K01001`, `K01002`, `K01003`, `K01005`, `K01008`, `K01011`: the
  diagnostic is recorded without skipping a token; the node completes at
  the current offset and the enclosing rule resumes under the fuel
  guard.
- `K01004`, `K01060`: recorded without skipping; receiver parsing
  continues with the name or treats the preceding type as the
  function-type receiver.
- `K01006`, `K01007`, `K01012`, `K01015`–`K01019`, `K01050`: the
  offending token is wrapped in an `ERROR` node and skipped so the
  construct continues (an absent body parses as empty).
- `K01009`, `K01013`, `K01014`: where a class, interface, object,
  function, property or type alias has no name, the one token in its
  place is wrapped in an `ERROR` node and skipped, so `val 5 = 3` keeps
  its initializer. An unclosed backtick before that token is stepped
  over. A token that continues the declaration, a brace, the first token
  of another declaration, and a token on the line after a property
  keyword stay, and the diagnostic is a point. A companion object and an
  anonymous function need no name. Other name positions report a point
  and skip nothing.
- `K01010`, `K01023`: `parse_type` returns `None` and leaves the type
  slot empty. `K01022`, `K01045`: the Pratt parser stops when no
  expression starts at the current token. The required-expression entry
  point after `=`, `by`, or a compound assignment operator emits
  `K01022` with an empty `ERROR` node and leaves the current token for
  the enclosing construct. HIR lowers a missing property initializer
  represented by this node as `Some(Expr::Missing)`. `K01059`: type
  parsing continues with the parsed side.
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
