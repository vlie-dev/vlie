---
id: SPC-1828
artifact: spec
status: live
revised: 2027-01-02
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
    REQ-9650,
    REQ-9651,
    REQ-9652,
    REQ-9653,
    REQ-9654,
    REQ-9655,
    REQ-9656,
    REQ-9657,
    REQ-9658,
    REQ-9659,
    REQ-9660,
  ]
---

# Java documentation comment syntax diagnostics (theme 28)

## Status

- **Implemented codes:** 33 (`J28001`–`J28033`) — 18 `Error` codes of
  the `-Xdoclint` `syntax` group (`J28001`–`J28018`), 4 `Warning` codes
  of the `missing` group (`J28019`–`J28022`) and, in the `reference`
  group, 10 `Error` codes (`J28023`–`J28032`) and 1 `Warning`
  (`J28033`). All carry lint category `-Xdoclint` and are off by
  default.
- **Reserved codes:** 0.
- **Emitting crates:**
- `vlie-syntax-check-java` (`DocCommentSyntax` in
  `crates/syntax/vlie-syntax-check-java/src/doc_comment.rs`, backed by
  `crates/syntax/vlie-documentation-comment/src/scan.rs` for `J28001`,
  `J28004`, `J28007`, `J28017`, and `J28018`;
  `crates/syntax/vlie-documentation-comment/src/scan_tags.rs` for
  `J28002`, `J28003`, `J28008`–`J28011`, `J28016`, and `J28017`;
  `crates/syntax/vlie-documentation-comment/src/scan_html.rs` for
  `J28005` and `J28006`; and
  `crates/syntax/vlie-documentation-comment/src/reference.rs` for
  `J28012`–`J28015`).
- `vlie-analysis-documentation-java` (`MissingDocumentationCheck` in
  `crates/analysis/vlie-analysis-documentation-java/src/doc_comment.rs`
  for `J28019`–`J28022`, and `DocReferenceCheck` in
  `crates/analysis/vlie-analysis-documentation-java/src/doc_comment/references.rs`
  for `J28023`–`J28033`).

## Scope

Theme `28` holds the Java diagnostics (`J28001`–`J28033`) that mirror
javac 25's checks on documentation comments under `-Xdoclint`: the
syntax of a documentation comment's tags, HTML, entities, and references
(`syntax` group), the missing documentation javac's `missing` group asks
for, and the references and misplaced tags of its `reference` group. The
`reference` group warnings `dc.exists.param`, `dc.exists.return` and
`dc.unexpected.comment` have no Vlie code. Advisory rules about
documentation comment content that javac does not enforce belong to
theme `82`. The whole-catalog contract is defined in `SPC-1000`.

## Boundary

- **Activation and lint category:** Every code carries the javac lint
  category `-Xdoclint`, so every code is off by default. A code is
  enabled when the compilation's `-Xdoclint` options enable its doclint
  group (`syntax` for `J28001`–`J28018`, `missing` for
  `J28019`–`J28022`, `reference` for `J28023`–`J28033`) for declarations
  of every access level, or when configuration names the code directly
  (REQ-1293). Plain `-Xdoclint` in javac 25 checks declarations of every
  access level (equivalent to `-Xdoclint:all/private`), so no code
  filters by access, and a group enabled only for selected access levels
  stays off.
- **Warning suppression:** `-nowarn` suppresses the warnings
  (`J28019`–`J28022` and `J28033`), which javac reports as ordinary
  warnings (REQ-1292). `@SuppressWarnings("doclint")`, and
  `@SuppressWarnings("doclint:...")` with a list that names the group,
  suppress them on the annotated declaration and what it encloses; `all`
  does not, and no name suppresses an error.
- **Severity and configurability:** `J28001`–`J28018` and
  `J28023`–`J28032` are `Error`-level diagnostics, and `J28019`–`J28022`
  and `J28033` are `Warning`-level diagnostics. Because javac reports
  none of them unless `-Xdoclint` is passed, all codes are configurable,
  including the errors (SPC-1000).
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
  `vlie_inference_bodies::overridden_methods` by comparing erased
  parameter types as members of the declaring class (including generic
  substitutions, class-file supertypes, anonymous classes, enum constant
  bodies, and named member types nested inside anonymous or enum
  constant bodies). When `java.lang.Object`, a supertype, or a method's
  signature cannot be resolved, the method is treated as overriding so
  no false positive is reported.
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
  nonconsecutive token runs before computing relative offsets. An
  attached Markdown run stores its first token separately from its
  remaining lines. Every attached comment has a first token.
  `vlie_documentation_comment::parse_markdown` parses valid runs into an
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
  comment token, `vlie_documentation_comment::parse` strips `/**`, `*/`,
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
  and full `range`), all relative to the comment's first token start. A
  Markdown comment's `markdown_links` holds the references of its
  reference links. Reference tokens advance their character offsets as
  they are read; type-parser byte positions resolve through an index of
  character starts, avoiding repeated prefix scans. Problems are
  reported only in constructs retained in javac's doc-comment tree: a
  discarded construct (such as a rejected block or inline tag) becomes
  an erroneous node (`DocNode::Erroneous` or `BlockTagKind::Erroneous`)
  with its range and no children; an unterminated rich inline tag
  (`{@return`, `{@summary`, `{@link`, `{@linkplain`, `{@index`) is
  recovered as an `InlineTag` with `closed == false`, where `{@index`
  keeps its search-term `DocNode::Text` node before the
  `DocNode::Erroneous` node (matching javac's `newIndexTree`) and the
  other four hold a single `DocNode::Erroneous` content child; and
  problems inside discarded constructs or HTML attribute values are not
  reported (while HTML attribute `value_nodes` still retain their parsed
  entities and inline tags).
- **Standard tag table:** `vlie_documentation_comment::STANDARD_TAGS`
  and `lookup_tag` expose a static table of all 27 standard javac 25
  block and inline tags (`TagSpec`), recording each tag's form (`Block`,
  `Inline`, or `Both`), content requirement (`TagContent::None`,
  `TagContent::Optional`, or `TagContent::Required`), whether it may
  repeat in one comment, and the `DeclarationKinds` it applies to.
- **Reference resolution:** A reference of the `reference` group is read
  as javac's `JavacTrees` reads it, by
  `vlie_analysis::documentation::java`, from the documented
  declaration's scope with its imports and type parameters. The
  qualifier names a type, else a package, else a module, else, for one
  identifier alone, a member of the innermost class. Without a
  qualifier, a field is searched in that class, the classes around it
  and then its supertypes, and a method in that class, its supertypes
  and then the classes around it. A qualified reference leaves the
  classes around out. An interface searches no member of `Object`. A
  name equal to the innermost class's, or to the qualifier's, names a
  constructor, the default one included; an interface and an anonymous
  class have none.
- **Parameter lists:** A reference with no parameter list names the
  field of its name or the first method, unless the method's class is
  below the field's, and the last constructor. With one, parameter types
  match by erasure in any class searched, else as supertypes of the
  written types where the parameter is no type variable, and the
  overload declared last is the one named. A type variable matches
  itself and its erasure. A written type that doesn't resolve matches
  any parameter type; an array of one matches only arrays of `Object`.
- **Type arguments:** A written type with type arguments has as many of
  them as the class they follow declares parameters, on each part of a
  qualified name, and each is a wildcard or a type that resolves and
  isn't primitive. Otherwise the type doesn't resolve: as a qualifier it
  names nothing, and as a parameter type a wrong number of arguments
  matches any parameter type and an argument that doesn't resolve
  matches none.
- **Type variables:** A member of a type variable is searched in the
  class of each of its bounds, and a bound that is itself a type
  variable stands for that variable's bounds, read where it is declared.
  The constructors of its class are members of a variable with one
  bound; a variable with several has none. The variable erases to the
  first class of the chain. Bounds that run in a cycle name no class.
- **Static declarations:** A static member or a static type hides the
  type variables of the classes around it, and a static type those of a
  method around it too. Both hide the inner classes of a generic class
  around them, unless a qualifier names that class. A hidden name
  doesn't resolve, whatever class further out has it.
- **Unnamed package:** A qualifier without type arguments that nothing
  in scope has names the class of the unnamed package with that full
  name. A parameter type doesn't.
- **Fragments:** `Type##fragment` names the type, and `##fragment` alone
  the innermost class around the comment, or its package or module in a
  package or module comment. A primitive type has no fragment.
- **Module-qualified references:** After `module/`, only a fully
  qualified type or package name resolves, of a package that module
  declares or reads through an export. A module of the JDK counts as
  found whether or not the compilation requires it.
- **Classes in a body:** A local class, an anonymous class and the
  classes nested in either are searched as any other class is, with the
  members the compiler adds: the default constructor, the `values` and
  `valueOf` of an enum and the fields, accessors and canonical
  constructor of a record. Their names are in scope where the body
  declares them, as are the member types they inherit. The comment of a
  declaration in a body is read where the declaration stands, so its own
  type parameters, and for a class its own members, aren't in scope. A
  local variable and a parameter are no members.
- **Markdown links:** `[ref]`, `[ref][]` and `[text][ref]` are
  references where the comment defines no link for the label. A link
  definition is a line that opens a paragraph, or follows another
  definition, so a definition in a code block or in the middle of a
  paragraph is none.
- **Silence:** No reference is judged in a file with an import that
  doesn't resolve, and none is reported where an unresolved supertype or
  bound could hide its target. In a file whose classpath is incomplete,
  a name nothing in scope has and a module that isn't found are not
  reported; a member a resolved class lacks still is. A URL or string
  `@see` holds no reference.
- **Resolved targets:** `doc_reference_targets` holds, per file, what
  each reference of each documentation comment names, keyed by the
  pointer of the declaration the comment documents. The diagnostics,
  document links, hover and the reference index read this table.
- **Span width:** Each syntax diagnostic (`J28001`–`J28018`) spans a
  single character at the exact position where javac reports it.
- **Out-of-scope key:** javac 25 never reports `dc.unterminated.string`,
  so it has no Vlie code.

## Behaviour

### Kind

Compiler rule. Every diagnostic in this theme mirrors an error or
warning reported by javac 25 under `-Xdoclint` (SPC-1000).

### Summary

| Code     | Name                              | Level   | Group       | Stage              | javac counterpart                |
| -------- | --------------------------------- | ------- | ----------- | ------------------ | -------------------------------- |
| `J28001` | `DocBadEntity`                    | Error   | `syntax`    | CST validator      | `dc.bad.entity`                  |
| `J28002` | `DocBadInlineTag`                 | Error   | `syntax`    | CST validator      | `dc.bad.inline.tag`              |
| `J28003` | `DocGtExpected`                   | Error   | `syntax`    | CST validator      | `dc.gt.expected`                 |
| `J28004` | `DocIdentifierExpected`           | Error   | `syntax`    | CST validator      | `dc.identifier.expected`         |
| `J28005` | `DocInvalidHtml`                  | Error   | `syntax`    | CST validator      | `dc.invalid.html`                |
| `J28006` | `DocMalformedHtml`                | Error   | `syntax`    | CST validator      | `dc.malformed.html`              |
| `J28007` | `DocMissingSemicolon`             | Error   | `syntax`    | CST validator      | `dc.missing.semicolon`           |
| `J28008` | `DocNoContent`                    | Error   | `syntax`    | CST validator      | `dc.no.content`                  |
| `J28009` | `DocNoTagName`                    | Error   | `syntax`    | CST validator      | `dc.no.tag.name`                 |
| `J28010` | `DocNoTitle`                      | Error   | `syntax`    | CST validator      | `dc.no.title`                    |
| `J28011` | `DocNoUrl`                        | Error   | `syntax`    | CST validator      | `dc.no.url`                      |
| `J28012` | `DocRefAnnotationsNotAllowed`     | Error   | `syntax`    | CST validator      | `dc.ref.annotations.not.allowed` |
| `J28013` | `DocRefBadParens`                 | Error   | `syntax`    | CST validator      | `dc.ref.bad.parens`              |
| `J28014` | `DocRefSyntaxError`               | Error   | `syntax`    | CST validator      | `dc.ref.syntax.error`            |
| `J28015` | `DocRefUnexpectedInput`           | Error   | `syntax`    | CST validator      | `dc.ref.unexpected.input`        |
| `J28016` | `DocUnexpectedContent`            | Error   | `syntax`    | CST validator      | `dc.unexpected.content`          |
| `J28017` | `DocUnterminatedInlineTag`        | Error   | `syntax`    | CST validator      | `dc.unterminated.inline.tag`     |
| `J28018` | `DocUnterminatedSignature`        | Error   | `syntax`    | CST validator      | `dc.unterminated.signature`      |
| `J28019` | `DocMissingComment`               | Warning | `missing`   | Semantic validator | `dc.missing.comment`             |
| `J28020` | `DocDefaultConstructor`           | Warning | `missing`   | Semantic validator | `dc.default.constructor`         |
| `J28021` | `DocEmptyMainDescription`         | Warning | `missing`   | Semantic validator | `dc.empty.main.description`      |
| `J28022` | `DocMissingParam`                 | Warning | `missing`   | Semantic validator | `dc.missing.param`               |
| `J28023` | `UnresolvedDocReference`          | Error   | `reference` | Semantic validator | `dc.ref.not.found`               |
| `J28024` | `DocParamNamesNoParameter`        | Error   | `reference` | Semantic validator | `dc.param.name.not.found`        |
| `J28025` | `ThrowsTagForUndeclaredException` | Error   | `reference` | Semantic validator | `dc.exception.not.thrown`        |
| `J28026` | `DocValueTagInvalid`              | Error   | `reference` | Semantic validator | `dc.value.*`                     |
| `J28027` | `DocParamInvalid`                 | Error   | `reference` | Semantic validator | `dc.invalid.param`               |
| `J28028` | `DocReturnInvalid`                | Error   | `reference` | Semantic validator | `dc.invalid.return`              |
| `J28029` | `DocThrowsInvalid`                | Error   | `reference` | Semantic validator | `dc.invalid.throws`              |
| `J28030` | `DocProvidesInvalid`              | Error   | `reference` | Semantic validator | `dc.invalid.provides`            |
| `J28031` | `DocUsesInvalid`                  | Error   | `reference` | Semantic validator | `dc.invalid.uses`                |
| `J28032` | `DocServiceNotFound`              | Error   | `reference` | Semantic validator | `dc.service.not.found`           |
| `J28033` | `DocRefInMissingModule`           | Warning | `reference` | Semantic validator | `dc.ref.in.missing.module`       |

### J28001 DocBadEntity

An `&` followed by neither an entity name nor `#` with decimal digits or
`#x` with hex digits fires at the last character read (REQ-5329). Level:
Error. Stage: CST validator (`vlie-syntax-check-java`). Lint:
`-Xdoclint`. javac ref: `compiler.err.dc.bad.entity`. Message:
`"This '&' starts no HTML entity. Write '&amp;' for an ampersand, or complete the entity, as in '&lt;'."`

### J28002 DocBadInlineTag

A block tag named for an inline-only tag, such as `@code` or
`@inheritDoc` at the start of a line, fires at the last character of its
name, and comment scanning stops there (REQ-5330). Level: Error. Stage:
CST validator (`vlie-syntax-check-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.bad.inline.tag`. Message:
`"This tag is an inline tag, which can't start a block tag. Write it inside braces, as in '{@code text}'."`

### J28003 DocGtExpected

`@param <T` with no closing `>` after the type parameter name fires at
the character immediately after the name (REQ-5331). Level: Error.
Stage: CST validator (`vlie-syntax-check-java`). Lint: `-Xdoclint`.
javac ref: `compiler.err.dc.gt.expected`. Message:
`"A type parameter's '@param' name needs its closing '>'. Write '@param <T>'."`

### J28004 DocIdentifierExpected

`@param` or `@serialField` whose name does not start with a Java
identifier character fires at the tag's last character (REQ-5332).
Level: Error. Stage: CST validator (`vlie-syntax-check-java`). Lint:
`-Xdoclint`. javac ref: `compiler.err.dc.identifier.expected`. Message:
`"This tag needs a name here. Write the name of the parameter or the field it documents."`

### J28005 DocInvalidHtml

`<!` that starts neither an HTML comment, a doctype, nor `<![CDATA[`, or
a CDATA section that the comment never closes, fires at the last
character read (REQ-5333). Level: Error. Stage: CST validator
(`vlie-syntax-check-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.invalid.html`. Message:
`"This '<!' starts no HTML comment, doctype or closed CDATA section. Complete it, or write '&lt;' for a literal '<'."`

### J28006 DocMalformedHtml

A `<` that starts no complete start tag, end tag, comment, or doctype
fires at the `<`, and the characters after it are scanned again as text
(REQ-5334). Level: Error. Stage: CST validator
(`vlie-syntax-check-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.malformed.html`. Message:
`"This '<' starts no well-formed HTML tag. Complete the tag, or write '&lt;' for a literal '<'."`

### J28007 DocMissingSemicolon

An HTML entity whose name is not followed by `;` fires at the last
character of its name (REQ-5335). Level: Error. Stage: CST validator
(`vlie-syntax-check-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.missing.semicolon`. Message:
`"This HTML entity has no closing ';'. Add it, as in '&lt;'."`

### J28008 DocNoContent

`@see` with nothing after it, `{@index}` or `{@systemProperty}` with no
content, or a `{@snippet}` terminated by the end of the comment fires at
the tag's last character (REQ-5336). Level: Error. Stage: CST validator
(`vlie-syntax-check-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.no.content`. Message:
`"This tag needs content here. Add it, or remove the tag."`

### J28009 DocNoTagName

An `@` starting a block tag, or `{@` starting an inline tag, with no tag
name after it fires at the character after the `@` (REQ-5337). Level:
Error. Stage: CST validator (`vlie-syntax-check-java`). Lint:
`-Xdoclint`. javac ref: `compiler.err.dc.no.tag.name`. Message:
`"This '@' starts a tag but no tag name follows. Add the name, or write '&#64;' for a literal '@'."`

### J28010 DocNoTitle

`@spec` with a URL and no title fires at the tag's last character
(REQ-5338). Level: Error. Stage: CST validator
(`vlie-syntax-check-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.no.title`. Message:
`"This '@spec' tag gives a URL but no title. Add the title after the URL."`

### J28011 DocNoUrl

`@spec` with no URL fires at the tag's last character (REQ-5339). Level:
Error. Stage: CST validator (`vlie-syntax-check-java`). Lint:
`-Xdoclint`. javac ref: `compiler.err.dc.no.url`. Message:
`"This '@spec' tag gives no URL. Add the URL and a title."`

### J28012 DocRefAnnotationsNotAllowed

A reference fires where a type of it carries an annotation, be it the
type before `#`, a parameter type or a type argument of one (REQ-5340).
It fires once, at the last annotated part of the reference: at the
annotation, or at the start of the qualified name or the array that one
inside it annotates. Text that belongs to no reference comes before it,
and it comes before a syntax error in the type. An annotation after a
type that no array dimension follows is a syntax error (`J28014`).
Level: Error. Stage: CST validator (`vlie-syntax-check-java`). Lint:
`-Xdoclint`. javac ref: `compiler.err.dc.ref.annotations.not.allowed`.
Message:
`"A reference's parameter types can't carry annotations. Remove the annotation."`

### J28013 DocRefBadParens

A reference whose first `)` after `(` is not its last character fires at
that `)` (REQ-5341). Level: Error. Stage: CST validator
(`vlie-syntax-check-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.ref.bad.parens`. Message:
`"Text follows this reference's parameter list. End the reference at its ')'."`

### J28014 DocRefSyntaxError

A reference whose module, type, member, or parameter types cannot be
parsed by the Java grammar fires where parsing fails, or at the start of
an empty reference (REQ-5342). Level: Error. Stage: CST validator
(`vlie-syntax-check-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.ref.syntax.error`. Message:
`"This reference is malformed. Write it as 'package.Class#member(Type, ...)'."`

### J28015 DocRefUnexpectedInput

A reference with trailing text after its type or member name, or with a
member where the tag accepts a type only (such as `@throws E#m`), fires
at that unexpected text (REQ-5343). Level: Error. Stage: CST validator
(`vlie-syntax-check-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.ref.unexpected.input`. Message:
`"This reference holds text that belongs to no reference here. Remove it, or write the reference as 'package.Class#member(Type, ...)'."`

### J28016 DocUnexpectedContent

A tag holding content it does not accept — such as `{@docRoot a}`,
`{@inheritDoc}` with text after its reference, or `@see` followed by
text that starts no string, HTML, or reference — fires at that content
or at the tag's last character (REQ-5344). Level: Error. Stage: CST
validator (`vlie-syntax-check-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.unexpected.content`. Message:
`"This tag takes no such content here. Remove the text, or fix the tag."`

### J28017 DocUnterminatedInlineTag

An inline tag left open when the comment ends fires at the comment's
last non-whitespace character (REQ-5345). Level: Error. Stage: CST
validator (`vlie-syntax-check-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.unterminated.inline.tag`. Message:
`"This inline tag has no closing '}'. Close it."`

### J28018 DocUnterminatedSignature

A reference with more `(` and `<` than `)` and `>` fires at its last
character (REQ-5346). Level: Error. Stage: CST validator
(`vlie-syntax-check-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.unterminated.signature`. Message:
`"This reference's '(' or '<' is never closed. Close it."`

### J28019 DocMissingComment

A checked declaration with no documentation comment fires at its name,
or at the declaration keyword for a type, module, or package (REQ-5347).
Overriding methods, anonymous classes, compact source file implicit
classes, record components, and record fields are exempt; a package
requires a comment only in `package-info.java`. Level: Warning. Stage:
semantic validator (`vlie-analysis-documentation-java`). Lint:
`-Xdoclint`. javac ref: `compiler.warn.dc.missing.comment`. Message:
`"This declaration has no documentation comment. Add one."`

### J28020 DocDefaultConstructor

A class declaring no explicit constructor (excluding enums, records,
interfaces, and implicit classes) fires at its `class` keyword, and an
anonymous class created in a field initializer fires at its `{`
(REQ-5348). Level: Warning. Stage: semantic validator
(`vlie-analysis-documentation-java`). Lint: `-Xdoclint`. javac ref:
`compiler.warn.dc.default.constructor`. Message:
`"This class's default constructor has no documentation comment. Declare the constructor and document it."`

### J28021 DocEmptyMainDescription

A documentation comment containing block tags with no main description
before the first tag fires at the first tag's `@` (REQ-5349). Comments
containing `@deprecated` and comments on overriding methods are exempt.
Level: Warning. Stage: semantic validator
(`vlie-analysis-documentation-java`). Lint: `-Xdoclint`. javac ref:
`compiler.warn.dc.empty.main.description`. Message:
`"This documentation comment has tags but no main description. Describe the declaration before the first tag."`

### J28022 DocMissingParam

A documented method, constructor, class, interface, or record with a
type parameter or value parameter lacking a matching `@param` tag fires
once per undocumented parameter at the declaration's name or keyword
(REQ-5350). Record components count as parameters. Comments containing
`{@inheritDoc}`, comments on overriding methods, record canonical
constructors, and completely empty comments are exempt. Level: Warning.
Stage: semantic validator (`vlie-analysis-documentation-java`). Lint:
`-Xdoclint`. javac ref: `compiler.warn.dc.missing.param`. Message:
`"No '@param' documents '{0}'. Add one."`

### `quickfix` code actions

No code of the `reference` group has a `quickfix` code action, because
none has an evident repair:

| Codes                        | No evident repair because                                       |
| ---------------------------- | --------------------------------------------------------------- |
| `J28023`, `J28032`           | the intended name, or the import it needs, is the writer's      |
| `J28024`, `J28027`           | the tag holds prose that removing it would lose                 |
| `J28025`, `J28029`           | the clause, the type or the tag may be the mistake              |
| `J28026`                     | the value or the format the text means can't be told            |
| `J28028`, `J28030`, `J28031` | the tag holds prose that removing it would lose                 |
| `J28033`                     | the module name, or the build's module path, may be the mistake |

### J28023 UnresolvedDocReference

A reference that names nothing from the documented declaration's scope
fires at the reference; in `@throws`, at the tag. A `{@link}` or `@see`
of a primitive type also fires (REQ-9650). Where the compilation's javac
is 27 or later, a reference to an array type names nothing, and a type
written after `module/` is first read in the comment's scope and names
the type when that module holds it. An older javac reads an array type
as its element type, and after `module/` only a qualified name. Level:
Error. Stage: semantic validator (`vlie-analysis-documentation-java`).
Lint: `-Xdoclint`. javac ref: `compiler.err.dc.ref.not.found`. Message:
`"This reference names no type, member or package in scope here. Fix the name, or import or qualify the type."`

### J28024 DocParamNamesNoParameter

An `@param` of a method, constructor or record, or an `@param <T>` of a
class or interface, naming no parameter, type parameter or record
component fires at the name. A compact constructor takes its record's
components (REQ-9651). Level: Error. Stage: semantic validator
(`vlie-analysis-documentation-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.param.name.not.found`. Message:
`"This '@param' names no parameter of the declaration. Write the name of one of its parameters or type parameters, or remove the tag."`

### J28025 ThrowsTagForUndeclaredException

An `@throws` of a method or constructor naming a checked exception
assignable to no type of the `throws` clause fires at the reference.
Unchecked exceptions, errors and subclasses of a declared type are
accepted (REQ-9652). Level: Error. Stage: semantic validator
(`vlie-analysis-documentation-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.exception.not.thrown`. Message:
`"The declaration doesn't throw '{0}'. Add it to the 'throws' clause, or remove the tag."`

### J28026 DocValueTagInvalid

A `{@value}` naming no constant field, or with no reference on a
declaration that is no constant field, fires at its `{`. A format
without exactly one `%` fires at the format (REQ-9653). Level: Error.
Stage: semantic validator (`vlie-analysis-documentation-java`). Lint:
`-Xdoclint`. javac ref: `compiler.err.dc.value.not.a.constant`,
`compiler.err.dc.value.not.allowed.here`,
`compiler.err.dc.value.bad.format`. Message:
`"This '{@value}' can't show a value. Name a constant field, and give a format with one '%' conversion."`

### J28027 DocParamInvalid

An `@param` on a field, enum, annotation type, module or package, or a
value `@param` on a class or interface, fires at its `@` (REQ-9654).
Level: Error. Stage: semantic validator
(`vlie-analysis-documentation-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.invalid.param`. Message:
`"This declaration takes no such '@param'. Remove the tag."`

### J28028 DocReturnInvalid

`@return` or `{@return}` on anything but a method that returns a value
fires at its `@` or `{` (REQ-9655). Level: Error. Stage: semantic
validator (`vlie-analysis-documentation-java`). Lint: `-Xdoclint`. javac
ref: `compiler.err.dc.invalid.return`. Message:
`"This declaration returns no value, so it takes no '@return'. Remove the tag."`

### J28029 DocThrowsInvalid

`@throws` naming no `Throwable`, or on a declaration that is no method
or constructor, fires at its `@` (REQ-9656). Level: Error. Stage:
semantic validator (`vlie-analysis-documentation-java`). Lint:
`-Xdoclint`. javac ref: `compiler.err.dc.invalid.throws`. Message:
`"'@throws' documents an exception that a method or constructor throws. Name a 'Throwable' type there, or remove the tag."`

### J28030 DocProvidesInvalid

`@provides` outside a module's comment fires at its `@` (REQ-9657).
Level: Error. Stage: semantic validator
(`vlie-analysis-documentation-java`). Lint: `-Xdoclint`. javac ref:
`compiler.err.dc.invalid.provides`. Message:
`"Only a module's comment takes '@provides'. Remove the tag."`

### J28031 DocUsesInvalid

`@uses` outside a module's comment fires at its `@` (REQ-9658). Level:
Error. Stage: semantic validator (`vlie-analysis-documentation-java`).
Lint: `-Xdoclint`. javac ref: `compiler.err.dc.invalid.uses`. Message:
`"Only a module's comment takes '@uses'. Remove the tag."`

### J28032 DocServiceNotFound

`@provides` or `@uses` whose service type names nothing fires at its
`@`, beside J28023 at the type (REQ-9659). Level: Error. Stage: semantic
validator (`vlie-analysis-documentation-java`). Lint: `-Xdoclint`. javac
ref: `compiler.err.dc.service.not.found`. Message:
`"This tag names no service type in scope here. Fix the name, or import or qualify the type."`

### J28033 DocRefInMissingModule

A reference in `{@link}` or `@see` form whose module doesn't exist, or
which the file's compilation doesn't resolve (`module_resolved`,
SPC-0630), fires at the reference in place of J28023 (REQ-9660). A
dotted name with no `/` names a module under the same condition, and is
J28023 otherwise. Level: Warning. Stage: semantic validator
(`vlie-analysis-documentation-java`). Lint: `-Xdoclint`. javac ref:
`compiler.warn.dc.ref.in.missing.module`. Message:
`"The module '{0}' of this reference can't be found. Fix the module name, or add the module to the build."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                 | What the fixture shows                                                                                                                                              |
| -------- | ----------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J28001` | `ampersand-starts-no-entity`              | with `-Xdoclint`, `Fish & chips`, `&#;` and `&#x;`                                                                                                                  |
| `J28001` | `named-and-numeric-entities`              | near miss: `&amp;`, `&#64;`, `&#x41;` and an `&` inside `{@code}` and `{@literal}`                                                                                  |
| `J28001` | `off-by-default`                          | near miss: `Fish & chips` with no `-Xdoclint`                                                                                                                       |
| `J28001` | `ampersand-starts-no-entity`              | under the build's `-Xdoclint:all -Xdoclint:-missing`, on a public and a private field, with no missing comment reported                                             |
| `J28001` | `ampersand-starts-no-entity`              | near miss: `-Xdoclint:all/protected` and a private field's comment                                                                                                  |
| `J28002` | `inline-tag-as-block-tag`                 | `@code value` and `@inheritDoc` at the start of a line                                                                                                              |
| `J28003` | `type-parameter-name-unclosed`            | `@param <T the type`                                                                                                                                                |
| `J28004` | `param-name-missing`                      | `@param 123` and `@param <>`                                                                                                                                        |
| `J28005` | `unclosed-cdata`                          | `<![CDATA[ x` with no `]]>`                                                                                                                                         |
| `J28005` | `bang-starts-nothing`                     | `<!foo>`                                                                                                                                                            |
| `J28005` | `comment-doctype-and-cdata`               | near miss: an HTML comment and a closed CDATA section                                                                                                               |
| `J28006` | `unclosed-tag`                            | `<b bold` with no `>`                                                                                                                                               |
| `J28006` | `less-than-starts-no-tag`                 | `a < b` in text                                                                                                                                                     |
| `J28006` | `well-formed-html`                        | near miss: `<b>`, `</b>`, `<i>` and a `<` inside `{@code}`                                                                                                          |
| `J28007` | `entity-without-semicolon`                | `&lt b` and `&#64 sign`                                                                                                                                             |
| `J28008` | `see-without-reference`                   | `@see` alone on its line                                                                                                                                            |
| `J28008` | `inline-tag-without-content`              | `{@index}` and `{@systemProperty}`                                                                                                                                  |
| `J28008` | `see-with-reference-string-or-link`       | near miss: `@see Object`, `@see "The book"` and `@see <a href=...>`                                                                                                 |
| `J28009` | `at-sign-without-name`                    | `@` alone on a line and `{@ x}`                                                                                                                                     |
| `J28010` | `spec-without-title`                      | `@spec https://example.com/spec` with no title                                                                                                                      |
| `J28011` | `spec-without-url`                        | `@spec` alone                                                                                                                                                       |
| `J28011` | `spec-with-url-and-title`                 | near miss: `@spec` with a URL and a title                                                                                                                           |
| `J28012` | `annotated-parameter-type`                | `{@link Object#equals(@Deprecated Object)}`                                                                                                                         |
| `J28012` | `annotated-type`                          | `{@link @Deprecated String}`, the type before `#`, type arguments and a type with a syntax error                                                                    |
| `J28012` | `type-without-annotation`                 | near miss: types without one, and an annotation in the text of a link, in `{@code}` and after a `@see` reference                                                    |
| `J28013` | `text-after-parameter-list`               | `@see #run((int))` and `@see #run(int)x`                                                                                                                            |
| `J28013` | `parameter-list-ends-reference`           | near miss: references that end at their `)`                                                                                                                         |
| `J28014` | `malformed-parameter-type`                | `@see #run(int [)`                                                                                                                                                  |
| `J28014` | `annotation-without-dimension`            | `{@link String@Deprecated}` and `{@link String@Deprecated[}`                                                                                                        |
| `J28014` | `well-formed-parameter-types`             | near miss: `List#add(int, Object)`, `#run(int...)` and a parameter with a name                                                                                      |
| `J28015` | `text-after-member-name`                  | `@see String#isEmpty%`                                                                                                                                              |
| `J28015` | `member-in-type-only-reference`           | `@throws RuntimeException#run`                                                                                                                                      |
| `J28015` | `text-after-type`                         | `@see Checks<Object>>`                                                                                                                                              |
| `J28015` | `well-formed-references`                  | near miss: a module-qualified type, a member reference and a type reference                                                                                         |
| `J28016` | `doc-root-with-content`                   | `{@docRoot a}`                                                                                                                                                      |
| `J28016` | `see-of-no-reference`                     | `@see 123`                                                                                                                                                          |
| `J28017` | `inline-tag-never-closed`                 | `{@code value` the comment ends inside                                                                                                                              |
| `J28018` | `parameter-list-never-closed`             | `@see String#equals(`                                                                                                                                               |
| `J28018` | `type-arguments-never-closed`             | `@see java.util.Set<String`                                                                                                                                         |
| `J28019` | `declaration-without-comment`             | an interface, its field and method, an enum constant and a nested interface's method with no comment                                                                |
| `J28019` | `overload-same-arity`                     | same-name, same-arity overloads of a source superclass method, an `Object` method, and an enum constant body method                                                 |
| `J28019` | `anonymous-overload-same-arity`           | same-name, same-arity overloads and true overrides in a field-initializer anonymous class and a member class nested inside it                                       |
| `J28019` | `anonymous-nested-enum-record-overload`   | same-name, same-arity overloads and true overrides in an enum and a record with an implicit accessor nested in an anonymous body                                    |
| `J28019` | `overriding-method`                       | near miss: true overrides of source, generic, and class-file supertype methods                                                                                      |
| `J28019` | `unknown-supertype-or-signature`          | unknown: an unresolved supertype and an unresolved supertype method parameter type leave the subclass method silent                                                 |
| `J28019` | `overriding-or-unread-declaration`        | near miss: methods that override `run`, `compareTo` and `toString`, a local class, and a `///` comment                                                              |
| `J28019` | `off-by-default`                          | near miss: an undocumented class and field with no `-Xdoclint`                                                                                                      |
| `J28019` | `declaration-without-comment`             | near miss: an undocumented class and field under `-Xdoclint -nowarn`                                                                                                |
| `J28020` | `class-without-constructor`               | a top-level class and a nested class that declare no constructor                                                                                                    |
| `J28020` | `declared-constructor-or-no-class`        | near miss: an enum, a record and a class that declares a constructor                                                                                                |
| `J28021` | `tags-without-description`                | `/** @since 1 */` and a comment holding only `@param`                                                                                                               |
| `J28021` | `overload-same-arity`                     | a same-name, same-arity overload with a tag-only documentation comment                                                                                              |
| `J28021` | `overriding-method`                       | near miss: true overrides of source, generic, and class-file supertype methods with tag-only comments                                                               |
| `J28021` | `deprecated-tag-or-description`           | near miss: a comment holding only `@deprecated`, and one with a description                                                                                         |
| `J28022` | `undocumented-parameter`                  | a generic interface, a method's parameter and type parameter, and a record's component with no `@param`                                                             |
| `J28022` | `overload-same-arity`                     | a same-name, same-arity overload with a documentation comment omitting `@param`                                                                                     |
| `J28022` | `overriding-method`                       | near miss: true overrides of source, generic, and class-file supertype methods with comments omitting `@param`                                                      |
| `J28022` | `documented-or-inherited-parameters`      | near miss: every parameter documented, a comment with `{@inheritDoc}` and a record's documented compact constructor                                                 |
| `J28017` | `markdown-inline-tag-never-closed`        | `/// Doc {@code value`, and `{@link Object` on the second line of a two-line `///` comment                                                                          |
| `J28017` | `markdown-last-run-attaches`              | two `///` runs split by a blank line, only the last reported, and an unclosed code span read as text from its second character                                      |
| `J28017` | `markdown-code-is-literal`                | near miss: unclosed tags in a code span, an escaped brace, a fenced block, an indented block, a list item and a quote                                               |
| `J28001` | `markdown-plain-ampersand-and-angle`      | near miss: `&`, `&bogus;`, `<` and `<unknown>` in a `///` comment                                                                                                   |
| `J28005` | `markdown-plain-ampersand-and-angle`      | near miss: the same                                                                                                                                                 |
| `J28021` | `markdown-tags-without-description`       | `/// @since 1` and `/// @param x`                                                                                                                                   |
| `J28022` | `markdown-undocumented-parameter`         | a two-line `///` comment documenting one of two parameters; near miss: one documenting both after a blank `///` line                                                |
| `J28023` | `reference-names-nothing`                 | a missing type, member and package, an unimported nested type, a member of `Object` through an interface, an outer member through a qualifier, `@see` and `@throws` |
| `J28023` | `signature-matches-no-method`             | `List#add(int)`, a type variable parameter given `Object`, and a no-argument method given `int`                                                                     |
| `J28023` | `primitive-reference`                     | `{@link int}`                                                                                                                                                       |
| `J28023` | `array-type`                              | an array of a class, a primitive type or a type variable, and a member through one; near miss: an array parameter type                                              |
| `J28023` | `array-type-before-javac-27`              | at release 25, an array type after `module/`; near miss: array types without it, and a member through one                                                           |
| `J28023` | `reference-resolves`                      | near miss: nested, inherited, outer, constructor, enum, record, erased, supertype, module and type variable references, a string and a link `@see`                  |
| `J28023` | `import-does-not-resolve`                 | an import of a missing package, with no reference reported                                                                                                          |
| `J28023` | `supertype-does-not-resolve`              | an inherited member of a missing superclass, not reported                                                                                                           |
| `J28023` | `member-of-type-variable`                 | a member that no class of a chain of bounds has; near miss: the members they have                                                                                   |
| `J28023` | `constructor-of-several-bounds`           | the constructor of a class that is one of several bounds                                                                                                            |
| `J28023` | `constructor-of-one-bound`                | near miss: the constructor of the only bound, and the members of several                                                                                            |
| `J28023` | `type-variable-in-static-declaration`     | the type variable of a class in its static field, method and class and in a member interface                                                                        |
| `J28023` | `type-variable-in-instance-declaration`   | near miss: in its instance members and inner class, and the own type variable of a static method and class                                                          |
| `J28023` | `inner-class-in-static-declaration`       | an inner class of a generic class, and a member of it, in a static field, method and class of that class                                                            |
| `J28023` | `reachable-inner-class`                   | near miss: an inner class of a plain class in a static declaration, and one of a generic class named through that class                                             |
| `J28023` | `wrong-type-arguments`                    | too few and too many type arguments, one that is missing, and a member through such a type                                                                          |
| `J28023` | `type-arguments-fit`                      | near miss: a qualified type and a parameter type with each part's arguments, raw types and wildcards                                                                |
| `J28023` | `member-of-anonymous-class`               | an overload, a local and a parameter of an anonymous class that are no members                                                                                      |
| `J28023` | `anonymous-class-member-resolves`         | near miss: its fields, overloads, generic and variable-arity methods, `Object` and the enclosing class's member                                                     |
| `J28023` | `comment-in-body`                         | in an anonymous class, a class's own member and type parameter in its comment, and a member missing inside it                                                       |
| `J28023` | `comment-in-body-resolves`                | near miss: `##fragment`, the members around a class of the body, its own, its constructor and inherited member types                                                |
| `J28023` | `name-not-visible-in-module`              | a package the module doesn't read and a simple name after `module/`                                                                                                 |
| `J28023` | `name-visible-in-module`                  | near miss: fully qualified names of packages the module reads, and an exported package of another module of the workspace                                           |
| `J28023` | `module-type-in-scope`                    | a simple name after `module/` of a type another module holds or no import names; near miss: one the module holds                                                    |
| `J28023` | `module-type-in-scope-before-javac-27`    | at release 25, a simple name after `module/`, imported or of `java.lang`; near miss: the qualified name                                                             |
| `J28023` | `markdown-label-defined-only-as-code`     | labels defined in a fenced block, an indented block and inside a paragraph; near miss: real definitions, one in a block quote                                       |
| `J28023` | `group-excluded`                          | near miss: `-Xdoclint:all -Xdoclint:-reference`                                                                                                                     |
| `J28023` | `group-enabled-for-some-access-levels`    | near miss: `-Xdoclint:reference/protected`                                                                                                                          |
| `J28025` | `type-variable-chain-not-declared`        | a type variable bounded through another by a checked exception                                                                                                      |
| `J28025` | `type-variable-chain-declared`            | near miss: it declared, and one unchecked through its bounds                                                                                                        |
| `J28033` | `other-names-do-not-suppress`             | `@SuppressWarnings("all")` and another group's name                                                                                                                 |
| `J28033` | `suppressed-by-doclint-name`              | near miss: `@SuppressWarnings("doclint")` and a list naming `reference`                                                                                             |
| `J28033` | `nowarn`                                  | near miss: a missing module under `-nowarn`                                                                                                                         |
| `J28033` | `module-of-the-workspace`                 | near miss: a module the workspace declares                                                                                                                          |
| `J28022` | `suppressed-by-doclint-name`              | near miss: `@SuppressWarnings("doclint:missing")`                                                                                                                   |
| `J28023` | `markdown-reference-link`                 | `[Missing]`, `[text][Gone]` and `@see` in a `///` comment                                                                                                           |
| `J28023` | `markdown-link-not-a-reference`           | near miss: resolving links, inline and defined links, code and escaped brackets                                                                                     |
| `J28023` | `off-by-default`                          | near miss: a broken link with no `-Xdoclint`                                                                                                                        |
| `J28023` | `module-alone-not-resolved`               | the name of a JDK module the module doesn't require, with no `/`                                                                                                    |
| `J28023` | `module-alone-resolved`                   | near miss: the name of a module that a required module requires, with no `/`                                                                                        |
| `J28024` | `param-names-no-parameter`                | a type parameter, a value parameter and a record component that don't exist                                                                                         |
| `J28024` | `parameter-documented`                    | near miss: each parameter, type parameter and component named                                                                                                       |
| `J28025` | `checked-exception-not-declared`          | an exception with no clause, one wider than the clause and `@exception` on a constructor                                                                            |
| `J28025` | `unchecked-or-declared-exception`         | near miss: declared, subclass, unchecked, error and type variable                                                                                                   |
| `J28026` | `value-not-a-constant`                    | a variable field and a method                                                                                                                                       |
| `J28026` | `value-not-allowed-here`                  | `{@value}` on a variable field and on a method                                                                                                                      |
| `J28026` | `value-bad-format`                        | `%d%d`                                                                                                                                                              |
| `J28026` | `constant-value`                          | near miss: constants, a library constant and a one-conversion format                                                                                                |
| `J28027` | `param-on-declaration-without-parameters` | a class, field, enum and annotation type                                                                                                                            |
| `J28027` | `declaration-with-parameters`             | near miss: a generic interface and a record                                                                                                                         |
| `J28028` | `return-on-no-value`                      | a class, a `void` method and a constructor                                                                                                                          |
| `J28028` | `return-on-value-method`                  | near miss: an annotation element                                                                                                                                    |
| `J28029` | `throws-not-throwable`                    | `String` and a type variable not bounded by `Throwable`                                                                                                             |
| `J28029` | `throws-outside-method`                   | `@throws` on a class                                                                                                                                                |
| `J28029` | `throws-throwable`                        | near miss: a member exception class                                                                                                                                 |
| `J28030` | `provides-outside-module`                 | `@provides` on a class                                                                                                                                              |
| `J28030` | `module-provides-and-uses`                | near miss: a module comment                                                                                                                                         |
| `J28031` | `uses-outside-module`                     | `@uses` on a field                                                                                                                                                  |
| `J28031` | `module-provides-and-uses`                | near miss: a module comment                                                                                                                                         |
| `J28032` | `service-not-found`                       | `@uses Nope`                                                                                                                                                        |
| `J28032` | `service-found`                           | near miss: `java.lang.Runnable`                                                                                                                                     |
| `J28033` | `module-not-found`                        | `no.mod/java.lang.Object`                                                                                                                                           |
| `J28033` | `module-found`                            | near miss: `java.base/java.lang.Object` and `java.base/`                                                                                                            |
| `J28033` | `module-not-resolved`                     | `java.sql/` and `java.sql/java.sql.Connection` in a module that doesn't require `java.sql`                                                                          |
| `J28033` | `module-resolved-and-not-read`            | near miss: `java.naming/` in a module that requires `java.management.rmi`, which requires it without `transitive`                                                   |
| `J28033` | `module-outside-limit-modules`            | `java.sql/` in the unnamed module with `--limit-modules java.logging`                                                                                               |
| `J28033` | `module-within-limit-modules`             | near miss: `java.logging/` and `java.sql/` with `--limit-modules java.sql`                                                                                          |

Conditions of the `reference` group not shown by a row above:

| Condition                     | Codes                | Verdict                                                                                                |
| ----------------------------- | -------------------- | ------------------------------------------------------------------------------------------------------ |
| Unknown: incomplete classpath | `J28023`, `J28033`   | silent for what the classpath could hold; unit-tested, since a gold case has no way to state the input |
| Unknown: cyclic bounds        | `J28023`             | unit-tested; javac's own error for the cycle precedes it                                               |
| Binary declarations           | `J28023`             | `reference-resolves` and `name-visible-in-module` name JDK members                                     |
| Configured in `.vlie.toml`    | all                  | the shared code path of every configurable check (SPC-0250)                                            |
| Suppressed                    | `J28023` to `J28032` | not applicable: errors have no suppression name                                                        |
| Recovery: broken syntax       | all                  | a comment javac rejects in part yields no reference there (`J28015`, `J28018`)                         |

## Failure paths

| Code                 | Recovery                                                                |
| -------------------- | ----------------------------------------------------------------------- |
| `J28001` to `J28018` | report and scan past the construct, matching javac's doc-comment parser |
| `J28019` to `J28022` | report and keep the declaration                                         |
| `J28023` to `J28033` | report and keep reading the comment                                     |
