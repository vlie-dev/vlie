---
artifact: requirements
topic: kotlin-diagnostics-syntax
revised: 2026-12-22
---

# Kotlin Diagnostics Syntax requirements

## REQ-5551

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedRParen_call_arguments.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_catch_header.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_class_parameter_list.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_closed_groups.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_closed_headers.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_destructuring.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_do_while_condition.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_for_header.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_function_type_parameter_second_name.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_function_type_parameters.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_if_condition.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_parameter_list.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_parenthesized_expression.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_parenthesized_type.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_setter_parameter.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_when_subject.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRParen_while_condition.kt,
  tests/diagnostics/kotlin/01-syntax/ListElementsAfterMissingComma.kt,
  tests/diagnostics/kotlin/01-syntax/MissingListSeparator.kt]

When a parenthesized Kotlin production reaches the point where its
closing parenthesis is required and a different token is present, the
parser MUST report K01001 ExpectedRParen.

## REQ-5552

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedRBracket_annotation_array.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRBracket_annotation_list.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRBracket_closed_annotation_lists.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRBracket_closed_brackets.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRBracket_destructuring.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRBracket_file_annotation_list.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRBracket_index.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRBracket_index_second_value.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedRBracket_lambda_destructuring.kt,
  tests/diagnostics/kotlin/01-syntax/ListElementsAfterMissingComma.kt,
  tests/diagnostics/kotlin/01-syntax/MissingListSeparator.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInIndexArguments_two_arguments_without_comma.kt]

When a Kotlin index or annotation-array bracket group reaches the point
where its closing bracket is required and a different token is present,
the parser MUST report K01002 ExpectedRBracket.

## REQ-5553

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a brace-opened Kotlin block ends without its closing brace, the
parser MUST report K01003 ExpectedRBrace.

## REQ-5554

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedDot_dotted_receiver.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedDot_function_receiver.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedDot_property_receiver.kt]

When a Kotlin extension function or property receiver type is not
followed by a dot before the member name, the parser MUST report K01004
ExpectedDot.

## REQ-5555

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedArrow_arrow_present.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedArrow_named_function_type.kt]

When a parenthesized named-parameter pattern commits the Kotlin parser
to a function type and no arrow follows the parameter list, the parser
MUST report K01005 ExpectedArrow.

## REQ-5556

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedLBrace_braced_bodies.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLBrace_catch_body.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLBrace_finally_block.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLBrace_init_block.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLBrace_try_block.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLBrace_when_body.kt]

When a Kotlin construct that requires a body block is not followed by an
opening brace, the parser MUST report K01006 ExpectedLBrace.

## REQ-5557

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedLParen_anonymous_function.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLParen_catch.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLParen_do_while.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLParen_for.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLParen_function.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLParen_if.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLParen_other_headers.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLParen_parenthesized_conditions.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLParen_primary_constructor.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLParen_secondary_constructor.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLParen_while.kt]

When a Kotlin if, while, or for keyword is not followed by an opening
parenthesis, the parser MUST report K01007 ExpectedLParen.

## REQ-5558

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedGt_annotation_before_variance.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedGt_closed_angle_brackets.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedGt_second_name.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedGt_super_comparison.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedGt_type_arguments.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInTypeArgumentList_unclosed_before_declaration.kt,
  tests/diagnostics/kotlin/01-syntax/MissingListSeparator.kt,
  tests/diagnostics/kotlin/01-syntax/ListElementsAfterMissingComma.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedGt_type_parameters.kt]

When a Kotlin type-argument list reaches the end of the file or an
illegal token before its closing angle bracket, the parser MUST report
K01008 ExpectedGt.

## REQ-5559

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin position that requires a class, function, or
type-parameter name holds a token that is not an identifier, the parser
MUST report K01009 ExpectedIdentifier.

## REQ-5560

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedType_anonymous_function_return.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_backing_field.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_catch_parameter.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_class_parameter.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_destructuring_entry.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_getter_parameter.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_lambda_parameter.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_local_property.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_loop_variable.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_names_that_are_modifiers.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_optional_clauses_absent.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_parameter.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_property.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_return.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_setter_parameter.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_setter_return.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_types_present.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInCatchClause_missing_type.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedType_when_subject.kt]

When a Kotlin position that requires a type holds a token outside the
type-start set, the parser MUST report K01010 ExpectedType.

## REQ-5561

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedWhileKeyword_do_body.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedWhileKeyword_while_on_next_line.kt]

When the body of a Kotlin do loop is not followed by the while keyword,
the parser MUST report K01011 ExpectedWhileKeyword.

## REQ-5562

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedWhenArrow_arrows_present.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedWhenArrow_condition.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedWhenArrow_else.kt]

When a Kotlin when-entry condition is not followed by an arrow, the
parser MUST report K01012 ExpectedWhenArrow.

## REQ-5563

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/01-syntax/ExpectedClassName_class.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedClassName_interface.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedClassName_named.kt]

When a Kotlin class or interface keyword is not followed by an
identifier, the parser MUST report K01013 ExpectedClassName.

## REQ-5564

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedTypeAliasName_missing.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedTypeAliasName_named.kt]

When a Kotlin typealias keyword is not followed by an identifier, the
parser MUST report K01014 ExpectedTypeAliasName.

## REQ-5565

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedPackageName_dotted_name.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedPackageName_missing.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedPackageName_trailing_dot.kt]

When a Kotlin package directive is not followed by a token that can
begin a dotted name, the parser MUST report K01015 ExpectedPackageName.

## REQ-5566

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedImportPath_missing.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedImportPath_qualified_path.kt]

When a Kotlin import keyword is not followed by a token that can begin
an import path, the parser MUST report K01016 ExpectedImportPath.

## REQ-5567

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedConstructorDelegation_missing.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedConstructorDelegation_this_or_super.kt]

When the colon of a Kotlin secondary constructor is followed by neither
this nor super, the parser MUST report K01017
ExpectedConstructorDelegation.

## REQ-5568

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedEq_equals_present.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedEq_full_form_destructuring.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedEq_typealias_bounds.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedEq_typealias_missing.kt,
  tests/diagnostics/kotlin/06-resolution/UnresolvedTypeRef_typealias_recovery_resolves_nothing.kt,
  tests/diagnostics/kotlin/01-syntax/TypealiasMissingEquals.kt]

When a Kotlin typealias name and its optional type parameters are not
followed by an equals sign, the parser MUST report K01018 ExpectedEq.

## REQ-5569

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/01-syntax/ExpectedLabelName_break.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLabelName_continue.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLabelName_named_label.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedLabelName_return.kt]

When a Kotlin labeled return, break, or continue consumes its at sign
and no identifier follows, the parser MUST report K01019
ExpectedLabelName.

## REQ-5570

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/DestructuringOutsideBody.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInDeclaration_block.kt]

When a token at the top of a Kotlin declaration is neither a declaration
start nor a modifier, the parser MUST report K01020
UnexpectedInDeclaration.

## REQ-5571

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token at the start of a Kotlin block statement cannot begin a
statement or an expression, the parser MUST report K01021
UnexpectedInStatement.

## REQ-5572

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/UnexpectedInExpression_empty_initializer.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/NoThis_syntax-recovery.kt,
  tests/layers/cst/kotlin/EmptyInitializer.kt]

When a token in Kotlin expression position is outside the
expression-start set, the parser MUST report K01022
UnexpectedInExpression.

When no required expression starts after `=`, `by`, or a compound
assignment operator, the parser MUST report K01022 and produce an empty
`ERROR` node. It MUST leave the current token available to the enclosing
production.

## REQ-5573

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token in Kotlin type position cannot begin any type, the parser
MUST report K01023 UnexpectedInType.

## REQ-5574

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/DestructuringOutsideBody.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInClassBody_block.kt]

When a token inside a Kotlin class body cannot begin a member
declaration, the parser MUST report K01024 UnexpectedInClassBody.

## REQ-5575

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/01-syntax/MissingBodyOrOperand.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInWhenBody_missing_entry_body.kt]

When a token in a Kotlin when body is neither else, a condition start, a
closing brace, nor the end of the file, the parser MUST report K01025
UnexpectedInWhenBody.

## REQ-5576

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/01-syntax/MissingBodyOrOperand.kt]

When a token in a Kotlin when-entry condition cannot begin a condition,
the parser MUST report K01026 UnexpectedInWhenEntry.

## REQ-5577

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token in a Kotlin value-parameter list cannot begin or continue a
parameter, the parser MUST report K01027 UnexpectedInParameterList.

## REQ-5578

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token in a Kotlin primary-constructor parameter list cannot begin
or continue a class parameter, the parser MUST report K01028
UnexpectedInClassParameterList.

## REQ-5579

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token in a Kotlin type-parameter list cannot begin a type
parameter, the parser MUST report K01029 UnexpectedInTypeParameterList.

## REQ-5580

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token in a Kotlin type-argument list cannot begin a type
argument, the parser MUST report K01030 UnexpectedInTypeArgumentList.

## REQ-5581

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token in a Kotlin annotation argument list cannot continue the
value argument, the parser MUST report K01031
UnexpectedInAnnotationArgument.

## REQ-5582

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token cannot continue a Kotlin import path, the parser MUST
report K01032 UnexpectedInImport.

## REQ-5583

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token cannot begin a Kotlin super-type entry, the parser MUST
report K01033 UnexpectedInSuperTypeList.

## REQ-5584

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/01-syntax/ForHeaderErrors.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInForHeader_missing_iterable.kt]

When a token cannot continue a Kotlin for-loop header, the parser MUST
report K01034 UnexpectedInForHeader.

## REQ-5585

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/DestructuringEntryErrors.kt,
  tests/diagnostics/kotlin/01-syntax/DestructuringKeywordErrors.kt,
  tests/diagnostics/kotlin/01-syntax/DestructuringRepeatedKeyword.kt]

When a token cannot continue a component of a Kotlin destructuring
declaration, the parser MUST report K01035
UnexpectedInDestructuringPattern.

## REQ-5586

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When the token after a Kotlin double colon is not an identifier, the
class keyword, or an opening angle bracket, the parser MUST report
K01036 UnexpectedAfterCallableRef.

## REQ-5587

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When no expression parses inside a Kotlin string interpolation block and
the token is not a closing brace, the parser MUST report K01037
UnexpectedInStringTemplate.

## REQ-5588

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token cannot begin or continue a Kotlin lambda parameter, the
parser MUST report K01038 UnexpectedInLambdaParameters.

## REQ-5589

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/UnexpectedInIfBody_missing_branch.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInIfBody_named_declaration.kt]

When no expression or statement that can be a body follows an `if`
condition or an `else` in Kotlin, the parser MUST report K01039
UnexpectedInIfBody. A declaration with a name is no body: on a line of
its own it MUST stay the next declaration. A function or an object with
no name is an expression, and so a body.

## REQ-5590

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/UnexpectedInWhileBody_missing_body.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInWhileBody_named_declaration.kt]

When no expression or statement that can be a body follows a `while`
condition in Kotlin, the parser MUST report K01040
UnexpectedInWhileBody. A declaration with a name is no body: on a line
of its own it MUST stay the next declaration. A function or an object
with no name is an expression, and so a body.

## REQ-5591

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/UnexpectedInForBody_missing_body.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInForBody_named_declaration.kt]

When no expression or statement that can be a body follows a `for`
header in Kotlin, the parser MUST report K01041 UnexpectedInForBody. A
declaration with a name is no body: on a line of its own it MUST stay
the next declaration. A function or an object with no name is an
expression, and so a body.

## REQ-5592

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/UnexpectedInDoBody_named_declaration.kt]

When no expression or statement that can be a body follows the `do`
keyword in Kotlin, the parser MUST report K01042 UnexpectedInDoBody. A
declaration with a name is no body: on a line of its own it MUST stay
the next declaration. A function or an object with no name is an
expression, and so a body.

## REQ-5593

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a statement inside a Kotlin try block fails to parse, the parser
MUST report K01043 UnexpectedInTryBlock.

## REQ-5594

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/UnexpectedInCatchClause_missing_type.kt,
  tests/diagnostics/kotlin/21-definite-assignment-and-finality/UninitializedVariable_syntax_error_in_other_body_syntax_error_in_catch_header.kt]

When a Kotlin catch parameter is missing its name or the colon that
introduces its type, the parser MUST report K01044
UnexpectedInCatchClause. Once a colon is present, REQ-5560 owns a
missing type.

## REQ-5595

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/kotlin/01-syntax/MissingBodyOrOperand.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInExpression_labeled_declaration.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInExpression_missing_operand.kt]

When no primary-expression branch matches in Kotlin primary-expression
parsing, the parser MUST report K01045 UnexpectedInPrimaryExpression.

## REQ-5596

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When an is inside a Kotlin when condition has no type, or an in has no
expression, the parser MUST report K01046 UnexpectedInWhenCondition.

## REQ-5597

- class: functional
- status: approved
- revised: 2026-12-30
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/TypeConstraintsBeforeTheRest.kt,
  tests/diagnostics/kotlin/01-syntax/UnexpectedInTypeConstraintList_second_name.kt]

When the bound after a colon in a Kotlin where clause fails to parse as
a type, or a token after the bound neither goes on with the clause nor
ends it, the parser MUST report K01047 UnexpectedInTypeConstraintList.

## REQ-5598

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token in a Kotlin call argument list cannot begin an argument,
the parser MUST report K01048 UnexpectedInCallArguments.

## REQ-5599

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token inside Kotlin index brackets cannot begin an index
expression, the parser MUST report K01049 UnexpectedInIndexArguments.

## REQ-5600

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When the token after a Kotlin at sign and its optional use-site target
is not an identifier, the parser MUST report K01050
AnnotationWithoutName.

## REQ-5601

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When no fallback expression parses after a Kotlin elvis operator, the
parser MUST report K01051 UnexpectedInElvisExpression.

## REQ-5602

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin is or not-is operator has no type after it, or an in or
not-in operator has no operand after it, the parser MUST report K01052
UnexpectedInCheckExpression.

## REQ-5603

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When no target type parses after a Kotlin as or safe-as operator, the
parser MUST report K01053 UnexpectedInAsExpression.

## REQ-5604

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When no end expression parses after a Kotlin range operator, closed or
open-ended, the parser MUST report K01054 UnexpectedInRangeExpression.

## REQ-5605

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a statement inside a Kotlin lambda body fails to parse and the
token is not a closing brace or the end of the file, the parser MUST
report K01055 UnexpectedInLambdaBody.

## REQ-5606

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token at the member level of a Kotlin anonymous object body
cannot begin a member, the parser MUST report K01056
UnexpectedInObjectLiteral.

## REQ-5607

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token inside a Kotlin collection literal cannot begin an element
expression, the parser MUST report K01057 UnexpectedInCollectionLiteral.

## REQ-5608

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a token cannot begin a Kotlin function-type parameter type, the
parser MUST report K01058 UnexpectedInFunctionType.

## REQ-5609

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When either side of the ampersand in a Kotlin definitely-non-null type
fails to parse as a user type, the parser MUST report K01059
UnexpectedInDefinitelyNonNullType.

## REQ-5610

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedDotBeforeFunType_dotted_function_type.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedDotBeforeFunType_property_type.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedDotBeforeFunType_suspend_receiver.kt]

When a Kotlin receiver type precedes a function-type parameter list with
no dot between them, the parser MUST report K01060
ExpectedDotBeforeFunType.

## REQ-5611

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedIdentAfterDot_member_access.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedIdentAfterDot_member_on_next_line.kt]

When a Kotlin member-access dot is not followed by an identifier, the
parser MUST report K01061 ExpectedIdentAfterDot.

## REQ-5612

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedIdentAfterSafeDot_member_access.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedIdentAfterSafeDot_member_on_next_line.kt]

When a Kotlin safe-call operator is not followed by an identifier, the
parser MUST report K01062 ExpectedIdentAfterSafeDot.

## REQ-5613

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/ExpectedCatchOrFinally_bare_try.kt,
  tests/diagnostics/kotlin/01-syntax/ExpectedCatchOrFinally_clause_on_next_line.kt]

When a Kotlin try block is followed by neither a catch nor a finally
clause, the parser MUST report K01063 ExpectedCatchOrFinally.

## REQ-5614

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/kotlin_unit.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/syntax_shape.rs,
  tests/diagnostics/kotlin/01-syntax/ExpectedGt_super_comparison.kt,
  tests/diagnostics/kotlin/07-context-and-receivers/NoThis_syntax-recovery.kt]

When a Kotlin super token stands alone as a value instead of being the
receiver of a qualified access or of an operator that calls a member on
it, the syntax analysis MUST report K01064 SuperIsNotAnExpression.

## REQ-5615

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/syntax_shape.rs,
  tests/crates/vlie-syntax-check-kotlin-tests/src/value_required.rs,
  tests/diagnostics/kotlin/01-syntax/AnnotatedAssignmentStatementIsClean.kt,
  tests/diagnostics/kotlin/01-syntax/AssignmentInExpressionContext_empty_body_loop_headers.kt,
  tests/diagnostics/kotlin/01-syntax/AssignmentInExpressionContext_loop_bodies.kt,
  tests/diagnostics/kotlin/01-syntax/AssignmentInIfConditionIsFlagged.kt,
  tests/diagnostics/kotlin/01-syntax/AssignmentInWhileConditionIsFlagged.kt]

When a Kotlin assignment appears in a value-required position such as a
condition, initializer, argument, or operand, the syntax analysis MUST
report K01065 AssignmentInExpressionContext. An expression annotation
preserves the assignment's statement or value context.

## REQ-5616

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-diagnostics-tests/tests/it/model.rs,
  tests/diagnostics/kotlin/01-syntax/WrappedLhsInAssignment.kt,
  tests/diagnostics/kotlin/01-syntax/WrappedLhsInAssignment_forbid_feature.kt]

When the left-hand side of a Kotlin assignment, in statement or
expression position, is parenthesized, the syntax analysis MUST report
K01066 WrappedLhsInAssignment.

## REQ-5617

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-kotlin-tests/src/value_required.rs]

When a Kotlin if with no else branch appears in a value-required
position, the syntax analysis MUST report K01067 InvalidIfAsExpression.

## REQ-5618

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests: [tests/diagnostics/kotlin/01-syntax/ThrowMissingExpression.kt,
  tests/diagnostics/kotlin/01-syntax/ThrowOperandAfterLineBreakIsClean.kt]

When a Kotlin throw keyword is not followed by an expression, the parser
MUST report K01068 ThrowRequiresExpression.

## REQ-5619

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin call argument list has a slot with no expression before a
comma or the closing parenthesis, the parser MUST report K01069
EmptyCallArgument once for each empty slot.

## REQ-5620

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When a Kotlin parenthesized primary expression encloses no expression,
the parser MUST report K01070 EmptyParenthesizedExpression.

## REQ-5621

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural

When the expression body of a Kotlin function is a class or interface
declaration, the parser MUST report K01071 ExpressionBodyIsDeclaration.

## REQ-5622

- class: functional
- status: approved
- revised: 2026-12-22
- verification: behavioural
- tests: [tests/crates/vlie-testsuite/tests/diagnostics.rs,
  tests/diagnostics/kotlin/01-syntax/SpaceBeforeReturnLabel.kt,
  tests/diagnostics/kotlin/01-syntax/LabelOnNextLineIsAnnotation.kt]

When a space or comment separates a Kotlin `return`, `break`,
`continue`, `this`, or `super` from the `@` of its label on the same
line, the parser MUST report K01072 SpaceBeforeLabel.

## REQ-6951

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/kotlin/01-syntax/StatementAfterLocalFunction.kt,
  tests/diagnostics/kotlin/01-syntax/StatementsOnOneLine.kt]

When a Kotlin statement, or a declaration after a property, starts on
the line where the one before it ends with no `;` between them, the
parser MUST report K01073 MissingStatementSeparator once at the first
token of the second.
