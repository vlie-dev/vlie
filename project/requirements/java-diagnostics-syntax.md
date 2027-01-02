---
artifact: requirements
topic: java-diagnostics-syntax
revised: 2026-12-19
---

# Java Diagnostics Syntax requirements

## REQ-4101

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/00-lexical/ExpectedHexDigit_letter_after_hex_prefix.java]

When a local-variable declaration, expression statement, `import`,
`package`, or module directive is not terminated by `;` before end of
file, the parser MUST report J01001 ExpectedSemicolon.

## REQ-4102

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedLParen_if_without_parenthesis.java,
  tests/diagnostics/java/01-syntax/ExpectedLParen_switch_without_parenthesis.java,
  tests/diagnostics/java/01-syntax/ExpectedLParen_while_without_parenthesis.java]

When a parenthesized construct (an `if`, `while`, `for`, or `switch`
header, a parameter list, a cast, call arguments, a record header, or
annotation arguments) is not closed by `)`, the parser MUST report
J01002 ExpectedRParen.

## REQ-4103

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedRBracket_array_creation_dimension.java,
  tests/diagnostics/java/01-syntax/ExpectedRBracket_array_index.java,
  tests/diagnostics/java/01-syntax/UnexpectedInExpression_parameterized_type_without_reference.java]

When an array dimension or index expression is not closed by `]`, the
parser MUST report J01003 ExpectedRBracket. The parser MUST also report
it after a parameterized method-reference array type's opening bracket
when a dimension is nonempty.

## REQ-4104

- class: functional
- status: approved
- revised: 2026-12-24
- verification: behavioural
- tests:
  [tests/diagnostics/java/00-lexical/IllegalLineContinuation_backslash_before_line_feed.java,
  tests/diagnostics/java/01-syntax/ExpectedRBrace_open_member_body_before_access_modifier_annotated_member.java,
  tests/diagnostics/java/01-syntax/ExpectedRBrace_open_member_body_before_access_modifier_public_member.java]

When a block, class, enum, or record body's member or statement loop
ends on a token other than `}` before end of file, the parser MUST
report J01004 ExpectedRBrace.

## REQ-4105

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedComma_array_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedComma_call_arguments.java,
  tests/diagnostics/java/01-syntax/ExpectedComma_parameter_list.java]

When two elements of an argument list, array initializer, or enumeration
appear adjacent without a separating `,`, the parser MUST report J01005
ExpectedComma once per offset.

## REQ-4106

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedIdent_number_as_interface_name.java,
  tests/diagnostics/java/01-syntax/ExpectedIdent_number_as_enum_name.java,
  tests/diagnostics/java/01-syntax/ExpectedIdent_number_as_class_name.java,
  tests/diagnostics/java/01-syntax/ExpectedIdent_member_select_without_name.java]

When a position that requires an identifier holds a token other than
`IDENT`, the parser MUST report J01006 ExpectedIdent. When that position
is a member access's selected name, no failed lookup of the missing
member MUST be reported after it, because javac's parser gives the
selection its reserved error name, on which attribution reports nothing.

## REQ-4107

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedType_empty_throws_clause.java,
  tests/diagnostics/java/01-syntax/ExpectedType_statement_starting_with_equals.java,
  tests/diagnostics/java/01-syntax/ExpectedType_untyped_constructor_parameter.java]

When a field, parameter, cast, or `extends` type position holds a token
that cannot start a type, the parser MUST report J01007 ExpectedType.

## REQ-4108

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ArrayCreationDimensionAndInitializer_syntax_error_in_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_missing_before_separator.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_missing_before_separator_negative.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_missing_in_statement.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_missing_operand.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_recovery.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_reference_cast_without_operand.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_trailing_comma_in_annotation.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_initializer_at_eof.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_empty_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_annotation_value.java]

When a position that requires an expression holds a token that cannot
start one, the parser MUST report J01008 ExpectedExpr.

## REQ-4109

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedColon_missing_conditional_colon.java]

When a conditional `?:` expression's true branch is followed by a token
other than `:`, the parser MUST report J01009 ExpectedColon.

## REQ-4110

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedArrow_value_after_default.java,
  tests/diagnostics/java/01-syntax/ExpectedArrow_statement_after_case_value.java,
  tests/diagnostics/java/01-syntax/ExpectedArrow_empty_parentheses.java]

When a `case` value list in a switch label is followed by neither `->`
nor `:`, or `()` in expression position has no `->` after it, the parser
MUST report J01010 ExpectedArrow.

## REQ-4111

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedExtendsImplements_empty_class_extends.java,
  tests/diagnostics/java/01-syntax/ExpectedExtendsImplements_empty_implements.java,
  tests/diagnostics/java/01-syntax/ExpectedExtendsImplements_empty_interface_extends.java]

When `extends` or `implements` in a supertype clause is not followed by
a type, the parser MUST report J01011 ExpectedExtendsImplements.

## REQ-4112

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedIn_missing_for_each_colon.java]

When an enhanced `for` header's loop variable is followed by a token
other than `:`, the parser MUST report J01012 ExpectedIn.

## REQ-4115

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedDot_trailing_dot_in_import.java,
  tests/diagnostics/java/01-syntax/ExpectedDot_trailing_dot_in_package.java]

When an identifier in a qualified name is followed by another identifier
instead of `.`, the parser MUST report J01015 ExpectedDot.

## REQ-4116

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedQualifiedName_empty_import.java,
  tests/diagnostics/java/01-syntax/ExpectedQualifiedName_empty_static_import.java,
  tests/diagnostics/java/01-syntax/ExpectedQualifiedName_number_in_static_import.java]

When the qualified name after an `import` or `package` keyword has no
readable initial identifier, the parser MUST report J01016
ExpectedQualifiedName.

## REQ-4117

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedLambdaParam_number_lambda_parameter.java,
  tests/diagnostics/java/01-syntax/ExpectedLambdaParam_operator_lambda_parameter.java]

When a lambda `->` is reached with no preceding `()` or identifier-list
parameter form, the parser MUST report J01017 ExpectedLambdaParam.

## REQ-4118

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedAnnotationName_at_before_closing_brace.java,
  tests/diagnostics/java/01-syntax/ExpectedAnnotationName_at_before_declaration.java,
  tests/diagnostics/java/01-syntax/ExpectedAnnotationName_at_before_literal.java]

When `@` is followed by end of file or a token that cannot start an
identifier, the parser MUST report J01018 ExpectedAnnotationName.

## REQ-4119

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/00-lexical/ExpectedHexDigit_letter_after_hex_prefix.java]

When a recognized member declaration in a class body has no token that
can name the member, the parser MUST report J01019 ExpectedMemberName.

## REQ-4120

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedModuleDirective_unknown_directive.java]

When a module body holds a token that is none of the directive keywords
(`requires`, `exports`, `opens`, `uses`, `provides`), the parser MUST
report J01020 ExpectedModuleDirective.

## REQ-4121

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedLBrace_class_body.java,
  tests/diagnostics/java/01-syntax/ExpectedLBrace_enum_body.java]

When a type, method, or block production that requires a body is not
followed by `{`, the parser MUST report J01021 ExpectedLBrace.

## REQ-4122

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedLParen_if_without_parenthesis.java,
  tests/diagnostics/java/01-syntax/ExpectedLParen_switch_without_parenthesis.java,
  tests/diagnostics/java/01-syntax/ExpectedLParen_while_without_parenthesis.java]

When an `if`, `while`, `for`, or `switch` keyword is not followed by
`(`, the parser MUST report J01022 ExpectedLParen.

## REQ-4123

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedWhileKeyword_parenthesis_after_do_body.java,
  tests/diagnostics/java/01-syntax/ExpectedWhileKeyword_statement_after_do_body.java]

When a `do` statement's body block is followed by a token other than
`while`, the parser MUST report J01023 ExpectedWhileKeyword.

## REQ-4124

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedAt_number_after_at.java,
  tests/diagnostics/java/01-syntax/ExpectedAt_operator_after_at.java,
  tests/diagnostics/java/01-syntax/ExpectedAt_parenthesis_after_at.java]

When an annotation-required position holds a token that is not `@` and
cannot begin an annotation, the parser MUST report J01024 ExpectedAt.

## REQ-4125

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedEq_element_pair_without_equals.java,
  tests/diagnostics/java/01-syntax/ExpectedEq_string_value.java]

When a declarator or for-init clause that requires `=` before its
initializer holds a different token, the parser MUST report J01025
ExpectedEq.

## REQ-4126

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedGt_unclosed_type_arguments.java,
  tests/diagnostics/java/01-syntax/ExpectedGt_unclosed_type_parameters.java]

When a type-argument or type-parameter list is not closed by `>`, the
parser MUST report J01026 ExpectedGt.

## REQ-4127

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedGt_unclosed_type_parameters.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_without_module.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_statement_in_class_body.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_before_brace.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_before_semicolon.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_incomplete_name.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_name_before_semicolon.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_open_name_trailing_dot.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_malformed_open_module_header.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_malformed_open_module_header_semicolon.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_malformed_module_header.java]

When a declaration position holds a token that starts no declaration
form, or a module header's `open` is followed by a token other than
`module`, the parser MUST report J01027 UnexpectedInDeclaration (or
J01053 PrematureEOF when the file ends immediately after `open`).

## REQ-4128

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInStatement_bare_at_sign.java,
  tests/diagnostics/java/01-syntax/UnexpectedInStatement_shift_operator.java]

When a statement position holds a token that matches no statement form,
the parser MUST report J01028 UnexpectedInStatement.

## REQ-4129

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ArrayCreationWithDiamond_syntax_error_in_dimension.java,
  tests/diagnostics/java/01-syntax/UnexpectedInExpression_parameterized_type_without_reference.java,
  tests/diagnostics/java/01-syntax/UnexpectedInExpression_binary_operator_at_start.java,
  tests/diagnostics/java/01-syntax/GuardNotAllowed_syntax_error_in_guard.java]

When the primary-expression dispatch finds a token that starts no
expression, the parser MUST report J01029 UnexpectedInExpression. The
parser MUST also report it when a complete parameterized type in
expression position lacks the method-reference suffix.

## REQ-4130

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInType_annotation_without_type_parameter.java,
  tests/diagnostics/java/01-syntax/UnexpectedInType_shift_operator_as_member_type.java]

When a type position holds a token from which no type can start, the
parser MUST report J01030 UnexpectedInType.

## REQ-4131

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedAfterCaseLabel_annotation_after_case_value.java,
  tests/diagnostics/java/01-syntax/UnexpectedAfterCaseLabel_operator_as_case_value.java]

When the token after a case label's value is neither `->`, `:`, nor a
valid statement start, the parser MUST report J01031
UnexpectedAfterCaseLabel.

## REQ-4132

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedColonInForEach_colon_in_basic_for.java]

When a `for` header committed to the three-clause form has `:` where a
`;` separator is expected, the parser MUST report J01032
UnexpectedColonInForEach.

## REQ-4133

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInClassBody_number_in_class_body.java,
  tests/diagnostics/java/01-syntax/UnexpectedInClassBody_operator_in_class_body.java]

When a class-body position holds a token that starts no member, the
parser MUST report J01033 UnexpectedInClassBody.

## REQ-4134

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedAfterMethodRef_nothing_after_double_colon.java,
  tests/diagnostics/java/01-syntax/UnexpectedAfterMethodRef_number_after_double_colon.java,
  tests/diagnostics/java/01-syntax/UnexpectedAfterMethodRef_operator_after_double_colon.java]

When a method reference's `::` is followed by a token that is neither an
identifier, `new`, nor a type-argument start, the parser MUST report
J01034 UnexpectedAfterMethodRef.

## REQ-4135

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInAnnotationArg_name_after_element_value.java,
  tests/diagnostics/java/01-syntax/UnexpectedInAnnotationArg_operator_as_element_value.java]

When an annotation argument list holds a token that cannot continue the
element value, the parser MUST report J01035 UnexpectedInAnnotationArg.

## REQ-4136

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInImport_number_in_import_path.java,
  tests/diagnostics/java/01-syntax/UnexpectedInImport_stray_token_before_declaration.java]

When an import declaration holds a token that cannot continue its
qualified path, the parser MUST report J01036 UnexpectedInImport.

## REQ-4137

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInRecordComponent_annotation_after_component_name.java,
  tests/diagnostics/java/01-syntax/UnexpectedInRecordComponent_number_as_component.java]

When a record component list holds a token that cannot continue a
component declaration, the parser MUST report J01037
UnexpectedInRecordComponent.

## REQ-4138

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInEnumBody_number_after_constants.java,
  tests/diagnostics/java/01-syntax/UnexpectedInEnumBody_number_as_first_constant.java,
  tests/diagnostics/java/01-syntax/UnexpectedInEnumBody_operator_after_constants.java]

When an enum body holds a token that starts no enum constant or member,
the parser MUST report J01038 UnexpectedInEnumBody.

## REQ-4139

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInModule_annotation_on_directive.java,
  tests/diagnostics/java/01-syntax/UnexpectedInModule_number_in_module_body.java]

When a module body holds a token that cannot start a directive and the
directive loop bumps past it, the parser MUST report J01039
UnexpectedInModule.

## REQ-4140

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInTypeParams_annotation_after_name.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTypeParams_annotation_after_primitive.java]

When a type-parameter list holds a token that cannot begin a type
parameter, the parser MUST report J01040 UnexpectedInTypeParams.

## REQ-4141

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInRecordBody_annotation_without_member.java,
  tests/diagnostics/java/01-syntax/UnexpectedInRecordBody_number_in_record_body.java]

When a record body holds a token that starts no record member, the
parser MUST report J01041 UnexpectedInRecordBody.

## REQ-4142

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInSwitchBody_annotation_in_switch_body.java,
  tests/diagnostics/java/01-syntax/UnexpectedInSwitchBody_number_in_switch_body.java,
  tests/diagnostics/java/01-syntax/UnexpectedInSwitchBody_operator_in_switch_body.java,
  tests/diagnostics/java/01-syntax/UnexpectedInSwitchBody_rule_without_body.java]

When a switch body holds a token that starts neither a `case` or
`default` label nor a statement, the parser MUST report J01042
UnexpectedInSwitchBody.

## REQ-4143

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInReturnStatement_annotation_before_value.java]

When expression parsing after `return` fails on a token other than `;`,
`}`, or end of file, the parser MUST report J01043
UnexpectedInReturnStatement.

## REQ-4144

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInThrowStatement_annotation_before_value.java]

When expression parsing after `throw` fails on a token other than `;` or
end of file, the parser MUST report J01044 UnexpectedInThrowStatement.

## REQ-4145

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInParameterList_number_as_parameter.java,
  tests/diagnostics/java/01-syntax/UnexpectedInParameterList_operator_as_parameter.java,
  tests/diagnostics/java/01-syntax/UnexpectedInParameterList_operator_as_parameter_name.java]

When a parameter list holds a token that cannot continue a parameter,
the parser MUST report J01045 UnexpectedInParameterList.

## REQ-4146

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInAssertStatement_annotation_before_condition.java]

When expression parsing after `assert` fails on a token other than `:`,
`;`, or end of file, the parser MUST report J01046
UnexpectedInAssertStatement.

## REQ-4147

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInTryBlock_annotation_without_statement.java]

When statement parsing fails on a token inside a `try` block's statement
loop, the parser MUST report J01047 UnexpectedInTryBlock.

## REQ-4148

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInMethodDeclaration_annotation_before_body.java,
  tests/diagnostics/java/01-syntax/UnexpectedInMethodDeclaration_number_before_body.java,
  tests/diagnostics/java/01-syntax/UnexpectedInMethodDeclaration_operator_before_body.java]

When statement parsing fails on a token inside a method body's statement
loop, the parser MUST report J01048 UnexpectedInMethodDeclaration.

## REQ-4149

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInFieldDeclaration_annotation_after_name.java,
  tests/diagnostics/java/01-syntax/UnexpectedInFieldDeclaration_operator_after_name.java]

When a field declaration holds a token that cannot continue its
declarator, the parser MUST report J01049 UnexpectedInFieldDeclaration.

## REQ-4150

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInIfBody_annotation_as_body.java]

When the body statement after `if (condition)` cannot be parsed from the
current token, the parser MUST report J01050 UnexpectedInIfBody.

## REQ-4151

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInWhileBody_annotation_as_body.java]

When the body statement after `while (condition)` cannot be parsed from
the current token, the parser MUST report J01051 UnexpectedInWhileBody.

## REQ-4152

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInForBody_annotation_as_body.java]

When the body statement after a `for (...)` header cannot be parsed from
the current token, the parser MUST report J01052 UnexpectedInForBody.

## REQ-4153

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/00-lexical/UnterminatedString_string_ended_by_line_break_end_of_file.java,
  tests/diagnostics/java/00-lexical/UnterminatedTextBlock_content_then_eof.java,
  tests/diagnostics/java/00-lexical/UnterminatedTextBlock_opener_then_eof.java,
  tests/diagnostics/java/01-syntax/PrematureEOF_eof_after_unicode_identifier.java,
  tests/diagnostics/java/01-syntax/PrematureEOF_open_at_eof.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_annotations_after_declaration.java]

When the token stream ends while a production still expects a token, the
parser MUST report J01053 PrematureEOF exactly once per file.

## REQ-4154

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/MissingTypeInDeclaration_final_field_without_type.java,
  tests/diagnostics/java/01-syntax/MissingTypeInDeclaration_final_local_without_type.java]

When a modified local-variable declarator has a name that is not `var`,
followed by `=`, `;`, or `,`, and no preceding type, the parser MUST
report J01054 MissingTypeInDeclaration.

## REQ-4156

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInTernaryExpression_annotation_in_else_branch.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTernaryExpression_annotation_in_then_branch.java]

When parsing a ternary expression's `?` or `:` branch fails on the
current token, the parser MUST report J01056
UnexpectedInTernaryExpression.

## REQ-4157

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInCastExpression_annotation_after_cast_type.java]

When the operand after a cast's parenthesized type cannot be parsed, the
parser MUST report J01057 UnexpectedInCastExpression.

## REQ-4158

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInSwitchExpression_annotation_as_case_rule_body.java,
  tests/diagnostics/java/01-syntax/UnexpectedInSwitchExpression_annotation_as_default_rule_body.java]

When statement or expression parsing fails inside a switch-expression
arrow body, the parser MUST report J01058 UnexpectedInSwitchExpression.

## REQ-4159

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_as_argument.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_annotation_in_parentheses.java]

When an annotation stands as a call argument or in parentheses, or a
parenthesized expression holds a token that neither starts nor ends an
expression, the parser MUST report J01059 UnexpectedInPrimaryExpression.

## REQ-4160

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInTypeArgumentList_number_as_later_type_argument.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTypeArgumentList_number_as_type_argument.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTypeArgumentList_operator_as_type_argument.java]

When a type-argument list holds a token that cannot start a type
argument, the parser MUST report J01060 UnexpectedInTypeArgumentList.

## REQ-4161

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInTypeParameterList_number_after_comma.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTypeParameterList_number_as_first_type_parameter.java]

When the token between two type parameters is neither `,`, `>`, nor a
parameter start, the parser MUST report J01061
UnexpectedInTypeParameterList.

## REQ-4162

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInWildcardType_annotation_after_question_mark.java,
  tests/diagnostics/java/01-syntax/UnexpectedInWildcardType_number_after_question_mark.java,
  tests/diagnostics/java/01-syntax/UnexpectedInWildcardType_operator_after_question_mark.java]

When a wildcard type holds a token where `?`, `extends`, `super`, or a
bound type was expected, the parser MUST report J01062
UnexpectedInWildcardType.

## REQ-4163

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInIntersectionType_annotation_after_ampersand.java,
  tests/diagnostics/java/01-syntax/UnexpectedInIntersectionType_number_after_ampersand.java,
  tests/diagnostics/java/01-syntax/UnexpectedInIntersectionType_operator_after_ampersand.java]

When an intersection cast's first type has type arguments and the token
after an `&` in it cannot start a type component, the parser MUST report
J01063 UnexpectedInIntersectionType. Without type arguments javac reads
the parentheses as an expression, so the operand is reported as one.

## REQ-4164

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/YieldMissingValue_yield_without_value.java]

When a `yield` statement has no value expression before its terminating
`;`, the parser MUST report J01064 YieldMissingValue.

## REQ-4165

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/switch.rs,
  tests/diagnostics/java/01-syntax/MixedSwitchStyles_arrow_then_colon_switch_expression.java,
  tests/diagnostics/java/01-syntax/MixedSwitchStyles_arrow_then_colon_switch_statement.java,
  tests/diagnostics/java/01-syntax/MixedSwitchStyles_colon_then_arrow.java]

When one switch body holds both colon-style `case...:` arms and
arrow-style `case... ->` arms, the syntax analysis MUST report J01065
MixedSwitchStyles.

## REQ-4166

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/lambda.rs,
  tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_explicit_then_implicit.java,
  tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_implicit_then_explicit.java,
  tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_var_type_before_release_10.java]

When a lambda parameter list mixes `var`, explicitly typed, and inferred
parameter styles, the syntax analysis MUST report J01066
MixedLambdaParameterTypes once on the list. Before Java 10, `var` names
an explicit type and MUST be classified accordingly.

## REQ-4168

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/crates/vlie-syntax-check-java-tests/src/cases/flow.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/try_catch.rs,
  tests/diagnostics/java/01-syntax/TryWithoutCatchFinally_no_catch_finally_or_resources.java]

When a `try` statement has no `catch` clause, no `finally` clause, and
no resource list, the syntax analysis MUST report J01068
TryWithoutCatchFinally.

## REQ-4169

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/CatchWithoutTry_catch_as_statement.java]

When a `catch` keyword is not attached to a `try` and parser recovery
leaves it as a bare token directly under a block, the syntax analysis
MUST report J01069 CatchWithoutTry.

## REQ-4170

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/FinallyWithoutTry_finally_as_statement.java]

When a `finally` keyword is not attached to a `try` and parser recovery
leaves it as a bare token directly under a block, the syntax analysis
MUST report J01070 FinallyWithoutTry.

## REQ-4171

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ElseWithoutIf_else_after_non_if_statement.java,
  tests/diagnostics/java/01-syntax/ElseWithoutIf_else_starts_block.java]

When an `else` keyword has no owning `if` and parser recovery leaves it
as a bare token directly under a block, the syntax analysis MUST report
J01071 ElseWithoutIf.

## REQ-4172

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/statement.rs,
  tests/diagnostics/java/01-syntax/VoidNotAllowedHere_record_component.java,
  tests/diagnostics/java/01-syntax/VoidNotAllowedHere_void_cast.java,
  tests/diagnostics/java/27-version-gates/PrimitivePatternsUnsupported_void_type_pattern_negative.java,
  tests/diagnostics/java/01-syntax/VoidNotAllowedHere_void_parameter.java]

When `void` is the type of a local variable, field, cast, parameter, or
array element type, the syntax analysis MUST report J01072
VoidNotAllowedHere.

## REQ-4175

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/statement.rs,
  tests/diagnostics/java/01-syntax/StatementNotExpected_class_as_if_body.java,
  tests/diagnostics/java/01-syntax/StatementNotExpected_enum_as_for_each_body.java,
  tests/diagnostics/java/01-syntax/StatementNotExpected_enum_body_before_release_16.java,
  tests/diagnostics/java/01-syntax/StatementNotExpected_interface_as_while_body.java,
  tests/diagnostics/java/01-syntax/StatementNotExpected_interface_body_before_release_16.java]

When a class, interface, enum, or record declaration is the direct body
of an `if`, `while`, `do`, `for`, enhanced `for`, or labeled statement,
the syntax analysis MUST report J01075 StatementNotExpected when the
declaration form is available at the target release. Before Java 16, an
unbraced enum receives the local-type feature error, while an unbraced
interface still reports the statement-position error.

## REQ-4176

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/OrphanedCaseOrDefault_switch_groups.java,
  tests/diagnostics/java/01-syntax/OrphanedCaseOrDefault_default_in_block.java,
  tests/diagnostics/java/01-syntax/OrphanedCaseOrDefault_case_in_block.java,
  tests/diagnostics/java/01-syntax/OrphanedCaseOrDefault_adjacent.java]

When a `case` or `default` label appears outside every switch body, the
syntax analysis MUST report J01076 OrphanedCaseOrDefault.

When that label stands among a block's statements, the syntax analysis
MUST report the code once for the labels and statements from it to the
block's closing brace, because javac reads them as switch block
statement groups.

## REQ-4177

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/statement.rs,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_as_an_if_body.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

A local variable declaration that is the body of an `if`, `else`, loop
or labeled statement MUST report J01077 VariableNotAllowed, because JLS
14.4 admits a declaration only as a block statement, and javac 25
rejects it with `compiler.err.variable.not.allowed`.

## REQ-4178

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure_expressions.rs,
  tests/diagnostics/java/01-syntax/ArrayCreationDimensionAndInitializer_size_and_initializer.java,
  tests/diagnostics/java/01-syntax/ArrayCreationDimensionAndInitializer_syntax_error_in_initializer.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

An array creation expression giving both a dimension size and an
initializer MUST report J01078 ArrayCreationDimensionAndInitializer,
because JLS 15.10.1 admits one or the other, and javac 25 rejects both
with
`compiler.err.illegal.array.creation.both.dimension.and.initialization`.

## REQ-4179

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure_expressions.rs,
  tests/diagnostics/java/01-syntax/ArrayDimensionMissing_neither_size_nor_initializer.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

An array creation expression giving neither a first dimension size nor
an initializer MUST report J01079 ArrayDimensionMissing, because JLS
15.10.1 requires one, and javac 25 rejects it with
`compiler.err.array.dimension.missing`.

## REQ-4180

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure_expressions.rs,
  tests/diagnostics/java/01-syntax/ArrayCreationWithDiamond_diamond_array_creation.java,
  tests/diagnostics/java/01-syntax/ArrayCreationWithDiamond_qualified_element_type.java,
  tests/diagnostics/java/01-syntax/ArrayCreationWithDiamond_syntax_error_in_dimension.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

An array creation expression whose element type has a diamond `<>` MUST
report J01080 ArrayCreationWithDiamond, because JLS 15.10.1 admits no
diamond there, and javac 25 rejects it with
`compiler.err.cannot.create.array.with.diamond`.

## REQ-4181

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure.rs,
  tests/diagnostics/java/01-syntax/DefaultLabelNotAllowed_bare_case_default.java,
  tests/diagnostics/java/01-syntax/DefaultLabelNotAllowed_case_default_before_release_21.java,
  tests/diagnostics/java/01-syntax/DefaultLabelNotAllowed_constant_default_before_release_21.java,
  tests/diagnostics/java/01-syntax/DefaultLabelNotAllowed_default_among_constant_labels.java,
  tests/diagnostics/java/01-syntax/DefaultLabelNotAllowed_null_default_before_release_21.java,
  tests/diagnostics/java/01-syntax/DefaultLabelNotAllowed_reversed_default_null.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

A `default` among the labels of a case label list other than
`case null, default`, a bare `case default` included, MUST report J01081
DefaultLabelNotAllowed, because JLS 14.11.1 admits `default` in a list
only after `null`, and javac 25 rejects it with
`compiler.err.default.label.not.allowed`. Before pattern matching for
switch is available, the pattern-switch feature error takes precedence.

## REQ-4182

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure.rs,
  tests/diagnostics/java/01-syntax/GuardNotAllowed_guard_after_a_constant.java,
  tests/diagnostics/java/01-syntax/GuardNotAllowed_null_default_with_guard.java,
  tests/diagnostics/java/01-syntax/GuardNotAllowed_pattern_variable_named_when_negative.java,
  tests/diagnostics/java/01-syntax/GuardNotAllowed_syntax_error_in_guard.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

A `when` guard after a case label that is not a pattern MUST report
J01082 GuardNotAllowed, because JLS 14.11.1 lets only a pattern label
carry a guard, and javac 25 rejects it with
`compiler.err.guard.not.allowed`.

## REQ-4183

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExtraneousSemicolon_semicolon_before_an_import.java,
  tests/diagnostics/java/01-syntax/ExtraneousSemicolon_several.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

When the target release is 21 or later, a `;` before an import
declaration MUST report J01083 ExtraneousSemicolon, because JLS 7.3
places no such token among the package and import declarations and javac
25 rejects it with `compiler.err.extraneous.semicolon` from release 21.
Semicolons that follow each other MUST report it once, at the first.

## REQ-4184

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure.rs,
  tests/diagnostics/java/01-syntax/VarargsAndOldArraySyntax_brackets_after_a_varargs_name.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

A variable arity parameter with brackets after its name MUST report
J01084 VarargsAndOldArraySyntax, because JLS 8.4.1 admits no brackets
after the name of one, and javac 25 rejects them with
`compiler.err.varargs.and.old.array.syntax`.

## REQ-4185

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure.rs,
  tests/diagnostics/java/01-syntax/RecordComponentOldArraySyntax_brackets_after_a_component_name.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

A record component with brackets after its name MUST report J01085
RecordComponentOldArraySyntax, because JLS 8.10.1 admits no brackets
there, and javac 25 rejects them with
`compiler.err.record.component.and.old.array.syntax`.

## REQ-4186

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure.rs,
  tests/diagnostics/java/01-syntax/ReceiverArrayOrVarargs_varargs_receiver.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

A receiver parameter declared as an array or with variable arity MUST
report J01086 ReceiverArrayOrVarargs, because JLS 8.4 makes a receiver
parameter the enclosing type itself, and javac 25 rejects either with
`compiler.err.array.and.receiver` or
`compiler.err.varargs.and.receiver`.

## REQ-4187

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure.rs,
  tests/diagnostics/java/01-syntax/RestrictedTypeNotAllowed_annotation_interface.java,
  tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/diagnostics/java/01-syntax/RestrictedTypeNotAllowed_class_named_var.java,
  tests/diagnostics/java/01-syntax/RestrictedTypeNotAllowed_record_variable_type.java,
  tests/diagnostics/java/01-syntax/RestrictedTypeNotAllowed_record_variable_type_java_8_negative.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

A restricted identifier used as the name of a type, or `var` used to
declare an array, MUST report J01087 RestrictedTypeNotAllowed, because
JLS 3.9 reserves those identifiers from naming types, and javac 25
rejects the use with `compiler.err.restricted.type.not.allowed` or one
of its variants.

## REQ-4188

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure_expressions.rs,
  tests/diagnostics/java/01-syntax/AnnotationOnClassLiteral_annotated_class_literal.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

A class literal whose type is annotated MUST report J01088
AnnotationOnClassLiteral, because JLS 15.8.2 admits no annotation on the
type of a class literal, and javac 25 rejects one with
`compiler.err.no.annotations.on.dot.class`.

## REQ-4189

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure_expressions.rs,
  tests/diagnostics/java/01-syntax/DotClassExpected_primitive_array_type_as_a_value.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_primitive_type_as_a_value.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_reference_array_type_as_a_value.java]

A primitive type standing where an expression is expected, with no
`.class` after it, MUST report J01089 DotClassExpected, because a
primitive type is an expression only as a class literal (JLS 15.8.2),
and javac 25 rejects it with `compiler.err.dot.class.expected`.

## REQ-4190

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure_expressions.rs,
  tests/diagnostics/java/01-syntax/CreationArgumentsExpected_anonymous_without_arguments.java,
  tests/diagnostics/java/01-syntax/CreationArgumentsExpected_creation_without_arguments.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

An instance creation `new T` with neither an argument list nor array
dimensions MUST report J01090 CreationArgumentsExpected, because JLS
15.9 and 15.10.1 require one of them, and javac 25 rejects it with
`compiler.err.expected2`.

## REQ-4191

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure_expressions.rs,
  tests/diagnostics/java/01-syntax/DimensionAfterEmptyBrackets_size_after_empty_brackets.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java,
  tests/diagnostics/java/02-modifiers-and-declaration/VarWithMultipleDeclarators_validator_syntax_error_in_initializer.java]

An array creation expression giving a dimension size after an empty pair
of brackets MUST report J01091 DimensionAfterEmptyBrackets, because JLS
15.10.1 lists the sized dimensions first, and javac 25 rejects the size
with `compiler.err.expected`.

## REQ-4192

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure_expressions.rs,
  tests/diagnostics/java/01-syntax/TypeArgumentsWithoutQualifier_unqualified_call_with_type_arguments.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

A method invocation with explicit type arguments and no qualifier MUST
report J01092 TypeArgumentsWithoutQualifier, because JLS 15.12 admits
type arguments only after a qualifier and a dot, and javac 25 rejects
the call with `compiler.err.illegal.start.of.expr`.

## REQ-4193

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure.rs,
  tests/diagnostics/java/01-syntax/NonSealedSpelling_non_sealed_with_spaces.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

`non`, `-` and `sealed` separated by white space where `non-sealed`
would be a modifier MUST report J01093 NonSealedSpelling, because JLS
3.9 makes `non-sealed` one keyword with no white space inside it, and
javac 25 rejects the split spelling with
`compiler.err.class.method.or.field.expected`.

## REQ-4194

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure.rs,
  tests/diagnostics/java/01-syntax/UnnamedVariableWithoutInitializer_for_init.java,
  tests/diagnostics/java/01-syntax/UnnamedVariableWithoutInitializer_underscore_identifier_at_release_8.java,
  tests/diagnostics/java/01-syntax/UnnamedVariableWithoutInitializer_unnamed_local_force_preview.java,
  tests/diagnostics/java/01-syntax/UnnamedVariableWithoutInitializer_unnamed_local_release_21.java,
  tests/diagnostics/java/01-syntax/UnnamedVariableWithoutInitializer_unnamed_local_without_initializer.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed_declaration_in_a_block_body.java]

From the release that finalizes unnamed variables, an unnamed local
variable `_` declared with no initializer MUST report J01094
UnnamedVariableWithoutInitializer, because JLS 14.4 requires an unnamed
local variable to have one, and javac 25 rejects it with
`compiler.err.expected`.

## REQ-4195

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure.rs,
  tests/diagnostics/java/01-syntax/CompactSourceFileWithPackage_compact_source_file_without_package.java,
  tests/diagnostics/java/01-syntax/CompactSourceFileWithPackage_package_in_a_compact_source_file.java]

A compact source file that declares a package MUST report J01095
CompactSourceFileWithPackage, because JLS 7.3 places its implicitly
declared class in the unnamed package, and javac 25 rejects the
declaration with
`compiler.err.implicit.class.should.not.have.package.declaration`.

## REQ-4196

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure_expressions.rs,
  tests/diagnostics/java/01-syntax/DotClassExpected_primitive_array_type_as_a_value.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_primitive_type_as_a_value.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_reference_array_type_as_a_value.java]

When a name followed by one or more `[]` stands where a value is
expected, as in `String[] + 3`, and no `.class` or `::` follows it, the
analysis MUST read it as an array type, reporting J01089
DotClassExpected at the token after the type and J08006 UnexpectedType
at its first `[`, because javac 25's `JavacParser.term3` reads the
brackets after a name as an array type, `bracketsSuffix` reports
`dot.class.expected` where no `.class` follows, and `Attr` reports
`unexpected.type` at the array type's tree.

## REQ-4197

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/IncorrectReceiverType_array_receiver_type.java,
  tests/diagnostics/java/01-syntax/IncorrectReceiverType_local_member_receivers.java,
  tests/diagnostics/java/01-syntax/IncorrectReceiverType_outer_class_receiver_in_local_class.java,
  tests/diagnostics/java/01-syntax/IncorrectReceiverType_primitive_receiver.java,
  tests/diagnostics/java/01-syntax/IncorrectReceiverType_receiver_of_another_type.java,
  tests/diagnostics/java/01-syntax/IncorrectReceiverType_same_simple_name_from_class_file.java,
  tests/diagnostics/java/01-syntax/IncorrectReceiverType_type_variable_receiver.java,
  tests/diagnostics/java/01-syntax/IncorrectReceiverType_unresolved_receiver_type.java,
  tests/diagnostics/java/01-syntax/ReceiverArrayOrVarargs_varargs_receiver.java]

A method's receiver parameter whose resolved type is not the class
declaring the method MUST report J01097 IncorrectReceiverType, because
JLS 8.4 fixes the receiver parameter's type to the declaring class and
javac 25 rejects a mismatch with `compiler.err.incorrect.receiver.type`;
a receiver parameter name `Q.this` qualified by another class is
reported under J07012 instead. An unresolved receiver type MUST NOT
report J01097, and a class from a class file with the same simple name
as the declaring class MUST report J01097.

When the mismatched receiver parameter type is an array type or a
qualified or parameterized class type, the semantic analysis MUST record
J01097 at the position javac 25 gives that type's tree—the first
dimension of an array type (its `[` or the annotation ahead of it), or
the last `.` or type argument `<` of a class type—because
`MemberEnter.visitVarDef` reports `incorrect.receiver.type` through
`checkType(tree.vartype, ...)` at the receiver type's tree.

## REQ-4198

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- elaborates: [REQ-9720]

When a `;` stands before an import declaration and the target release is
below 21, the syntax stage MUST report the warning J01098
JExtraneousSemicolonBeforeImport at the semicolon in place of the error
J01083, always on, and treat the file as parsed without error, so its
later stages run, because javac 25 reports
`compiler.warn.extraneous.semicolon` below release 21 and goes on to
attribute the file (JLS 7.3).

## REQ-4213

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/IllegalParenthesizedExpression_type_name_in_parentheses.java,
  tests/diagnostics/java/01-syntax/IllegalParenthesizedExpression_value_in_parentheses.java]

When a simple or qualified name written in parentheses resolves to a
type where an expression belongs, as `(Integer).toString(123)`, the
analysis MUST report J01107 IllegalParenthesizedExpression over the
parenthesized form, at its `(`, because javac 25's `Attr.visitParens`
attributes the enclosed tree and reports
`illegal.parenthesized.expression` at the parentheses when its symbol is
a type or a package; a value in parentheses reports nothing.

## REQ-5319

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ThisAsIdentifier_qualified_this.java,
  tests/diagnostics/java/01-syntax/ThisAsIdentifier_receiver_parameter.java,
  tests/diagnostics/java/01-syntax/ThisAsIdentifier_this_after_primary_selector.java,
  tests/diagnostics/java/01-syntax/ThisAsIdentifier_this_as_field_name.java]

When `this` stands where a declaration's name belongs, other than a
receiver parameter's, the parser MUST report J01099 ThisAsIdentifier at
`this` and read it as the name, so the declaration around it parses as
written, because javac 25 reports `compiler.err.this.as.identifier`
there (JLS 8.4). When `this` follows the `.` after an expression that is
not a name, such as a call, it MUST be reported the same way and read as
the member access's selected name, so the expression before the `.`
stays the access's receiver, because javac reads `this` as a qualified
`this` only after a name (JLS 15.8.4) and as the selected identifier
elsewhere. After a name, `Outer.this` MUST stay a qualified `this`.

## REQ-5320

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural

When an enum body entry after the `;` that ends its constants reads as a
constant, a name other than the enum's own followed by `(`, `{`, `,` or
`;`, the parser MUST report J01100 EnumConstantNotExpected at the first
such entry of the body and read it as a constant, because javac 25
reports `compiler.err.enum.constant.not.expected` there once per body
(JLS 8.9).

## REQ-5321

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure_expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs]

When an annotation has two or more elements and one of them is a bare
value rather than a `name = value` pair, Vlie MUST report J01101
AnnotationValueMustBeNameValue for each such element as an
attribution-stage finding at the position javac 25 gives the value's
tree (such as the operator of `name == "fred"`), because javac 25's
`Annotate` reports `compiler.err.annotation.value.must.be.name.value`
there while attributing the annotation (JLS 9.7.1), allowing an error
inside the value (such as an unresolved `name` at its first token) to
keep its own position under javac's one-error-per-position rule.

## REQ-5322

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural

When two dots `..` stand in Java source where they don't start `...`,
the lexer MUST report J01102 IllegalDot and read the two as one token
that the parser doesn't take as part of any construct, so nothing after
them reports the same fault again, because javac 25 reports
`compiler.err.illegal.dot` from its lexer (JLS 3.11).

## REQ-5323

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/modules/structure.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/recovery.rs]

When a member written `name(...)` with no result type stands in a class,
enum or record whose name it isn't, or in an anonymous class or a
compact source file's class, Vlie MUST report J01103
InvalidMethodDeclaration at the name, because javac 25 reads it as a
method whose result type is missing and reports
`compiler.err.invalid.meth.decl.ret.type.req` (JLS 8.4).

## REQ-5324

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/modules/structure_expressions.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/expressions.rs]

From release 14, an unqualified call of a method named `yield`, as
`yield(a, b)`, `yield()` or `yield(x)` within an expression, MUST report
J01104 InvalidYield at `yield`, because javac 25 reports
`compiler.err.invalid.yield` for any call it reads as one there (JLS
3.9); a `yield` whose parentheses hold one expression and no comma at a
statement's start is a `yield` statement instead.

## REQ-5325

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural

When a switch label's constant is a name that resolves to a type, as
`case String:`, Vlie MUST report J01105 PatternExpected at the name, in
place of J08006, as an attribution-stage finding, because javac 25
reports `compiler.err.pattern.expected` there (JLS 14.11.1).

## REQ-5326

- class: functional
- status: approved
- revised: 2026-11-17
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/modules/version_gates_inner_and_underscore.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/versions.rs]

From the release that finalized unnamed variables, array brackets after
the `_` that declares an unnamed variable, as `int[] _[]`, MUST report
J01106 UnderscoreWithBrackets at the `_`, because javac 25 reports
`compiler.err.use.of.underscore.not.allowed.with.brackets` there (JLS
6.1).

## REQ-5358

- class: functional
- status: approved
- revised: 2026-11-29
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/NotAStatement_annotated_lambda_parameter_with_array_value.java,
  tests/diagnostics/java/01-syntax/NotAStatement_annotated_type_argument_with_array_value.java,
  tests/diagnostics/java/01-syntax/NotAStatement_binary_expression.java]

When a Java expression statement's expression is no statement expression
and holds an unresolved name, the analysis MUST report J01073
NotAStatement recorded at the position javac reports
`compiler.err.not.stmt` and J06004 UnresolvedName at the name, because
javac attributes the erroneous tree and reports the name beside the
syntax error.

## REQ-5418

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/NotAStatement_annotated_lambda_parameter_with_array_value.java,
  tests/diagnostics/java/01-syntax/NotAStatement_annotated_type_argument_with_array_value.java,
  tests/diagnostics/java/01-syntax/NotAStatement_binary_expression.java,
  tests/diagnostics/java/01-syntax/NotAStatement_type_without_a_name.java]

When a Java expression statement's expression is anything but an
assignment, a method call, a class instance creation, or an increment or
decrement, the syntax analysis MUST report J01073 NotAStatement, because
javac 25's `TreeInfo.isExpressionStatement` lists no other expression,
an array creation and a unary operator other than `++` and `--`
included. A primitive or array type with no name after it is such an
expression, as a statement and in a `for` initializer.

## REQ-5712

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/00-lexical/ExpectedHexDigit_letter_after_hex_prefix.java]

The Java front end MUST read type annotations where javac reads them as
part of a type: before a method reference's qualifier, `@A T::new`
wherever an expression starts, a first call argument and a parenthesized
expression included, and on the brackets after an enhanced `for`
variable's name, whose dimensions the variable's declared type takes, so
neither reports J01059 UnexpectedInPrimaryExpression or J01001
ExpectedSemicolon, and an element type that doesn't fit reports J08001
TypeMismatch, because javac 25's `JavacParser.term3` reads type
annotations before a method reference's qualifier as part of it,
`JavacParser.bracketsOpt` reads annotated brackets after a variable's
name, and JLS 10.2 adds those brackets' dimensions to the variable's
type.

## REQ-6800

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedLParen_if_without_parenthesis.java,
  tests/diagnostics/java/01-syntax/ExpectedLParen_switch_without_parenthesis.java,
  tests/diagnostics/java/01-syntax/ExpectedLParen_while_without_parenthesis.java]

When a class-body member with a `void` result or with type parameters
has its name, or the place of its missing name, followed by a token
other than `(`, the parser MUST report J01022 ExpectedLParen at that
token and end the member there, so the class body reads that token next,
because javac 25's `JavacParser.classOrInterfaceBodyDeclaration` reports
`compiler.err.expected` for `'('` at `token.pos` and returns the member
without a parameter list.

## REQ-6801

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/00-lexical/ExpectedHexDigit_letter_after_hex_prefix.java]

When an import's name is followed, with no `;`, by `import`, `@`, a
modifier keyword, `class`, `interface`, `enum`, `record` before a name
or `sealed` before a declaration, the parser MUST report J01001
ExpectedSemicolon at the end of the name and read that token as the
start of the next declaration, leaving inside the fault any annotations
at the top level that modify no declaration, so their types are not
resolved, because javac 25's `JavacParser.importDeclaration` reports
`compiler.err.expected` for `';'` through `accept(SEMI)` without
skipping a token and `parseCompilationUnit` reads on from the next one.

## REQ-6802

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/00-lexical/ExpectedHexDigit_letter_after_hex_prefix.java]

When a `(` in expression position is followed by tokens that javac 25's
`JavacParser.analyzeParens` reads as a parenthesized expression, such as
a literal, a string or an operator expression, the parser MUST read a
parenthesized expression even when `->` follows its `)`, so the
expression is attributed, as `(123)` assigned to `Runnable` gives
J08001, and the `->` is the token after the expression, J01001 at the
end of the `)` in a variable's initializer, because javac decides
between a lambda, a cast and parentheses from the tokens inside the
parentheses alone.

## REQ-6803

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/ArrayCreationDimensionAndInitializer_syntax_error_in_initializer.java]

When a prefix operator, `++`, `--`, `+`, `-`, `~` or `!`, is followed by
`)`, `;`, `}` or `,`, the parser MUST report J01008 ExpectedExpr at that
token, because javac 25's `JavacParser.term3` reads the operand after a
prefix operator and reports `compiler.err.illegal.start.of.expr` at a
token that starts no expression.

## REQ-6815

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/00-lexical/ExpectedHexDigit_letter_after_hex_prefix.java]

When a member of a class, an interface or an enum is written as a name
followed by `{`, the parser MUST read the name as the member's type and
report J01019 ExpectedMemberName at the end of the name, since only a
record's body reads a name followed by `{` as a compact constructor,
because javac 25's `JavacParser.constructorOrMethodOrFieldDeclaration`
takes `Name {` as a constructor only when `isRecord` holds and otherwise
reports `compiler.err.expected` for an identifier where the member's
name is missing.

## REQ-6837

- class: functional
- status: approved
- revised: 2027-01-02
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declaration_recovery.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/diagnostics/java/01-syntax/ExpectedEq_element_pair_without_equals.java]

When a field declarator in the body of an interface or an annotation
interface has no initializer and a `,` or `;` follows its name, the CST
validator MUST report J01025 ExpectedEq at that `,` or `;`, because
javac 25's `JavacParser.variableDeclaratorRest` requires an initializer
there and reports `compiler.err.expected: =` at the token after the
name.

`interface J { int x; }` gets the error at the `;`, and `int y, z = 1;`
in an interface gets it at the `,`.

## REQ-6873

- class: functional
- status: approved
- revised: 2026-12-05
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/00-lexical/ExpectedHexDigit_letter_after_hex_prefix.java]

The Java parser MUST read `yield (` followed, after the matching `)`, by
`->` as a `yield` statement whose value is a lambda, whatever the
parentheses hold, so error-prone's
`yield (annos, state) -> annos.contains(..)` in `BugChecker` parses with
no J01104 or J01001, because javac 25's parser decides a parenthesized
`yield` by that `->` before it weighs a comma or empty parentheses.
