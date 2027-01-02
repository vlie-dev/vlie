---
artifact: requirements
topic: java-diagnostics-documentation-comment-syntax
revised: 2026-12-29
---

# Java Diagnostics Documentation Comment Syntax requirements

## REQ-5329

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs]

When an `&` in a documentation comment javac reads starts no entity
name, decimal reference or hexadecimal reference, the CST validator MUST
report J28001 DocBadEntity at the last character the entity read, in
javac's lint category `-Xdoclint`, off by default, because javac 25
reports `compiler.err.dc.bad.entity` there under `-Xdoclint`.

## REQ-5330

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a block tag of a documentation comment javac reads is named for a
tag javac allows only inline, such as `@code`, the CST validator MUST
report J28002 DocBadInlineTag at the last character of the tag's name,
in javac's lint category `-Xdoclint`, off by default, because javac 25
reports `compiler.err.dc.bad.inline.tag` there under `-Xdoclint`.

## REQ-5331

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When an `@param <` tag of a documentation comment javac reads has no `>`
after the type parameter's name, the CST validator MUST report J28003
DocGtExpected at the character after the name, in javac's lint category
`-Xdoclint`, off by default, because javac 25 reports
`compiler.err.dc.gt.expected` there under `-Xdoclint`.

## REQ-5332

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When an `@param` or `@serialField` tag of a documentation comment javac
reads names no Java identifier, the CST validator MUST report J28004
DocIdentifierExpected at the tag's last character, in javac's lint
category `-Xdoclint`, off by default, because javac 25 reports
`compiler.err.dc.identifier.expected` there under `-Xdoclint`.

## REQ-5333

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a `<!` in a documentation comment javac reads starts no HTML
comment, doctype or `<![CDATA[`, or starts a CDATA section the comment
never closes, the CST validator MUST report J28005 DocInvalidHtml at the
last character it read, in javac's lint category `-Xdoclint`, off by
default, because javac 25 reports `compiler.err.dc.invalid.html` there
under `-Xdoclint`.

## REQ-5334

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a `<` in a documentation comment javac reads starts no complete
start tag, end tag, HTML comment or doctype, the CST validator MUST
report J28006 DocMalformedHtml at the `<`, in javac's lint category
`-Xdoclint`, off by default, because javac 25 reports
`compiler.err.dc.malformed.html` there under `-Xdoclint`.

## REQ-5335

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When an entity in a documentation comment javac reads has a name but no
`;` after it, the CST validator MUST report J28007 DocMissingSemicolon
at the name's last character, in javac's lint category `-Xdoclint`, off
by default, because javac 25 reports `compiler.err.dc.missing.semicolon`
there under `-Xdoclint`.

## REQ-5336

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When an `@see`, `{@index}`, `{@systemProperty}` or `{@snippet}` tag of a
documentation comment javac reads has no content where the tag needs it,
the CST validator MUST report J28008 DocNoContent at the tag's last
character, in javac's lint category `-Xdoclint`, off by default, because
javac 25 reports `compiler.err.dc.no.content` there under `-Xdoclint`.

## REQ-5337

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When an `@` that starts a block tag, or a `{@` that starts an inline
tag, in a documentation comment javac reads has no tag name after it,
the CST validator MUST report J28009 DocNoTagName at the character after
the `@`, in javac's lint category `-Xdoclint`, off by default, because
javac 25 reports `compiler.err.dc.no.tag.name` there under `-Xdoclint`.

## REQ-5338

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When an `@spec` tag of a documentation comment javac reads has a URL and
no title, the CST validator MUST report J28010 DocNoTitle at the tag's
last character, in javac's lint category `-Xdoclint`, off by default,
because javac 25 reports `compiler.err.dc.no.title` there under
`-Xdoclint`.

## REQ-5339

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When an `@spec` tag of a documentation comment javac reads has no URL,
the CST validator MUST report J28011 DocNoUrl at the tag's last
character, in javac's lint category `-Xdoclint`, off by default, because
javac 25 reports `compiler.err.dc.no.url` there under `-Xdoclint`.

## REQ-5340

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a parameter type of a reference in a documentation comment javac
reads carries an annotation, the CST validator MUST report J28012
DocRefAnnotationsNotAllowed at the annotation, in javac's lint category
`-Xdoclint`, off by default, because javac 25 reports
`compiler.err.dc.ref.annotations.not.allowed` there under `-Xdoclint`.

## REQ-5341

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When the first `)` after a reference's `(` in a documentation comment
javac reads isn't the reference's last character, the CST validator MUST
report J28013 DocRefBadParens at that `)`, in javac's lint category
`-Xdoclint`, off by default, because javac 25 reports
`compiler.err.dc.ref.bad.parens` there under `-Xdoclint`.

## REQ-5342

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When the Java grammar can't read a reference's module, type, member or
parameter types in a documentation comment javac reads, the CST
validator MUST report J28014 DocRefSyntaxError where the grammar fails,
in javac's lint category `-Xdoclint`, off by default, because javac 25
reports `compiler.err.dc.ref.syntax.error` there under `-Xdoclint`.

## REQ-5343

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a reference in a documentation comment javac reads has text after
its type or member name, or names a member where its tag takes a type
only, the CST validator MUST report J28015 DocRefUnexpectedInput at that
text, in javac's lint category `-Xdoclint`, off by default, because
javac 25 reports `compiler.err.dc.ref.unexpected.input` there under
`-Xdoclint`.

## REQ-5344

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a tag of a documentation comment javac reads holds content the tag
takes none of, such as `{@docRoot a}` or `@see 123`, the CST validator
MUST report J28016 DocUnexpectedContent at that content or at the tag's
last character, in javac's lint category `-Xdoclint`, off by default,
because javac 25 reports `compiler.err.dc.unexpected.content` there
under `-Xdoclint`.

## REQ-5345

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a documentation comment javac reads ends inside an inline tag, the
CST validator MUST report J28017 DocUnterminatedInlineTag at the
comment's last character that isn't white space, in javac's lint
category `-Xdoclint`, off by default, because javac 25 reports
`compiler.err.dc.unterminated.inline.tag` there under `-Xdoclint`.

## REQ-5346

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural

When a reference in a documentation comment javac reads opens more `(`
and `<` than it closes, the CST validator MUST report J28018
DocUnterminatedSignature at the reference's last character, in javac's
lint category `-Xdoclint`, off by default, because javac 25 reports
`compiler.err.dc.unterminated.signature` there under `-Xdoclint`.

## REQ-5347

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/doc_comment.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/doc_comment_scopes.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocCompactSourceFile_members_and_references.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocMissingComment.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocMissingComment_anonymous_enum_record_overload.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocMissingComment_anonymous_field_overload.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocMissingComment_enum_constant_overload.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocMissingComment_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocMissingComment_overload_same_arity.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocMissingComment_override_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocMissingComment_unknown_supertype_negative.java]

When a declaration javac's `-Xdoclint` reads has no documentation
comment, and it is no method that overrides one, no anonymous or
implicit class and no record component or record field, the semantic
check MUST report the warning J28019 DocMissingComment at its name, or
at the keyword of a type, a module or a package, in javac's lint
category `-Xdoclint`, off by default, because javac 25 reports
`compiler.warn.dc.missing.comment` there under `-Xdoclint`.

## REQ-5348

- class: functional
- status: approved
- revised: 2026-11-25
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/doc_comment.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/doc_comment_params.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/doc_comment_scopes.rs]

When a class javac's `-Xdoclint` reads declares no constructor, and it
is no enum, record, interface or implicit class, the semantic check MUST
report the warning J28020 DocDefaultConstructor at its keyword, or at
the `{` of an anonymous class, in javac's lint category `-Xdoclint`, off
by default, because javac 25 reports
`compiler.warn.dc.default.constructor` there under `-Xdoclint`.

## REQ-5349

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/doc_comment.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/doc_comment_scopes.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocCompactSourceFile_members_and_references.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocEmptyMainDescription.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocEmptyMainDescription_overload_same_arity.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocEmptyMainDescription_override_negative.java]

When a documentation comment javac's `-Xdoclint` reads has block tags,
none of them `@deprecated`, and nothing before the first, and it
documents no method that overrides one, the semantic check MUST report
the warning J28021 DocEmptyMainDescription at the first tag's `@`, in
javac's lint category `-Xdoclint`, off by default, because javac 25
reports `compiler.warn.dc.empty.main.description` there under
`-Xdoclint`.

## REQ-5350

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/doc_comment.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/doc_comment_params.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/doc_comment_scopes.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocMissingParam.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocMissingParam_canonical_signature_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocMissingParam_overload_same_arity.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocMissingParam_override_negative.java]

When the documentation comment of a method, constructor, class,
interface or record that javac's `-Xdoclint` reads has content and no
`{@inheritDoc}`, and no `@param` documents one of the declaration's type
parameters, parameters or record components, the semantic check MUST
report the warning J28022 DocMissingParam once for each at the
declaration's name or keyword, unless the declaration is a method that
overrides one or a record's canonical constructor, in javac's lint
category `-Xdoclint`, off by default, because javac 25 reports
`compiler.warn.dc.missing.param` there under `-Xdoclint`.

## REQ-6834

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: REQ-7200
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/doc_comment.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references.rs,
  tests/crates/vlie-parser-tests/tests/it/documentation_comments.rs,
  tests/crates/vlie-testsuite/tests/diagnostics.rs]

Under `-Xdoclint`, a Markdown documentation comment, a run of `///`
lines on consecutive lines, MUST be read as the comment of the
declaration it precedes, with its shared indentation dropped, `&` and
`<` read as text, a `\` escaping the character after it, and code spans
and code blocks read as text, for every theme 28 code to check as it
checks a `/** */` comment, because javac 25's `JavaTokenizer` joins
consecutive `///` lines into one `JAVADOC_LINE` comment and its
`DocCommentParser` reads that comment's `MARKDOWN` text with its
`Markdown` block scanner before `DocLint` checks it.

## REQ-9650

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/references.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references_links.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references_tags.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references_values.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocCompactSourceFile_members_and_references.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_import.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_markdown.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_markdown_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_off_by_default_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_supertype.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_type_variable.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_anonymous.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_anonymous_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_module.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_module_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_module_scope.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_module_scope_release_25.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_array.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_array_release_25.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_markdown_definitions.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_all_but_reference_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/UnresolvedDocReference_narrower_access_negative.java]

When a `{@link}`, `{@linkplain}`, `@see`, `{@inheritDoc}`,
`@serialField`, `@throws`, `@provides`, `@uses`, `{@value}` reference or
Markdown reference link of a documentation comment javac reads names
nothing from the documented declaration's scope, the semantic check MUST
report J28023 UnresolvedDocReference, staying silent where a failed
import, an unresolved supertype or an incomplete classpath could hide
the target, in javac's lint category `-Xdoclint`, off by default,
because javac's doclint reports it in its `reference` group. An array
type and a type after `module/` MUST be read as the javac version of the
compilation reads them.

## REQ-9651

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/references.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references_tags.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocParamNamesNoParameter.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocParamNamesNoParameter_negative.java]

When an `@param` of a method, constructor or record, or an `@param <T>`
of a class or interface, names no parameter, type parameter or record
component of it, the semantic check MUST report J28024
DocParamNamesNoParameter at the name, in javac's lint category
`-Xdoclint`, off by default, because javac 25's doclint reports it in
its `reference` group.

## REQ-9652

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/main.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references_tags.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/ThrowsTagForUndeclaredException.java,
  tests/diagnostics/java/28-documentation-comment-syntax/ThrowsTagForUndeclaredException_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/ThrowsTagForUndeclaredException_type_variable.java,
  tests/diagnostics/java/28-documentation-comment-syntax/ThrowsTagForUndeclaredException_type_variable_bounds.java,
  tests/diagnostics/java/28-documentation-comment-syntax/ThrowsTagForUndeclaredException_type_variable_negative.java]

When an `@throws` of a method or constructor names a checked exception
that is assignable to no type of its `throws` clause, the semantic check
MUST report J28025 ThrowsTagForUndeclaredException at the reference, in
javac's lint category `-Xdoclint`, off by default, because javac 25's
doclint reports it in its `reference` group.

## REQ-9653

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/references.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references_links.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references_values.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocValueTagInvalid.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocValueTagInvalid_anonymous_member.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocValueTagInvalid_nested_in_anonymous_shadowing.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocValueTagInvalid_negative.java]

When a `{@value}` names no constant field, stands without a reference on
a declaration that is no constant field, or has a format without exactly
one `%`, the semantic check MUST report J28026 DocValueTagInvalid, in
javac's lint category `-Xdoclint`, off by default, because javac 25's
doclint reports it in its `reference` group.

## REQ-9654

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/references.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references_tags.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocParamInvalid.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocParamInvalid_negative.java]

When an `@param` stands on a declaration that takes none, or a class or
interface comment's `@param` names a value that is no parameter, the
semantic check MUST report J28027 DocParamInvalid, in javac's lint
category `-Xdoclint`, off by default, because javac 25's doclint reports
it in its `reference` group.

## REQ-9655

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/references.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references_tags.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocReturnInvalid.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocReturnInvalid_annotated_void.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocReturnInvalid_negative.java]

When `@return` or `{@return}` documents anything but a method that
returns a value, the semantic check MUST report J28028 DocReturnInvalid,
in javac's lint category `-Xdoclint`, off by default, because javac 25's
doclint reports it in its `reference` group.

## REQ-9656

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/main.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references_tags.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocThrowsInvalid.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocThrowsInvalid_negative.java]

When `@throws` names a type that is no `Throwable`, or stands on a
declaration that is no method or constructor, the semantic check MUST
report J28029 DocThrowsInvalid, in javac's lint category `-Xdoclint`,
off by default, because javac 25's doclint reports it in its `reference`
group.

## REQ-9657

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/references.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocProvidesInvalid.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocProvidesInvalid_negative.java]

When `@provides` stands outside a module's comment, the semantic check
MUST report J28030 DocProvidesInvalid, in javac's lint category
`-Xdoclint`, off by default, because javac 25's doclint reports it in
its `reference` group.

## REQ-9658

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/references.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocProvidesInvalid.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocProvidesInvalid_negative.java]

When `@uses` stands outside a module's comment, the semantic check MUST
report J28031 DocUsesInvalid, in javac's lint category `-Xdoclint`, off
by default, because javac 25's doclint reports it in its `reference`
group.

## REQ-9659

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/references.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocProvidesInvalid.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocServiceNotFound_primitive_service.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocProvidesInvalid_negative.java]

When the service type of `@provides` or `@uses` names nothing, the
semantic check MUST report J28032 DocServiceNotFound, in javac's lint
category `-Xdoclint`, off by default, because javac 25's doclint reports
it in its `reference` group.

## REQ-9660

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-documentation-java-tests/tests/it/references.rs,
  tests/crates/vlie-analysis-documentation-java-tests/tests/it/references_links.rs,
  tests/diagnostics/java/28-documentation-comment-syntax/DocRefInMissingModule.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocRefInMissingModule_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocRefInMissingModule_suppressed.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocRefInMissingModule_suppressed_negative.java,
  tests/diagnostics/java/28-documentation-comment-syntax/DocRefInMissingModule_nowarn_negative.java]

When the module written in a documentation reference doesn't exist, the
semantic check MUST report the warning J28033 DocRefInMissingModule in
place of J28023, in javac's lint category `-Xdoclint`, off by default,
because javac 25's doclint reports it in its `reference` group. The
check MUST NOT report it, or another doclint warning, on a declaration
that is, or is enclosed by, one annotated `@SuppressWarnings` with
`doclint` or with a `doclint:` list naming the warning's group, as javac
25's `Env.getSuppressedGroups` reads them.
