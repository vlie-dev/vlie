---
id: SPC-1828
artifact: spec
status: live
revised: 2026-12-29
states:
  [
    REQ-1292,
    REQ-1293,
    REQ-5329,
    REQ-5330,
    REQ-5331,
    REQ-5332,
    REQ-5333,
    REQ-5334,
    REQ-5335,
    REQ-5336,
    REQ-5337,
    REQ-5338,
    REQ-5339,
    REQ-5340,
    REQ-5341,
    REQ-5342,
    REQ-5343,
    REQ-5344,
    REQ-5345,
    REQ-5346,
    REQ-5347,
    REQ-5348,
    REQ-5349,
    REQ-5350,
    REQ-6834,
  ]
---

# Java documentation comment syntax diagnostics (theme 28)

## Status

- **Implemented codes:** 22 (`J28001`–`J28022`) — 18 `Error` codes
  (`J28001`–`J28018`, `-Xdoclint` `syntax` group) and 4 `Warning` codes
  (`J28019`–`J28022`, `-Xdoclint` `missing` group). All 22 carry lint
  category `-Xdoclint` and are off by default.
- **Reserved codes:** 0.
- **Emitting crates:**
- `vlie-parser` (`DocCommentSyntax` in
  `crates/vlie-parser/src/analysis/java/doc_comment.rs`, backed by
  `crates/vlie-parser/src/doc_comment/scan.rs` for `J28001`, `J28004`,
  `J28007`, `J28017`, and `J28018`;
  `crates/vlie-parser/src/doc_comment/scan_tags.rs` for `J28002`,
  `J28003`, `J28008`–`J28011`, `J28016`, and `J28017`;
  `crates/vlie-parser/src/doc_comment/scan_html.rs` for `J28005` and
  `J28006`; and `crates/vlie-parser/src/doc_comment/reference.rs` for
  `J28012`–`J28015`).
- `vlie-analysis` (`MissingDocumentationCheck` in
  `crates/vlie-analysis/src/semantic/java/doc_comment.rs` for
  `J28019`–`J28022`).

## Scope

Theme `28` holds the Java diagnostics (`J28001`–`J28022`) that mirror
javac 25's checks on documentation comments under `-Xdoclint`: the
syntax of a documentation comment's tags, HTML, entities, and references
(`syntax` group), and the missing documentation javac's `missing` group
asks for. Advisory rules about documentation comment content that javac
does not enforce belong to theme `82`. The whole-catalog contract is
defined in `SPC-1000`.

## Boundary

- **Activation and lint category:** Every code carries the javac lint
  category `-Xdoclint`, so every code is off by default. A code is
  enabled when the compilation's `-Xdoclint` options enable its doclint
  group (`syntax` for `J28001`–`J28018`, `missing` for
  `J28019`–`J28022`) for declarations of every access level, or when
  configuration names the code directly (REQ-1293). Plain `-Xdoclint` in
  javac 25 checks declarations of every access level (equivalent to
  `-Xdoclint:all/private`), so no code filters by access, and a group
  enabled only for selected access levels stays off.
- **Warning suppression:** `-nowarn` suppresses the four warnings in the
  `missing` group (`J28019`–`J28022`), which javac reports as ordinary
  warnings (REQ-1292).
- **Severity and configurability:** `J28001`–`J28018` are `Error`-level
  diagnostics and `J28019`–`J28022` are `Warning`-level diagnostics.
  Because javac reports none of them unless `-Xdoclint` is passed, all
  22 codes are configurable, including the errors (SPC-1000).
- **Checked declarations:** javac reads the documentation comment on
  each declaration checked by `-Xdoclint`: types, type members, enum
  constants, modules, packages, members of anonymous classes created in
  field initializers, and members of enum constant bodies. Declarations
  inside methods, constructors, initializers, or lambdas (such as local
  classes) are skipped, and comments that document no declaration
  (`J32005`) are never read.
- **Override exemption:** For `J28019`, `J28021`, and `J28022`, a
  non-static, non-private method is exempt when it overrides a supertype
  method under JLS §8.4.8.1, resolved through
  `vlie_infer::overridden_methods` by comparing erased parameter types
  as members of the declaring class (including generic substitutions,
  class-file supertypes, anonymous classes, enum constant bodies, and
  named member types nested inside anonymous or enum constant bodies).
  When `java.lang.Object`, a supertype, or a method's signature cannot
  be resolved, the method is treated as overriding so no false positive
  is reported.
- **Attachment and Markdown comments (JEP 467):** A declaration attaches
  to the last documentation comment before its first token. A Markdown
  documentation comment counts as one: a contiguous run of `///` lines,
  each on the immediately following line with only spaces, tabs, or form
  feeds before `///` (matching javac's `JavaTokenizer`). A blank line
  starts a separate comment, and only the final run attaches (REQ-6834).
  The syntax and missing-documentation visitors record each comment
  start in a per-file set, so a comment shared by field declarators is
  read once.
- **Markdown comment parsing:** A Markdown comment's text consists of
  its lines stripped of `///` and of the common leading indentation
  shared by all non-blank lines
  (`JavaTokenizer.getJavadocLineCommentIndent`), joined with line
  breaks. The reader rejects empty, reordered, repeated, or
  nonconsecutive token runs before computing relative offsets. An empty
  attached Markdown run also has no first token.
  `vlie_parser::doc_comment::parse_markdown` parses valid runs into an
  owned `DocComment` tree (`main_description`, `block_tags`, and
  `problems`) with all ranges relative to the first `///` token's start,
  matching javac's `DocCommentParser` in `MARKDOWN` mode: `&` and `<`
  are literal text (no entities or HTML are parsed); `\` is literal text
  with the following character escaped and the next read as text; and
  literal code constructs are recorded as `DocNode::MarkdownCode` nodes
  (`Span`, `FencedBlock`, or `IndentedBlock`) so tags inside them stay
  literal. A code span runs from a run of backticks to a matching run of
  the same length in the same block (an unclosed span is read as text
  from its second character); a fenced code block runs to a closing
  fence at least as long or to the end of its container; an indented
  code block is a line indented four spaces past its container that does
  not continue a paragraph. Block structure (list items, block quotes,
  and line kinds) is read line by line from each line's start, matching
  `DocCommentParser.Markdown` without modeling lists as a whole. All
  theme `28` codes then analyze the parsed comment the same way as a
  `/** */` comment (REQ-6834).
- **Traditional comment parsing and doc-comment tree:** For a `/** */`
  comment token, `vlie_parser::doc_comment::parse` strips `/**`, `*/`,
  and each line's leading whitespace and `*` characters, translates
  `\uXXXX` escapes, and returns an owned, `Arc`-free `DocComment`
  holding `problems`, `main_description` (`Vec<DocNode>`), and
  `block_tags` (`Vec<BlockTag>`), along with `has_main_description`,
  `inherits_doc`, and `doc_tags` accessors over the tree. Tree nodes
  represent text runs, HTML character entities, HTML start tags (name,
  attributes with quoting kind, raw value, value range, and parsed
  `value_nodes` children, plus self-closing flag), HTML end tags, HTML
  comments, HTML doctypes and CDATA sections, inline tags (name,
  `closed` delimiter flag, braces/recovered range, optional reference,
  optional `{@snippet}` attributes and inline body with its
  `body_range`, and content), block tags (name, name range, content
  range, structured payloads for `@param`, optional references,
  `@serialField`, and `@spec`, and rich-text content), and Markdown code
  spans and code blocks. References such as `List#add(int, Object)` are
  parsed using the Java type grammar into `DocReference` values carrying
  the split module, type, member, fragment, and parameter-type parts
  (`DocParamType` with independent `type_range`, optional `name_range`,
  and full `range`), all relative to the comment's first token start.
  Reference tokens advance their character offsets as they are read;
  type-parser byte positions resolve through an index of character
  starts, avoiding repeated prefix scans. Problems are reported only in
  constructs retained in javac's doc-comment tree: a discarded construct
  (such as a rejected block or inline tag) becomes an erroneous node
  (`DocNode::Erroneous` or `BlockTagKind::Erroneous`) with its range and
  no children; an unterminated rich inline tag (`{@return`, `{@summary`,
  `{@link`, `{@linkplain`, `{@index`) is recovered as an `InlineTag`
  with `closed == false`, where `{@index` keeps its search-term
  `DocNode::Text` node before the `DocNode::Erroneous` node (matching
  javac's `newIndexTree`) and the other four hold a single
  `DocNode::Erroneous` content child; and problems inside discarded
  constructs or HTML attribute values are not reported (while HTML
  attribute `value_nodes` still retain their parsed entities and inline
  tags).
- **Standard tag table:** `vlie_parser::doc_comment::STANDARD_TAGS` and
  `lookup_tag` expose a static table of all 27 standard javac 25 block
  and inline tags (`TagSpec`), recording each tag's form (`Block`,
  `Inline`, or `Both`), content requirement (`TagContent::None`,
  `TagContent::Optional`, or `TagContent::Required`), whether it may
  repeat in one comment, and the `DeclarationKinds` it applies to.
- **Span width:** Each syntax diagnostic (`J28001`–`J28018`) spans a
  single character at the exact position where javac reports it.
- **Out-of-scope key:** javac 25 never reports `dc.unterminated.string`,
  so it has no Vlie code.

## Behaviour

### Kind

Compiler rule. Every diagnostic in this theme mirrors an error or
warning reported by javac 25 under `-Xdoclint` (SPC-1000).

### Summary

| Code     | Name                          | Level   | Group     | Stage              | javac counterpart                |
| -------- | ----------------------------- | ------- | --------- | ------------------ | -------------------------------- |
| `J28001` | `DocBadEntity`                | Error   | `syntax`  | CST validator      | `dc.bad.entity`                  |
| `J28002` | `DocBadInlineTag`             | Error   | `syntax`  | CST validator      | `dc.bad.inline.tag`              |
| `J28003` | `DocGtExpected`               | Error   | `syntax`  | CST validator      | `dc.gt.expected`                 |
| `J28004` | `DocIdentifierExpected`       | Error   | `syntax`  | CST validator      | `dc.identifier.expected`         |
| `J28005` | `DocInvalidHtml`              | Error   | `syntax`  | CST validator      | `dc.invalid.html`                |
| `J28006` | `DocMalformedHtml`            | Error   | `syntax`  | CST validator      | `dc.malformed.html`              |
| `J28007` | `DocMissingSemicolon`         | Error   | `syntax`  | CST validator      | `dc.missing.semicolon`           |
| `J28008` | `DocNoContent`                | Error   | `syntax`  | CST validator      | `dc.no.content`                  |
| `J28009` | `DocNoTagName`                | Error   | `syntax`  | CST validator      | `dc.no.tag.name`                 |
| `J28010` | `DocNoTitle`                  | Error   | `syntax`  | CST validator      | `dc.no.title`                    |
| `J28011` | `DocNoUrl`                    | Error   | `syntax`  | CST validator      | `dc.no.url`                      |
| `J28012` | `DocRefAnnotationsNotAllowed` | Error   | `syntax`  | CST validator      | `dc.ref.annotations.not.allowed` |
| `J28013` | `DocRefBadParens`             | Error   | `syntax`  | CST validator      | `dc.ref.bad.parens`              |
| `J28014` | `DocRefSyntaxError`           | Error   | `syntax`  | CST validator      | `dc.ref.syntax.error`            |
| `J28015` | `DocRefUnexpectedInput`       | Error   | `syntax`  | CST validator      | `dc.ref.unexpected.input`        |
| `J28016` | `DocUnexpectedContent`        | Error   | `syntax`  | CST validator      | `dc.unexpected.content`          |
| `J28017` | `DocUnterminatedInlineTag`    | Error   | `syntax`  | CST validator      | `dc.unterminated.inline.tag`     |
| `J28018` | `DocUnterminatedSignature`    | Error   | `syntax`  | CST validator      | `dc.unterminated.signature`      |
| `J28019` | `DocMissingComment`           | Warning | `missing` | Semantic validator | `dc.missing.comment`             |
| `J28020` | `DocDefaultConstructor`       | Warning | `missing` | Semantic validator | `dc.default.constructor`         |
| `J28021` | `DocEmptyMainDescription`     | Warning | `missing` | Semantic validator | `dc.empty.main.description`      |
| `J28022` | `DocMissingParam`             | Warning | `missing` | Semantic validator | `dc.missing.param`               |

### J28001 DocBadEntity

An `&` followed by neither an entity name nor `#` with decimal digits or
`#x` with hex digits fires at the last character read (REQ-5329). Level:
Error. Stage: CST validator (`vlie-parser`). Lint: `-Xdoclint`. javac
ref: `compiler.err.dc.bad.entity`. Message:
`"This '&' starts no HTML entity. Write '&amp;' for an ampersand, or complete the entity, as in '&lt;'."`

### J28002 DocBadInlineTag

A block tag named for an inline-only tag, such as `@code` or
`@inheritDoc` at the start of a line, fires at the last character of its
name, and comment scanning stops there (REQ-5330). Level: Error. Stage:
CST validator (`vlie-parser`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.bad.inline.tag`. Message:
`"This tag is an inline tag, which can't start a block tag. Write it inside braces, as in '{@code text}'."`

### J28003 DocGtExpected

`@param <T` with no closing `>` after the type parameter name fires at
the character immediately after the name (REQ-5331). Level: Error.
Stage: CST validator (`vlie-parser`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.gt.expected`. Message:
`"A type parameter's '@param' name needs its closing '>'. Write '@param <T>'."`

### J28004 DocIdentifierExpected

`@param` or `@serialField` whose name does not start with a Java
identifier character fires at the tag's last character (REQ-5332).
Level: Error. Stage: CST validator (`vlie-parser`). Lint: `-Xdoclint`.
javac ref: `compiler.err.dc.identifier.expected`. Message:
`"This tag needs a name here. Write the name of the parameter or the field it documents."`

### J28005 DocInvalidHtml

`<!` that starts neither an HTML comment, a doctype, nor `<![CDATA[`, or
a CDATA section that the comment never closes, fires at the last
character read (REQ-5333). Level: Error. Stage: CST validator
(`vlie-parser`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.invalid.html`. Message:
`"This '<!' starts no HTML comment, doctype or closed CDATA section. Complete it, or write '&lt;' for a literal '<'."`

### J28006 DocMalformedHtml

A `<` that starts no complete start tag, end tag, comment, or doctype
fires at the `<`, and the characters after it are scanned again as text
(REQ-5334). Level: Error. Stage: CST validator (`vlie-parser`). Lint:
`-Xdoclint`. javac ref: `compiler.err.dc.malformed.html`. Message:
`"This '<' starts no well-formed HTML tag. Complete the tag, or write '&lt;' for a literal '<'."`

### J28007 DocMissingSemicolon

An HTML entity whose name is not followed by `;` fires at the last
character of its name (REQ-5335). Level: Error. Stage: CST validator
(`vlie-parser`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.missing.semicolon`. Message:
`"This HTML entity has no closing ';'. Add it, as in '&lt;'."`

### J28008 DocNoContent

`@see` with nothing after it, `{@index}` or `{@systemProperty}` with no
content, or a `{@snippet}` terminated by the end of the comment fires at
the tag's last character (REQ-5336). Level: Error. Stage: CST validator
(`vlie-parser`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.no.content`. Message:
`"This tag needs content here. Add it, or remove the tag."`

### J28009 DocNoTagName

An `@` starting a block tag, or `{@` starting an inline tag, with no tag
name after it fires at the character after the `@` (REQ-5337). Level:
Error. Stage: CST validator (`vlie-parser`). Lint: `-Xdoclint`. javac
ref: `compiler.err.dc.no.tag.name`. Message:
`"This '@' starts a tag but no tag name follows. Add the name, or write '&#64;' for a literal '@'."`

### J28010 DocNoTitle

`@spec` with a URL and no title fires at the tag's last character
(REQ-5338). Level: Error. Stage: CST validator (`vlie-parser`). Lint:
`-Xdoclint`. javac ref: `compiler.err.dc.no.title`. Message:
`"This '@spec' tag gives a URL but no title. Add the title after the URL."`

### J28011 DocNoUrl

`@spec` with no URL fires at the tag's last character (REQ-5339). Level:
Error. Stage: CST validator (`vlie-parser`). Lint: `-Xdoclint`. javac
ref: `compiler.err.dc.no.url`. Message:
`"This '@spec' tag gives no URL. Add the URL and a title."`

### J28012 DocRefAnnotationsNotAllowed

A reference whose parameter types carry an annotation fires at the
annotation (REQ-5340). Level: Error. Stage: CST validator
(`vlie-parser`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.ref.annotations.not.allowed`. Message:
`"A reference's parameter types can't carry annotations. Remove the annotation."`

### J28013 DocRefBadParens

A reference whose first `)` after `(` is not its last character fires at
that `)` (REQ-5341). Level: Error. Stage: CST validator (`vlie-parser`).
Lint: `-Xdoclint`. javac ref: `compiler.err.dc.ref.bad.parens`. Message:
`"Text follows this reference's parameter list. End the reference at its ')'."`

### J28014 DocRefSyntaxError

A reference whose module, type, member, or parameter types cannot be
parsed by the Java grammar fires where parsing fails, or at the start of
an empty reference (REQ-5342). Level: Error. Stage: CST validator
(`vlie-parser`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.ref.syntax.error`. Message:
`"This reference is malformed. Write it as 'package.Class#member(Type, ...)'."`

### J28015 DocRefUnexpectedInput

A reference with trailing text after its type or member name, or with a
member where the tag accepts a type only (such as `@throws E#m`), fires
at that unexpected text (REQ-5343). Level: Error. Stage: CST validator
(`vlie-parser`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.ref.unexpected.input`. Message:
`"This reference holds text that belongs to no reference here. Remove it, or write the reference as 'package.Class#member(Type, ...)'."`

### J28016 DocUnexpectedContent

A tag holding content it does not accept — such as `{@docRoot a}`,
`{@inheritDoc}` with text after its reference, or `@see` followed by
text that starts no string, HTML, or reference — fires at that content
or at the tag's last character (REQ-5344). Level: Error. Stage: CST
validator (`vlie-parser`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.unexpected.content`. Message:
`"This tag takes no such content here. Remove the text, or fix the tag."`

### J28017 DocUnterminatedInlineTag

An inline tag left open when the comment ends fires at the comment's
last non-whitespace character (REQ-5345). Level: Error. Stage: CST
validator (`vlie-parser`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.unterminated.inline.tag`. Message:
`"This inline tag has no closing '}'. Close it."`

### J28018 DocUnterminatedSignature

A reference with more `(` and `<` than `)` and `>` fires at its last
character (REQ-5346). Level: Error. Stage: CST validator
(`vlie-parser`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.unterminated.signature`. Message:
`"This reference's '(' or '<' is never closed. Close it."`

### J28019 DocMissingComment

A checked declaration with no documentation comment fires at its name,
or at the declaration keyword for a type, module, or package (REQ-5347).
Overriding methods, anonymous classes, compact source file implicit
classes, record components, and record fields are exempt; a package
requires a comment only in `package-info.java`. Level: Warning. Stage:
semantic validator (`vlie-analysis`). Lint: `-Xdoclint`. javac ref:
`compiler.warn.dc.missing.comment`. Message:
`"This declaration has no documentation comment. Add one."`

### J28020 DocDefaultConstructor

A class declaring no explicit constructor (excluding enums, records,
interfaces, and implicit classes) fires at its `class` keyword, and an
anonymous class created in a field initializer fires at its `{`
(REQ-5348). Level: Warning. Stage: semantic validator (`vlie-analysis`).
Lint: `-Xdoclint`. javac ref: `compiler.warn.dc.default.constructor`.
Message:
`"This class's default constructor has no documentation comment. Declare the constructor and document it."`

### J28021 DocEmptyMainDescription

A documentation comment containing block tags with no main description
before the first tag fires at the first tag's `@` (REQ-5349). Comments
containing `@deprecated` and comments on overriding methods are exempt.
Level: Warning. Stage: semantic validator (`vlie-analysis`). Lint:
`-Xdoclint`. javac ref: `compiler.warn.dc.empty.main.description`.
Message:
`"This documentation comment has tags but no main description. Describe the declaration before the first tag."`

### J28022 DocMissingParam

A documented method, constructor, class, interface, or record with a
type parameter or value parameter lacking a matching `@param` tag fires
once per undocumented parameter at the declaration's name or keyword
(REQ-5350). Record components count as parameters. Comments containing
`{@inheritDoc}`, comments on overriding methods, record canonical
constructors, and completely empty comments are exempt. Level: Warning.
Stage: semantic validator (`vlie-analysis`). Lint: `-Xdoclint`. javac
ref: `compiler.warn.dc.missing.param`. Message:
`"No '@param' documents '{0}'. Add one."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                               | What the fixture shows                                                                                                           |
| -------- | --------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------- |
| `J28001` | `ampersand-starts-no-entity`            | with `-Xdoclint`, `Fish & chips`, `&#;` and `&#x;`                                                                               |
| `J28001` | `named-and-numeric-entities`            | near miss: `&amp;`, `&#64;`, `&#x41;` and an `&` inside `{@code}` and `{@literal}`                                               |
| `J28001` | `off-by-default`                        | near miss: `Fish & chips` with no `-Xdoclint`                                                                                    |
| `J28001` | `ampersand-starts-no-entity`            | under the build's `-Xdoclint:all -Xdoclint:-missing`, on a public and a private field, with no missing comment reported          |
| `J28001` | `ampersand-starts-no-entity`            | near miss: `-Xdoclint:all/protected` and a private field's comment                                                               |
| `J28002` | `inline-tag-as-block-tag`               | `@code value` and `@inheritDoc` at the start of a line                                                                           |
| `J28003` | `type-parameter-name-unclosed`          | `@param <T the type`                                                                                                             |
| `J28004` | `param-name-missing`                    | `@param 123` and `@param <>`                                                                                                     |
| `J28005` | `unclosed-cdata`                        | `<![CDATA[ x` with no `]]>`                                                                                                      |
| `J28005` | `bang-starts-nothing`                   | `<!foo>`                                                                                                                         |
| `J28005` | `comment-doctype-and-cdata`             | near miss: an HTML comment and a closed CDATA section                                                                            |
| `J28006` | `unclosed-tag`                          | `<b bold` with no `>`                                                                                                            |
| `J28006` | `less-than-starts-no-tag`               | `a < b` in text                                                                                                                  |
| `J28006` | `well-formed-html`                      | near miss: `<b>`, `</b>`, `<i>` and a `<` inside `{@code}`                                                                       |
| `J28007` | `entity-without-semicolon`              | `&lt b` and `&#64 sign`                                                                                                          |
| `J28008` | `see-without-reference`                 | `@see` alone on its line                                                                                                         |
| `J28008` | `inline-tag-without-content`            | `{@index}` and `{@systemProperty}`                                                                                               |
| `J28008` | `see-with-reference-string-or-link`     | near miss: `@see Object`, `@see "The book"` and `@see <a href=...>`                                                              |
| `J28009` | `at-sign-without-name`                  | `@` alone on a line and `{@ x}`                                                                                                  |
| `J28010` | `spec-without-title`                    | `@spec https://example.com/spec` with no title                                                                                   |
| `J28011` | `spec-without-url`                      | `@spec` alone                                                                                                                    |
| `J28011` | `spec-with-url-and-title`               | near miss: `@spec` with a URL and a title                                                                                        |
| `J28012` | `annotated-parameter-type`              | `{@link Object#equals(@Deprecated Object)}`                                                                                      |
| `J28013` | `text-after-parameter-list`             | `@see #run((int))` and `@see #run(int)x`                                                                                         |
| `J28013` | `parameter-list-ends-reference`         | near miss: references that end at their `)`                                                                                      |
| `J28014` | `malformed-parameter-type`              | `@see #run(int [)`                                                                                                               |
| `J28014` | `well-formed-parameter-types`           | near miss: `List#add(int, Object)`, `#run(int...)` and a parameter with a name                                                   |
| `J28015` | `text-after-member-name`                | `@see String#isEmpty%`                                                                                                           |
| `J28015` | `member-in-type-only-reference`         | `@throws RuntimeException#run`                                                                                                   |
| `J28015` | `text-after-type`                       | `@see Checks<Object>>`                                                                                                           |
| `J28015` | `well-formed-references`                | near miss: a module-qualified type, a member reference and a type reference                                                      |
| `J28016` | `doc-root-with-content`                 | `{@docRoot a}`                                                                                                                   |
| `J28016` | `see-of-no-reference`                   | `@see 123`                                                                                                                       |
| `J28017` | `inline-tag-never-closed`               | `{@code value` the comment ends inside                                                                                           |
| `J28018` | `parameter-list-never-closed`           | `@see String#equals(`                                                                                                            |
| `J28018` | `type-arguments-never-closed`           | `@see java.util.Set<String`                                                                                                      |
| `J28019` | `declaration-without-comment`           | an interface, its field and method, an enum constant and a nested interface's method with no comment                             |
| `J28019` | `overload-same-arity`                   | same-name, same-arity overloads of a source superclass method, an `Object` method, and an enum constant body method              |
| `J28019` | `anonymous-overload-same-arity`         | same-name, same-arity overloads and true overrides in a field-initializer anonymous class and a member class nested inside it    |
| `J28019` | `anonymous-nested-enum-record-overload` | same-name, same-arity overloads and true overrides in an enum and a record with an implicit accessor nested in an anonymous body |
| `J28019` | `overriding-method`                     | near miss: true overrides of source, generic, and class-file supertype methods                                                   |
| `J28019` | `unknown-supertype-or-signature`        | unknown: an unresolved supertype and an unresolved supertype method parameter type leave the subclass method silent              |
| `J28019` | `overriding-or-unread-declaration`      | near miss: methods that override `run`, `compareTo` and `toString`, a local class, and a `///` comment                           |
| `J28019` | `off-by-default`                        | near miss: an undocumented class and field with no `-Xdoclint`                                                                   |
| `J28019` | `declaration-without-comment`           | near miss: an undocumented class and field under `-Xdoclint -nowarn`                                                             |
| `J28020` | `class-without-constructor`             | a top-level class and a nested class that declare no constructor                                                                 |
| `J28020` | `declared-constructor-or-no-class`      | near miss: an enum, a record and a class that declares a constructor                                                             |
| `J28021` | `tags-without-description`              | `/** @since 1 */` and a comment holding only `@param`                                                                            |
| `J28021` | `overload-same-arity`                   | a same-name, same-arity overload with a tag-only documentation comment                                                           |
| `J28021` | `overriding-method`                     | near miss: true overrides of source, generic, and class-file supertype methods with tag-only comments                            |
| `J28021` | `deprecated-tag-or-description`         | near miss: a comment holding only `@deprecated`, and one with a description                                                      |
| `J28022` | `undocumented-parameter`                | a generic interface, a method's parameter and type parameter, and a record's component with no `@param`                          |
| `J28022` | `overload-same-arity`                   | a same-name, same-arity overload with a documentation comment omitting `@param`                                                  |
| `J28022` | `overriding-method`                     | near miss: true overrides of source, generic, and class-file supertype methods with comments omitting `@param`                   |
| `J28022` | `documented-or-inherited-parameters`    | near miss: every parameter documented, a comment with `{@inheritDoc}` and a record's documented compact constructor              |
| `J28017` | `markdown-inline-tag-never-closed`      | `/// Doc {@code value`, and `{@link Object` on the second line of a two-line `///` comment                                       |
| `J28017` | `markdown-last-run-attaches`            | two `///` runs split by a blank line, only the last reported, and an unclosed code span read as text from its second character   |
| `J28017` | `markdown-code-is-literal`              | near miss: unclosed tags in a code span, an escaped brace, a fenced block, an indented block, a list item and a quote            |
| `J28001` | `markdown-plain-ampersand-and-angle`    | near miss: `&`, `&bogus;`, `<` and `<unknown>` in a `///` comment                                                                |
| `J28005` | `markdown-plain-ampersand-and-angle`    | near miss: the same                                                                                                              |
| `J28021` | `markdown-tags-without-description`     | `/// @since 1` and `/// @param x`                                                                                                |
| `J28022` | `markdown-undocumented-parameter`       | a two-line `///` comment documenting one of two parameters; near miss: one documenting both after a blank `///` line             |

## Failure paths

| Code                 | Recovery                                                                |
| -------------------- | ----------------------------------------------------------------------- |
| `J28001` to `J28018` | report and scan past the construct, matching javac's doc-comment parser |
| `J28019` to `J28022` | report and keep the declaration                                         |
