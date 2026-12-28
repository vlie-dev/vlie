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
- tests: [tests/diagnostics/java/00-lexical/ExpectedHexDigit.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_q.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_z.java]

When a local-variable declaration, expression statement, `import`,
`package`, or module directive is not terminated by `;` before end of
file, the parser MUST report J01001 ExpectedSemicolon.

## REQ-4102

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedLParen.java,
  tests/diagnostics/java/01-syntax/ExpectedLParen_002.java,
  tests/diagnostics/java/01-syntax/ExpectedLParen_003.java]

When a parenthesized construct (an `if`, `while`, `for`, or `switch`
header, a parameter list, a cast, call arguments, a record header, or
annotation arguments) is not closed by `)`, the parser MUST report
J01002 ExpectedRParen.

## REQ-4103

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedRBracket.java,
  tests/diagnostics/java/01-syntax/ExpectedRBracket_002.java,
  tests/diagnostics/java/01-syntax/ExpectedRBracket_003.java,
  tests/diagnostics/java/01-syntax/ParameterizedTypeWithoutMethodReference.java]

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
  [tests/diagnostics/java/00-lexical/IllegalLineContinuation.java,
  tests/diagnostics/java/00-lexical/IllegalLineContinuation_end.java,
  tests/diagnostics/java/00-lexical/IllegalLineContinuation_multi.java,
  tests/diagnostics/java/01-syntax/ExpectedRBrace_open_body_before_public.java,
  tests/diagnostics/java/01-syntax/ExpectedRBrace_open_body_before_protected.java,
  tests/diagnostics/java/01-syntax/ExpectedRBrace_open_body_before_private.java,
  tests/diagnostics/java/01-syntax/ExpectedRBrace_open_body_before_annotated_member.java]

When a block, class, enum, or record body's member or statement loop
ends on a token other than `}` before end of file, the parser MUST
report J01004 ExpectedRBrace.

## REQ-4105

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedComma.java,
  tests/diagnostics/java/01-syntax/ExpectedComma_002.java,
  tests/diagnostics/java/01-syntax/ExpectedComma_003.java]

When two elements of an argument list, array initializer, or enumeration
appear adjacent without a separating `,`, the parser MUST report J01005
ExpectedComma once per offset.

## REQ-4106

- class: functional
- status: approved
- revised: 2026-12-20
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedIdent.java,
  tests/diagnostics/java/01-syntax/ExpectedIdent_002.java,
  tests/diagnostics/java/01-syntax/ExpectedIdent_003.java,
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
- tests: [tests/diagnostics/java/01-syntax/ExpectedType.java,
  tests/diagnostics/java/01-syntax/ExpectedType_002.java,
  tests/diagnostics/java/01-syntax/ExpectedType_003.java]

When a field, parameter, cast, or `extends` type position holds a token
that cannot start a type, the parser MUST report J01007 ExpectedType.

## REQ-4108

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ArrayCreationDimensionAndInitializer_syntax_error_in_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_002.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_local_empty_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_annotation_trailing_comma.java,
  tests/diagnostics/java/01-syntax/PrematureEOF_003.java]

When a position that requires an expression holds a token that cannot
start one, the parser MUST report J01008 ExpectedExpr.

## REQ-4109

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedColon.java,
  tests/diagnostics/java/01-syntax/ExpectedColon_002.java,
  tests/diagnostics/java/01-syntax/ExpectedColon_003.java]

When a conditional `?:` expression's true branch is followed by a token
other than `:`, the parser MUST report J01009 ExpectedColon.

## REQ-4110

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedArrow.java,
  tests/diagnostics/java/01-syntax/ExpectedArrow_002.java,
  tests/diagnostics/java/01-syntax/ExpectedArrow_003.java]

When a `case` value list in a switch label is followed by neither `->`
nor `:`, the parser MUST report J01010 ExpectedArrow.

## REQ-4111

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ExpectedExtendsImplements.java,
  tests/diagnostics/java/01-syntax/ExpectedExtendsImplements_002.java,
  tests/diagnostics/java/01-syntax/ExpectedExtendsImplements_003.java]

When `extends` or `implements` in a supertype clause is not followed by
a type, the parser MUST report J01011 ExpectedExtendsImplements.

## REQ-4112

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedIn.java,
  tests/diagnostics/java/01-syntax/ExpectedIn_002.java,
  tests/diagnostics/java/01-syntax/ExpectedIn_003.java]

When an enhanced `for` header's loop variable is followed by a token
other than `:`, the parser MUST report J01012 ExpectedIn.

## REQ-4115

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedDot.java,
  tests/diagnostics/java/01-syntax/ExpectedDot_002.java,
  tests/diagnostics/java/01-syntax/ExpectedDot_003.java]

When an identifier in a qualified name is followed by another identifier
instead of `.`, the parser MUST report J01015 ExpectedDot.

## REQ-4116

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedQualifiedName.java,
  tests/diagnostics/java/01-syntax/ExpectedQualifiedName_002.java,
  tests/diagnostics/java/01-syntax/ExpectedQualifiedName_003.java]

When the qualified name after an `import` or `package` keyword has no
readable initial identifier, the parser MUST report J01016
ExpectedQualifiedName.

## REQ-4117

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedLambdaParam.java,
  tests/diagnostics/java/01-syntax/ExpectedLambdaParam_002.java]

When a lambda `->` is reached with no preceding `()` or identifier-list
parameter form, the parser MUST report J01017 ExpectedLambdaParam.

## REQ-4118

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedAnnotationName.java,
  tests/diagnostics/java/01-syntax/ExpectedAnnotationName_002.java,
  tests/diagnostics/java/01-syntax/ExpectedAnnotationName_003.java]

When `@` is followed by end of file or a token that cannot start an
identifier, the parser MUST report J01018 ExpectedAnnotationName.

## REQ-4119

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/ExpectedHexDigit.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_q.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_z.java]

When a recognized member declaration in a class body has no token that
can name the member, the parser MUST report J01019 ExpectedMemberName.

## REQ-4120

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedModuleDirective.java,
  tests/diagnostics/java/01-syntax/ExpectedModuleDirective_002.java,
  tests/diagnostics/java/01-syntax/ExpectedModuleDirective_003.java]

When a module body holds a token that is none of the directive keywords
(`requires`, `exports`, `opens`, `uses`, `provides`), the parser MUST
report J01020 ExpectedModuleDirective.

## REQ-4121

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedLBrace.java,
  tests/diagnostics/java/01-syntax/ExpectedLBrace_002.java,
  tests/diagnostics/java/01-syntax/ExpectedLBrace_003.java]

When a type, method, or block production that requires a body is not
followed by `{`, the parser MUST report J01021 ExpectedLBrace.

## REQ-4122

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedLParen.java,
  tests/diagnostics/java/01-syntax/ExpectedLParen_002.java,
  tests/diagnostics/java/01-syntax/ExpectedLParen_003.java]

When an `if`, `while`, `for`, or `switch` keyword is not followed by
`(`, the parser MUST report J01022 ExpectedLParen.

## REQ-4123

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedWhileKeyword.java,
  tests/diagnostics/java/01-syntax/ExpectedWhileKeyword_002.java,
  tests/diagnostics/java/01-syntax/ExpectedWhileKeyword_003.java]

When a `do` statement's body block is followed by a token other than
`while`, the parser MUST report J01023 ExpectedWhileKeyword.

## REQ-4124

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedAt.java,
  tests/diagnostics/java/01-syntax/ExpectedAt_002.java,
  tests/diagnostics/java/01-syntax/ExpectedAt_003.java]

When an annotation-required position holds a token that is not `@` and
cannot begin an annotation, the parser MUST report J01024 ExpectedAt.

## REQ-4125

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedEq.java,
  tests/diagnostics/java/01-syntax/ExpectedEq_002.java,
  tests/diagnostics/java/01-syntax/ExpectedEq_003.java]

When a declarator or for-init clause that requires `=` before its
initializer holds a different token, the parser MUST report J01025
ExpectedEq.

## REQ-4126

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedGt.java,
  tests/diagnostics/java/01-syntax/ExpectedGt_002.java,
  tests/diagnostics/java/01-syntax/ExpectedGt_003.java]

When a type-argument or type-parameter list is not closed by `>`, the
parser MUST report J01026 ExpectedGt.

## REQ-4127

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExpectedGt_003.java,
  tests/diagnostics/java/01-syntax/ExpectedLBrace_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInDeclaration_002.java]

When a declaration position holds a token that starts no declaration
form, the parser MUST report J01027 UnexpectedInDeclaration.

## REQ-4128

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInStatement.java,
  tests/diagnostics/java/01-syntax/UnexpectedInStatement_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInStatement_003.java]

When a statement position holds a token that matches no statement form,
the parser MUST report J01028 UnexpectedInStatement.

## REQ-4129

- class: functional
- status: approved
- revised: 2026-12-23
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/ArrayCreationWithDiamond_syntax_error_in_dimension.java,
  tests/diagnostics/java/01-syntax/GuardNotAllowed_syntax_error_in_guard.java,
  tests/diagnostics/java/01-syntax/UnexpectedInExpression.java,
  tests/diagnostics/java/01-syntax/ParameterizedTypeWithoutMethodReference.java]

When the primary-expression dispatch finds a token that starts no
expression, the parser MUST report J01029 UnexpectedInExpression. The
parser MUST also report it when a complete parameterized type in
expression position lacks the method-reference suffix.

## REQ-4130

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInType.java,
  tests/diagnostics/java/01-syntax/UnexpectedInType_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInType_003.java]

When a type position holds a token from which no type can start, the
parser MUST report J01030 UnexpectedInType.

## REQ-4131

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedAfterCaseLabel.java,
  tests/diagnostics/java/01-syntax/UnexpectedAfterCaseLabel_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedAfterCaseLabel_003.java]

When the token after a case label's value is neither `->`, `:`, nor a
valid statement start, the parser MUST report J01031
UnexpectedAfterCaseLabel.

## REQ-4132

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedColonInForEach.java,
  tests/diagnostics/java/01-syntax/UnexpectedColonInForEach_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedColonInForEach_003.java]

When a `for` header committed to the three-clause form has `:` where a
`;` separator is expected, the parser MUST report J01032
UnexpectedColonInForEach.

## REQ-4133

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInClassBody.java,
  tests/diagnostics/java/01-syntax/UnexpectedInClassBody_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInClassBody_003.java]

When a class-body position holds a token that starts no member, the
parser MUST report J01033 UnexpectedInClassBody.

## REQ-4134

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedAfterMethodRef.java,
  tests/diagnostics/java/01-syntax/UnexpectedAfterMethodRef_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedAfterMethodRef_003.java]

When a method reference's `::` is followed by a token that is neither an
identifier, `new`, nor a type-argument start, the parser MUST report
J01034 UnexpectedAfterMethodRef.

## REQ-4135

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInAnnotationArg.java,
  tests/diagnostics/java/01-syntax/UnexpectedInAnnotationArg_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInAnnotationArg_003.java]

When an annotation argument list holds a token that cannot continue the
element value, the parser MUST report J01035 UnexpectedInAnnotationArg.

## REQ-4136

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInImport_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInImport_before_record.java]

When an import declaration holds a token that cannot continue its
qualified path, the parser MUST report J01036 UnexpectedInImport.

## REQ-4137

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInRecordComponent.java,
  tests/diagnostics/java/01-syntax/UnexpectedInRecordComponent_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInRecordComponent_003.java]

When a record component list holds a token that cannot continue a
component declaration, the parser MUST report J01037
UnexpectedInRecordComponent.

## REQ-4138

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInEnumBody.java,
  tests/diagnostics/java/01-syntax/UnexpectedInEnumBody_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInEnumBody_003.java]

When an enum body holds a token that starts no enum constant or member,
the parser MUST report J01038 UnexpectedInEnumBody.

## REQ-4139

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInModule.java,
  tests/diagnostics/java/01-syntax/UnexpectedInModule_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInModule_003.java]

When a module body holds a token that cannot start a directive and the
directive loop bumps past it, the parser MUST report J01039
UnexpectedInModule.

## REQ-4140

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInTypeParams.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTypeParams_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTypeParams_003.java]

When a type-parameter list holds a token that cannot begin a type
parameter, the parser MUST report J01040 UnexpectedInTypeParams.

## REQ-4141

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInRecordBody.java,
  tests/diagnostics/java/01-syntax/UnexpectedInRecordBody_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInRecordBody_003.java]

When a record body holds a token that starts no record member, the
parser MUST report J01041 UnexpectedInRecordBody.

## REQ-4142

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInSwitchBody.java,
  tests/diagnostics/java/01-syntax/UnexpectedInSwitchBody_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInSwitchBody_003.java]

When a switch body holds a token that starts neither a `case` or
`default` label nor a statement, the parser MUST report J01042
UnexpectedInSwitchBody.

## REQ-4143

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInReturnStatement.java,
  tests/diagnostics/java/01-syntax/UnexpectedInReturnStatement_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInReturnStatement_003.java]

When expression parsing after `return` fails on a token other than `;`,
`}`, or end of file, the parser MUST report J01043
UnexpectedInReturnStatement.

## REQ-4144

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInThrowStatement.java,
  tests/diagnostics/java/01-syntax/UnexpectedInThrowStatement_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInThrowStatement_003.java]

When expression parsing after `throw` fails on a token other than `;` or
end of file, the parser MUST report J01044 UnexpectedInThrowStatement.

## REQ-4145

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInParameterList.java,
  tests/diagnostics/java/01-syntax/UnexpectedInParameterList_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInParameterList_003.java]

When a parameter list holds a token that cannot continue a parameter,
the parser MUST report J01045 UnexpectedInParameterList.

## REQ-4146

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInAssertStatement.java,
  tests/diagnostics/java/01-syntax/UnexpectedInAssertStatement_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInAssertStatement_003.java]

When expression parsing after `assert` fails on a token other than `:`,
`;`, or end of file, the parser MUST report J01046
UnexpectedInAssertStatement.

## REQ-4147

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInTryBlock.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTryBlock_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTryBlock_003.java]

When statement parsing fails on a token inside a `try` block's statement
loop, the parser MUST report J01047 UnexpectedInTryBlock.

## REQ-4148

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInMethodDeclaration.java,
  tests/diagnostics/java/01-syntax/UnexpectedInMethodDeclaration_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInMethodDeclaration_003.java]

When statement parsing fails on a token inside a method body's statement
loop, the parser MUST report J01048 UnexpectedInMethodDeclaration.

## REQ-4149

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInFieldDeclaration.java,
  tests/diagnostics/java/01-syntax/UnexpectedInFieldDeclaration_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInFieldDeclaration_003.java]

When a field declaration holds a token that cannot continue its
declarator, the parser MUST report J01049 UnexpectedInFieldDeclaration.

## REQ-4150

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInIfBody.java,
  tests/diagnostics/java/01-syntax/UnexpectedInIfBody_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInIfBody_003.java]

When the body statement after `if (condition)` cannot be parsed from the
current token, the parser MUST report J01050 UnexpectedInIfBody.

## REQ-4151

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInWhileBody.java,
  tests/diagnostics/java/01-syntax/UnexpectedInWhileBody_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInWhileBody_003.java]

When the body statement after `while (condition)` cannot be parsed from
the current token, the parser MUST report J01051 UnexpectedInWhileBody.

## REQ-4152

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/UnexpectedInForBody.java,
  tests/diagnostics/java/01-syntax/UnexpectedInForBody_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInForBody_003.java]

When the body statement after a `for (...)` header cannot be parsed from
the current token, the parser MUST report J01052 UnexpectedInForBody.

## REQ-4153

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/00-lexical/UnterminatedTextBlock.java,
  tests/diagnostics/java/00-lexical/UnterminatedTextBlock_content.java,
  tests/diagnostics/java/00-lexical/UnterminatedTextBlock_empty.java,
  tests/diagnostics/java/01-syntax/PrematureEOFAfterUnicode.java]

When the token stream ends while a production still expects a token, the
parser MUST report J01053 PrematureEOF exactly once per file.

## REQ-4154

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/MissingTypeInDeclaration.java,
  tests/diagnostics/java/01-syntax/MissingTypeInDeclaration_002.java,
  tests/diagnostics/java/01-syntax/MissingTypeInDeclaration_003.java]

When a modified local-variable declarator has a name that is not `var`,
followed by `=`, `;`, or `,`, and no preceding type, the parser MUST
report J01054 MissingTypeInDeclaration.

## REQ-4156

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInTernaryExpression.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTernaryExpression_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTernaryExpression_003.java]

When parsing a ternary expression's `?` or `:` branch fails on the
current token, the parser MUST report J01056
UnexpectedInTernaryExpression.

## REQ-4157

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInCastExpression.java,
  tests/diagnostics/java/01-syntax/UnexpectedInCastExpression_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInCastExpression_003.java]

When the operand after a cast's parenthesized type cannot be parsed, the
parser MUST report J01057 UnexpectedInCastExpression.

## REQ-4158

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInSwitchExpression.java,
  tests/diagnostics/java/01-syntax/UnexpectedInSwitchExpression_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInSwitchExpression_003.java]

When statement or expression parsing fails inside a switch-expression
arrow body, the parser MUST report J01058 UnexpectedInSwitchExpression.

## REQ-4159

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInPrimaryExpression_003.java]

When expression parsing fails inside an argument list or a parenthesized
expression, the parser MUST report J01059 UnexpectedInPrimaryExpression.

## REQ-4160

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInTypeArgumentList.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTypeArgumentList_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTypeArgumentList_003.java]

When a type-argument list holds a token that cannot start a type
argument, the parser MUST report J01060 UnexpectedInTypeArgumentList.

## REQ-4161

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInTypeParameterList.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTypeParameterList_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInTypeParameterList_003.java]

When the token between two type parameters is neither `,`, `>`, nor a
parameter start, the parser MUST report J01061
UnexpectedInTypeParameterList.

## REQ-4162

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInWildcardType.java,
  tests/diagnostics/java/01-syntax/UnexpectedInWildcardType_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInWildcardType_003.java]

When a wildcard type holds a token where `?`, `extends`, `super`, or a
bound type was expected, the parser MUST report J01062
UnexpectedInWildcardType.

## REQ-4163

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/UnexpectedInIntersectionType.java,
  tests/diagnostics/java/01-syntax/UnexpectedInIntersectionType_002.java,
  tests/diagnostics/java/01-syntax/UnexpectedInIntersectionType_003.java]

When the token after `&` in an intersection type cannot start a type
component, the parser MUST report J01063 UnexpectedInIntersectionType.

## REQ-4164

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/YieldMissingValue.java,
  tests/diagnostics/java/01-syntax/YieldMissingValue_002.java,
  tests/diagnostics/java/01-syntax/YieldMissingValue_003.java]

When a `yield` statement has no value expression before its terminating
`;`, the parser MUST report J01064 YieldMissingValue.

## REQ-4165

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/MixedSwitchStyles.java,
  tests/diagnostics/java/01-syntax/MixedSwitchStyles_002.java,
  tests/diagnostics/java/01-syntax/MixedSwitchStyles_003.java]

When one switch body holds both colon-style `case...:` arms and
arrow-style `case... ->` arms, the syntax analysis MUST report J01065
MixedSwitchStyles.

## REQ-4166

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes.java,
  tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_002.java,
  tests/diagnostics/java/01-syntax/MixedLambdaParameterTypes_003.java]

When a lambda parameter list mixes `var`, explicitly typed, and inferred
parameter styles, the syntax analysis MUST report J01066
MixedLambdaParameterTypes once on the list.

## REQ-4168

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/TryWithoutCatchFinally.java,
  tests/diagnostics/java/01-syntax/TryWithoutCatchFinally_002.java,
  tests/diagnostics/java/01-syntax/TryWithoutCatchFinally_003.java]

When a `try` statement has no `catch` clause, no `finally` clause, and
no resource list, the syntax analysis MUST report J01068
TryWithoutCatchFinally.

## REQ-4169

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/CatchWithoutTry.java,
  tests/diagnostics/java/01-syntax/CatchWithoutTry_002.java,
  tests/diagnostics/java/01-syntax/CatchWithoutTry_003.java]

When a `catch` keyword is not attached to a `try` and parser recovery
leaves it as a bare token directly under a block, the syntax analysis
MUST report J01069 CatchWithoutTry.

## REQ-4170

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/FinallyWithoutTry.java,
  tests/diagnostics/java/01-syntax/FinallyWithoutTry_002.java,
  tests/diagnostics/java/01-syntax/FinallyWithoutTry_003.java]

When a `finally` keyword is not attached to a `try` and parser recovery
leaves it as a bare token directly under a block, the syntax analysis
MUST report J01070 FinallyWithoutTry.

## REQ-4171

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ElseWithoutIf.java,
  tests/diagnostics/java/01-syntax/ElseWithoutIf_002.java,
  tests/diagnostics/java/01-syntax/ElseWithoutIf_003.java]

When an `else` keyword has no owning `if` and parser recovery leaves it
as a bare token directly under a block, the syntax analysis MUST report
J01071 ElseWithoutIf.

## REQ-4172

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/VoidNotAllowedHere.java,
  tests/diagnostics/java/01-syntax/VoidNotAllowedHere_002.java,
  tests/diagnostics/java/01-syntax/VoidNotAllowedHere_003.java]

When `void` is the type of a local variable, field, cast, parameter, or
array element type, the syntax analysis MUST report J01072
VoidNotAllowedHere.

## REQ-4175

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/StatementNotExpected.java,
  tests/diagnostics/java/01-syntax/StatementNotExpected_002.java,
  tests/diagnostics/java/01-syntax/StatementNotExpected_003.java]

When a class, interface, enum, or record declaration is the direct body
of an `if`, `while`, `do`, `for`, enhanced `for`, or labeled statement,
the syntax analysis MUST report J01075 StatementNotExpected.

## REQ-4176

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/OrphanedCaseOrDefault.java,
  tests/diagnostics/java/01-syntax/OrphanedCaseOrDefault_002.java,
  tests/diagnostics/java/01-syntax/OrphanedCaseOrDefault_003.java]

When a `case` or `default` label appears outside every switch body, the
syntax analysis MUST report J01076 OrphanedCaseOrDefault.

## REQ-4177

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java,
  tests/diagnostics/java/01-syntax/VariableNotAllowed.java]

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
  [tests/diagnostics/java/01-syntax/ArrayCreationDimensionAndInitializer.java,
  tests/diagnostics/java/01-syntax/ArrayCreationDimensionAndInitializer_syntax_error_in_initializer.java,
  tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java]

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
- tests: [tests/diagnostics/java/01-syntax/ArrayDimensionMissing.java,
  tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java]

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
  [tests/diagnostics/java/01-syntax/ArrayCreationWithDiamond.java,
  tests/diagnostics/java/01-syntax/ArrayCreationWithDiamond_syntax_error_in_dimension.java,
  tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java]

An array creation expression whose element type has a diamond `<>` MUST
report J01080 ArrayCreationWithDiamond, because JLS 15.10.1 admits no
diamond there, and javac 25 rejects it with
`compiler.err.cannot.create.array.with.diamond`.

## REQ-4181

- class: functional
- status: approved
- revised: 2026-11-16
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/DefaultLabelNotAllowed.java,
  tests/diagnostics/java/01-syntax/DefaultLabelNotAllowed_bare.java,
  tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java]

A `default` among the labels of a case label list other than
`case null, default`, a bare `case default` included, MUST report J01081
DefaultLabelNotAllowed, because JLS 14.11.1 admits `default` in a list
only after `null`, and javac 25 rejects it with
`compiler.err.default.label.not.allowed`.

## REQ-4182

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/GuardNotAllowed.java,
  tests/diagnostics/java/01-syntax/GuardNotAllowed_syntax_error_in_guard.java,
  tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java]

A `when` guard after a case label that is not a pattern MUST report
J01082 GuardNotAllowed, because JLS 14.11.1 lets only a pattern label
carry a guard, and javac 25 rejects it with
`compiler.err.guard.not.allowed`.

## REQ-4183

- class: functional
- status: approved
- revised: 2026-12-19
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ExtraneousSemicolon.java,
  tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java]

When the target release is 21 or later, a `;` before an import
declaration MUST report J01083 ExtraneousSemicolon, because JLS 7.3
places no such token among the package and import declarations and javac
25 rejects it with `compiler.err.extraneous.semicolon` from release 21.

## REQ-4184

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java,
  tests/diagnostics/java/01-syntax/VarargsAndOldArraySyntax.java]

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
  [tests/diagnostics/java/01-syntax/RecordComponentOldArraySyntax.java,
  tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java]

A record component with brackets after its name MUST report J01085
RecordComponentOldArraySyntax, because JLS 8.10.1 admits no brackets
there, and javac 25 rejects them with
`compiler.err.record.component.and.old.array.syntax`.

## REQ-4186

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/ReceiverArrayOrVarargs.java,
  tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java]

A receiver parameter declared as an array or with variable arity MUST
report J01086 ReceiverArrayOrVarargs, because JLS 8.4 makes a receiver
parameter the enclosing type itself, and javac 25 rejects either with
`compiler.err.array.and.receiver` or
`compiler.err.varargs.and.receiver`.

## REQ-4187

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/RestrictedTypeNotAllowed.java,
  tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java]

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
  [tests/diagnostics/java/01-syntax/AnnotationOnClassLiteral.java,
  tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java]

A class literal whose type is annotated MUST report J01088
AnnotationOnClassLiteral, because JLS 15.8.2 admits no annotation on the
type of a class literal, and javac 25 rejects one with
`compiler.err.no.annotations.on.dot.class`.

## REQ-4189

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/DotClassExpected.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_array_type.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_reference_array_type.java]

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
  [tests/diagnostics/java/01-syntax/CreationArgumentsExpected.java,
  tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java]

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
  [tests/diagnostics/java/01-syntax/DimensionAfterEmptyBrackets.java,
  tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java,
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
  [tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java,
  tests/diagnostics/java/01-syntax/TypeArgumentsWithoutQualifier.java]

A method invocation with explicit type arguments and no qualifier MUST
report J01092 TypeArgumentsWithoutQualifier, because JLS 15.12 admits
type arguments only after a qualifier and a dot, and javac 25 rejects
the call with `compiler.err.illegal.start.of.expr`.

## REQ-4193

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests: [tests/diagnostics/java/01-syntax/NonSealedSpelling.java,
  tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java]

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
  [tests/diagnostics/java/01-syntax/SyntaxShapes_legal_counterparts_negative.java,
  tests/diagnostics/java/01-syntax/UnnamedVariableWithoutInitializer.java]

An unnamed local variable `_` declared with no initializer MUST report
J01094 UnnamedVariableWithoutInitializer, because JLS 14.4 requires an
unnamed local variable to have one, and javac 25 rejects it with
`compiler.err.expected`.

## REQ-4195

- class: functional
- status: approved
- revised: 2026-11-13
- verification: behavioural
- tests:
  [tests/diagnostics/java/01-syntax/CompactSourceFileWithPackage.java,
  tests/diagnostics/java/01-syntax/CompactSourceFileWithPackage_unnamed_package_negative.java]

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
- tests: [tests/diagnostics/java/01-syntax/DotClassExpected.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_array_type.java,
  tests/diagnostics/java/01-syntax/DotClassExpected_reference_array_type.java]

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
- tests: [tests/diagnostics/java/01-syntax/IncorrectReceiverType.java,
  tests/diagnostics/java/01-syntax/IncorrectReceiverType_array_and_parameterized.java,
  tests/diagnostics/java/01-syntax/ReceiverArrayOrVarargs.java]

A method's receiver parameter whose type is not the class declaring the
method MUST report J01097 IncorrectReceiverType, because JLS 8.4 fixes
the receiver parameter's type to the declaring class and javac 25
rejects a mismatch with `compiler.err.incorrect.receiver.type`; a
receiver parameter name `Q.this` qualified by another class is reported
under J07012 instead.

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
  [tests/diagnostics/java/01-syntax/IllegalParenthesizedExpression.java,
  tests/diagnostics/java/01-syntax/IllegalParenthesizedExpression_value_negative.java]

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
- tests: [tests/diagnostics/java/01-syntax/ThisAsIdentifier.java,
  tests/diagnostics/java/01-syntax/ThisAsIdentifier_receiver_negative.java,
  tests/diagnostics/java/01-syntax/ThisAsIdentifier_after_primary_selector.java,
  tests/diagnostics/java/01-syntax/ThisAsIdentifier_qualified_this_negative.java]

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
  [tests/diagnostics/java/01-syntax/JNotAStatement_annotated_lambda_parameter_with_array_value_negative.java,
  tests/diagnostics/java/01-syntax/JNotAStatement_annotated_type_argument_with_array_value_negative.java,
  tests/diagnostics/java/01-syntax/NotAStatement.java]

When a Java expression statement's expression is no statement expression
and holds an unresolved name, the analysis MUST report J01073
NotAStatement recorded at the position javac reports
`compiler.err.not.stmt` and J06004 UnresolvedName at the name, because
javac attributes the erroneous tree and reports the name beside the
syntax error.

## REQ-5418

- class: functional
- status: approved
- revised: 2026-11-29
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/diagnostics/java/01-syntax/JNotAStatement_annotated_lambda_parameter_with_array_value_negative.java,
  tests/diagnostics/java/01-syntax/JNotAStatement_annotated_type_argument_with_array_value_negative.java,
  tests/diagnostics/java/01-syntax/NotAStatement.java]

When a Java expression statement's expression is anything but an
assignment, a method call, a class instance creation, or an increment or
decrement, the syntax analysis MUST report J01073 NotAStatement, because
javac 25's `TreeInfo.isExpressionStatement` lists no other expression,
an array creation and a unary operator other than `++` and `--`
included.

## REQ-5712

- class: functional
- status: approved
- revised: 2026-12-03
- verification: behavioural
- elaborates: [REQ-7200]
- tests: [tests/diagnostics/java/00-lexical/ExpectedHexDigit.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_q.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_z.java]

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
- tests: [tests/diagnostics/java/01-syntax/ExpectedLParen.java,
  tests/diagnostics/java/01-syntax/ExpectedLParen_002.java,
  tests/diagnostics/java/01-syntax/ExpectedLParen_003.java]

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
- tests: [tests/diagnostics/java/00-lexical/ExpectedHexDigit.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_q.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_z.java]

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
- tests: [tests/diagnostics/java/00-lexical/ExpectedHexDigit.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_q.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_z.java]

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
  [tests/diagnostics/java/01-syntax/ArrayCreationDimensionAndInitializer_syntax_error_in_initializer.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr.java,
  tests/diagnostics/java/01-syntax/ExpectedExpr_002.java]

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
- tests: [tests/diagnostics/java/00-lexical/ExpectedHexDigit.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_q.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_z.java]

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
- revised: 2026-12-19
- verification: behavioural
- elaborates: [REQ-7200]
- tests: [tests/diagnostics/java/01-syntax/ExpectedEq.java,
  tests/diagnostics/java/01-syntax/ExpectedEq_002.java,
  tests/diagnostics/java/01-syntax/ExpectedEq_003.java]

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
- tests: [tests/diagnostics/java/00-lexical/ExpectedHexDigit.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_q.java,
  tests/diagnostics/java/00-lexical/ExpectedHexDigit_z.java]

The Java parser MUST read `yield (` followed, after the matching `)`, by
`->` as a `yield` statement whose value is a lambda, whatever the
parentheses hold, so error-prone's
`yield (annos, state) -> annos.contains(..)` in `BugChecker` parses with
no J01104 or J01001, because javac 25's parser decides a parenthesized
`yield` by that `->` before it weighs a comma or empty parentheses.
