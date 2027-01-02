---
id: SPC-0310
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-1365,
    REQ-1366,
    REQ-1367,
    REQ-1368,
    REQ-1369,
    REQ-1370,
    REQ-1372,
    REQ-8490,
    REQ-8766,
    REQ-8767,
    REQ-8768,
    REQ-8769,
    REQ-8777,
    REQ-8706,
    REQ-8778,
    REQ-9878,
    REQ-9945,
    REQ-1342,
  ]
---

# Hover and signature help

## Status

| Field                   | Value                                                                                                                                                                                                                                                                                                                                                                                                                            |
| ----------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state    | **Implemented**                                                                                                                                                                                                                                                                                                                                                                                                                  |
| Owning crates / modules | `crates/ide/vlie-ide-declaration-rendering/src/render.rs`, `crates/ide/vlie-ide-declaration-rendering/src/hover.rs`, `crates/ide/vlie-ide-declaration-rendering/src/hover/`, `crates/ide/vlie-ide-signature/src/lib.rs`, `crates/ide/vlie-ide-declaration-rendering/src/library.rs`, `crates/app/vlie-lsp/src/assist.rs`, `crates/app/vlie-lsp-protocol/src/registration.rs`, `crates/app/vlie-lsp-protocol/src/capabilities.rs` |

Hover and signature help return partial source information during
startup and use inference and library types at `FullSemantic`.

## Scope

LSP 3.18 wire definitions:
[hover](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_hover),
[signature help](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_signatureHelp).

This specification defines `textDocument/hover` and
`textDocument/signatureHelp` across workspace Java/Kotlin files and
read-only `vlie-lib:` library documents, including declaration header
formatting, local type display, Javadoc/KDoc Markdown conversion,
overload selection, and LSP encoding.

LSP transport and capability filtering belong to `SPC-0260` and
`SPC-0262`, symbol resolution belongs to `SPC-0280`, and inlay hints
belong to `SPC-0860`.

Hover on a Kotlin primary constructor written without the constructor
keyword renders the class name with the constructor parameters.

## Boundary

`vlie-ide-declaration-rendering` and `vlie-ide-signature` exposes plain
(non-Salsa) entry points returning byte-offset data that
`crates/app/vlie-lsp/src/assist.rs` converts to LSP responses:

- `hover(db: &VlieDatabase, file: SourceFile, offset: TextSize) -> Option<HoverResult>`
  (`crates/ide/vlie-ide-declaration-rendering/src/hover.rs`)
- `library_hover(db: &dyn Db, document: &LibraryDocument, offset: TextSize) -> Option<HoverResult>`
  (`crates/ide/vlie-ide-declaration-rendering/src/library.rs`)
- `symbol_hover(db: &dyn Db, symbol: &DefKind<'_>) -> Option<HoverResult>`,
  the hover of a declaration a caller selected, in the language of the
  file or library document that declares it
- `HoverResult::plain_text() -> String`, the content without Markdown
  syntax, which `vlie hover` prints as text (SPC-0750)
- `symbol_documentation(db: &dyn Db, view: ClassViewKey<'_>, symbol: &DefKind<'_>, hovered: Language) -> Option<String>`
  (reused by `completionItem/resolve` in `SPC-0300`)
- `signature_help(db: &VlieDatabase, file: SourceFile, offset: TextSize) -> Option<SignatureHelp>`
  (`crates/ide/vlie-ide-signature/src/lib.rs`)

Workspace `hover` and `signature_help` read library declarations through
the requesting file's `ClassViewKey` (`symbol_view` / `view_of`), while
`library_hover` reads the open document's archive view. The signature,
attached documentation, parameter names and declaration location all use
that same binary copy and its attached source archive.

Both `textDocument/hover` and `textDocument/signatureHelp` register
dynamically at `AvailabilityLevel::OpenFilesParsed`
(`crates/app/vlie-lsp-protocol/src/registration.rs`).
`CapabilityFilter::apply` selects the first supported markup format in
the client's `textDocument.hover.contentFormat` or
`textDocument.signatureHelp.signatureInformation.documentationFormat`
list, independently for each feature. If the first supported format is
`plaintext`, or the client lists no supported format, Markdown content
is rendered as plain text with its Markdown syntax removed.

## Behaviour

### Documentation links

`hover_linked` takes a `LinkUri` that turns a navigation destination
into the text of a Markdown link target, which `vlie-lsp` builds with
the document-link URI (`path#Lline,column`). With it, each Javadoc
`{@link}`, `{@linkplain}` and `@see` reference and each Kotlin KDoc
`[name]` in a workspace declaration's comment that resolves in the
declaration's scope, by the rules of `SPC-0282`, renders as
`[`label`](target)`. A reference that does not resolve, a reference in a
library document and `hover` itself, which takes no `LinkUri`, render as
code.

### Startup

Both services return `None` at `Lexical`. At `OpenFilesParsed`, hover
shows a declaration's own header and documentation when the cursor names
that declaration. At `FullyParsed`, it adds workspace declarations,
header references and written local types, including each Java
declarator's array dimensions. Unresolved expressions and inferred local
types have no early hover.

At `OpenFilesParsed`, signature help searches the file's item tree for
constructors, top-level functions and methods of enclosing or explicitly
named classes, including Kotlin companion methods. `this` selects the
innermost class. At `FullyParsed`, a call with no local match also
searches workspace files visible by package or import, once per source
path. A receiver that needs expression inference gets no speculative
overloads. The arguments select the active overload and parameter by the
same rules as below. The rest of the behavior below applies at
`FullSemantic`.

### Hover

1. **Resolution and hover range**:

- In workspace files, `hover` locates the identifier or Kotlin operator
  token at `offset` (`navigation::use_at`) and resolves it via
  `symbol_at(db, file, offset)` (`SPC-0280`, including annotation
  element values).
- In read-only library documents (`Document::Library`), `library_hover`
  resolves declared names and type references in headers or imports
  through `library_symbol_at`
  (`crates/ide/vlie-ide-declaration-rendering/src/library.rs`) and
  renders via `declaration_hover` against the document's archive view.
- Both `hover` and `library_symbol_at` always set `HoverResult.range` to
  the range of the single hovered token, an identifier or a Kotlin
  operator (`REQ-1368`) — never `None` and never the enclosing qualified
  expression. Clients highlight `Hover.range`: omitting it forces client
  heuristics, while highlighting an entire qualified chain such as
  `a.b.c` misleads readers when only `c` is described. The trade-off is
  that receiver and qualifier context is not highlighted.

1. **Supported symbol kinds and signature formatting**:

- **`DefKind::Local`** renders the binding’s declared or inferred type
  from `inference.binding_types` (`REQ-1342`). At a narrowed Kotlin
  reference, hover shows the subtype inferred for that use. Java capture
  conversion preserves the declaration’s wildcard spelling.
  `TypePrinter` displays `val name: Type` or `var name: Type` in Kotlin
  and `Type name` in Java.
- **Source declarations (`Type`, `TypeAlias`, `Function`, `Field`,
  `Property`, `Constructor`)**: loads the declaration node from
  `vlie_parse_queries::queries::diet_cst` or for an anonymous method or
  property through its body collector index and the full CST, and
  extracts `header_text` when the declaration and hovered file share a
  language, keeping modifiers, type, name, and parameters while
  stripping annotations and comments, collapsing whitespace, and
  stopping at the body, a property's accessor or delegate, or a
  non-parameter `=` except in a type alias, whose right-hand side is
  part of its declaration. A space stays before a callable's type
  parameters and a function type. Of a Java declaration of several
  fields the header is that of the one named, without the others.
  Cross-language declarations use the shared renderer, whose source
  member lookup reads class, file-facade, and body-class declarations in
  the selected view. It reads a Kotlin file-facade function's own type
  parameters and written or inferred result. Java hover reads the
  resolved JVM member in its caller view, including the projected facade
  index, inferred return type, receiver parameter, and accessor name.
  Declaration navigation and documentation use the corresponding source
  declaration.
- **Library declarations (`Type`, `TypeAlias`, `Function`, `Field`,
  `Property`, `Constructor`)**: synthesizes a signature from `TypeDecl`
  and the active `ClassViewKey` in the hovered file's language
  (`render.rs`, shared with signature help and generated library
  documents):
- Types render as `<keyword> <SimpleName>` (`class`, `interface`, `enum`
  / `enum class`, `object`, `@interface` / `annotation class`,
  `record`).
- Kotlin type aliases render as their declaration in the selected
  library document, including the aliased type.
- Constructors render as `<SimpleName>(<params>)`.
- Methods render as `fun <name>(<params>): <Ret>` in Kotlin or
  `<Ret> <name>(<params>)` in Java. Kotlin metadata supplies the
  source-level receiver, context parameters, return type, declared value
  parameters, and the `suspend`, `infix`, `operator`, `inline`, and
  `tailrec` modifiers. The renderer writes `vararg` with the element
  type and a placeholder expression for a recorded default value. The
  Kotlin parameter list excludes JVM receiver and continuation
  parameters. Suspend function types in metadata use their source-level
  result and omit the continuation. Function-type extension receivers
  take parentheses; generic extension properties retain their type
  parameters. Java variadic spelling follows the JVM method flag or the
  projected final parameter. Java uses JVM parameter names or names from
  the attached source archive, with the type alone for unnamed
  parameters. Generated library documents use qualified names where the
  document package and default imports do not make a type visible.
- Fields and properties render as `var <name>: <Type>` or
  `val <name>: <Type>` based on mutability in Kotlin, and
  `<Type> <name>` in Java. Kotlin class signatures show `data`,
  `sealed`, and `value` when applicable.
- In Kotlin rendering, `type_ref_text` appends `?` for
  `Nullability::Nullable` and `!` for `Nullability::Unknown` (the
  platform type) in display signatures. Generated Kotlin source
  documents omit `!` and quote type-parameter identifiers that require
  backticks. Primitive arrays render as `IntArray`, `BooleanArray`, and
  their corresponding names; reference arrays render as
  `Array<Element>`. Array nullability follows the array name or closing
  type argument.
- Library declarations show the attached source declaration’s Javadoc or
  KDoc when a matching declaration has a comment (`REQ-8490`).
- **`DefKind::Package`** renders `package` and the qualified name.
  **`DefKind::TypeParam`** shows the type parameter declaration,
  including written bounds, or the recorded name when source is
  unavailable.

1. **Markdown layout (`rendered`)**:

- A fenced code block (`java` or `kotlin`) containing the signature.
- An italicized container line (`*<qualified container>*`) showing the
  declaring type for a member or the enclosing package/outer class for a
  type. Kotlin top-level declarations show their package as the
  container.
- When a workspace or library declaration has a doc comment, a
  horizontal rule (`---`) followed by the comment as CommonMark.

### Doc comment conversion (`hover/documentation.rs`)

`doc_comment(db, file, ast_id) -> Option<Arc<str>>` is a
`#[salsa::tracked(lru = 128, returns(clone))]` query in
`crates/ide/vlie-ide-declaration-rendering/src/hover.rs`, found through
`def_location`, whose result is the declaration's documentation as
CommonMark. It reads `vlie_parse_queries::queries::diet_cst` (the diet
tree, which keeps a declaration's leading trivia and spares a full parse
of a closed file) and takes the comment
`vlie_parse_queries::doc_comment::attached_comment` names: a
`/** ... */` comment, or, in a Java file only, a run of JEP 467 `///`
Markdown lines, in a declaration's leading trivia, or a `DOC_COMMENT`
immediately preceding its first token. A Kotlin file reads KDoc
(`/** ... */`) alone, so a `///` line there is an ordinary comment.
Hover (`declaration_hover`), `symbol_documentation` and signature help
share the one memoized query; no query stores comment text in
`ItemTree`. A comment edit re-executes `doc_comment` for a declaration
read after it and the diet parse and `item_tree` extraction of the file,
where `item_tree` backdates and the queries that read declarations alone
stay memoized. For an open file `full_cst` and the queries over it also
run again. `vlie_ide_workspace_indexes::set_memo_capacity` sizes its
capacity with the other 128-capacity queries. The open-file hover path
at `AvailabilityLevel::OpenFilesParsed` converts the comment of the
`full_cst` node directly. So does `hover_linked` with a `LinkUri` for a
workspace declaration, whose links depend on the client's targets and
stay out of the memo. Every attached comment has a first token, which
anchors link resolution when a `LinkUri` is supplied. A `///` comment's
lines lose exactly their leading `///` and their common indentation, and
keep their Markdown and HTML as written; its inline and block tags
convert as below, except inside a fenced or indented code block or a
code span, where `@` lines and `{@...}` stay text. A `/** ... */`
comment loses its frame: `/**` and the `*`s that adjoin it, on each
later line the leading `*`s and one space, and the closing `*`s and `/`.
A `*` that starts the text of the first line is text. Javadoc and KDoc
convert to CommonMark (`REQ-8768`):

| Input                                                    | CommonMark output                                                            |
| -------------------------------------------------------- | ---------------------------------------------------------------------------- |
| `{@code x}`, `{@literal x}`                              | `` `x` `` as written (balancing nested braces)                               |
| `{@link Ref label}`, `{@linkplain Ref label}`            | `` `label` `` (or `` `Ref` `` with `#` replaced by `.`)                      |
| `{@return x}`, `{@summary x}`                            | `Returns x.`, `x`                                                            |
| `{@snippet attributes : code}`                           | Fenced code block                                                            |
| Another inline tag; an inline tag without a value        | Its value as code; the tag as written, as code                               |
| `<p>`, `<br>`                                            | Paragraph break (`\n\n`)                                                     |
| `<pre>...</pre>`                                         | Fenced code block                                                            |
| `<code>`, `<tt>`, `<b>`/`<strong>`, `<i>`/`<em>`, `<li>` | Inline code, bold, italic, or list item (`- `); other HTML tags are stripped |
| `<!-- ... -->`                                           | Nothing                                                                      |
| `@receiver desc`                                         | `**Receiver** desc`                                                          |
| `@param name desc` / KDoc `@param[name] desc`            | `**Parameters**` bulleted entry ``- `name` desc``                            |
| `@return desc` / `@returns desc`                         | `**Returns** desc`                                                           |
| `@throws Type desc` / `@exception Type desc`             | `**Throws**` bulleted entry ``- `Type` desc``                                |
| `@see Ref`                                               | `**See also**` bulleted entry `- Ref`                                        |
| `@property name desc` / `@property[name] desc`           | `**Properties**` bulleted entry ``- `name` desc``                            |
| `@constructor desc`                                      | `**Constructor** desc`                                                       |
| `@sample Ref`                                            | `**Samples**` bulleted entry `- Ref`                                         |
| `@suppress desc`                                         | `**Suppress** desc`                                                          |

The text of a block tag converts as the description does. The lines of
each ordinary paragraph join into one, and a list entry's later lines
are indented into it. Indented code examples retain their indentation
and line breaks. A space can stand between a KDoc tag and its `[name]`.
For a labeled KDoc link, `[label][reference]`, a resolved target links
the author's label. External Markdown links and unresolved references
retain their original spelling.

- **Code**: in `<code>`, `<tt>`, `<pre>` and a link's label, HTML tags
  are stripped, entities are decoded and an inline tag is its text. A
  code span or fence has more backticks than the longest run in its
  text. In KDoc a fenced or indented block and a code span stay as
  written.
- **Tags**: a line starts a block tag when it starts with `@` and a
  letter, outside Markdown code and outside a part of the text that can
  hold such a line: an inline tag, a `<pre>`, `<code>` or `<tt>` element
  with its end tag, an HTML comment, a code span, and a fence that is
  closed. So the `@Override` of an example in `<pre>` is code, with and
  without `{@code}` around it. The javadoc tool ends the element at such
  a line and drops the rest of the example as an unknown tag; Vlie shows
  what the author wrote. Opening and closing delimiters inside quoted
  HTML attributes do not terminate the tag.
- **Code spans**: in KDoc and in `///` comments a code span ends in its
  paragraph, on any of its lines. Backticks have no meaning in a Javadoc
  `/** ... */` comment, so there only two runs on one line, or a fence,
  hold code.
- **Preformatted blocks**: in KDoc and in `///` comments the lines from
  one that starts with `<pre>` to one with `</pre>` are an HTML block,
  in which blank lines, indentation and fences mean nothing. The closing
  tag admits whitespace before its `>`.
- **Unfinished markup**: an inline tag without its closing brace, an
  HTML tag without its `>`, a comment without its `-->`, a name in angle
  brackets that is no HTML element, as in `Map<K, V>`, and a lone `@` or
  `<` are text. A `<` before a name is escaped, so a client doesn't read
  it as HTML. A `<pre>` without an end tag takes the text up to the next
  `<pre>`, block tag or end of the comment, and hides no block tag that
  follows it. An unclosed fence hides those after it, as in Markdown,
  except in a `/** ... */` Javadoc comment.

`hover/documentation/regions.rs` finds what closes what in one pass
before the text is split into lines or converted. The conversion then
reads the text from start to end, looks only into the part it reads, and
never returns to text it has passed. The time of both grows with the
comment's length, for unfinished markup too.

Unrecognized block tags (such as `@since` and `@deprecated`) are
omitted.

### Attached library documentation

Hover, each signature help overload, completion resolve, and inlay hint
tooltips share `library::library_documentation`. The service selects the
class copy in the request's view and asks `Sources::shown` for the file
that the document of its top-level class shows (`SPC-0280`), so the
documentation is always that of the text the class opens. The files at
the expected places are looked up by name; only a class whose file is in
none of them costs a look at every name of the archive. A bounded Salsa
query caches the declaration tree and rendered comments per top-level
class. The cache reads the classpath input and retains owned declaration
data and Markdown. No documentation is stored in class stubs or the
persistent stub store. Java methods and constructors match by name and
arity, disambiguating overloads by erased parameter types through
type-use annotations and explicit qualifiers. Kotlin functions and
constructors match source value parameters using metadata, including
variadic elements, context parameters, extension receivers, function
types, definitely non-null types and type aliases. Written qualifiers
must agree with the corresponding class-name path suffix. Kotlin
properties match their name, receiver and context parameters, and JVM
property accessors use the corresponding property's documentation.
Fields match by name. Ambiguous or absent declarations and missing or
unreadable archives omit documentation.

### Signature help

- **Registration and triggers**: registered at
  `AvailabilityLevel::OpenFilesParsed` with
  `triggerCharacters: ["(", ","]` and `retriggerCharacters: [","]`
  (`REQ-1370`). Library documents return `null`.
- **Call detection (`signature/arguments.rs`)**: takes the token before
  `offset`, blanks and comments aside, and finds the innermost
  `ARG_LIST` or `KT_VALUE_ARG_LIST` around it whose own `(` ends at or
  before `offset` and whose own `)`, if present, starts at or after
  `offset`. So in `outer(inner(|))` the active call is `inner`, and in
  an unclosed `outer(inner(1)|` it is `outer`. The arguments of an enum
  constant and of an annotation in Kotlin, those a class header or an
  object expression passes to a superclass, and those of `this(...)` and
  `super(...)` are a constructor's.
- **Parameter detection (`REQ-8777`)**: commas at the list's own level
  separate the places of the list. `vlie_def::map_each_kotlin_argument`,
  the mapper inference checks a complete call with, passes each place to
  a parameter of the overload, whichever parameters are still without an
  argument: a Kotlin named argument to the one it names, backticks
  aside, and any other to the next one by position, which stays the same
  one for a `vararg`. An argument has no parameter when its name is
  unknown or its parameter already has an argument, when it is beyond
  the last one, or when it has no name and follows one that stands out
  of its parameter's position. A Java method has the parameter names and
  the defaults of the Kotlin function it overrides, a mapped builtin's
  included (`vlie_inference_bodies::kotlin_value_parameters`), and its
  label shows those names. Kotlin names no other parameter of a Java
  method and none of a function type. A default that an override
  inherits counts as its own. A Kotlin lambda written after the
  parentheses, with a label or annotations or without, is passed to the
  last parameter, and no argument without a name in the parentheses is.
  An empty place that another one follows counts as an argument without
  a name. `Signature.active_parameter` is the parameter of that overload
  that the argument at the cursor, or the one an empty place is waiting
  for, is passed to, and `None` where no parameter takes it.
- **Overload lookup and active signature**:
- Resolves the enclosing call expression, the one a `?.` wraps and a
  Kotlin lambda written after the parentheses included, via
  `inference.call_resolutions` or `inference.constructor_resolution`. A
  creation that resolves to no constructor lists the constructors of the
  created class, or of an anonymous class's supertype. A Kotlin call
  without a receiver that resolves to nothing and names no method or
  function, such as a constructor call still missing arguments, lists
  the constructors of the class it names, and so does one written on a
  package or an outer class, `p.Outer.Inner(1, )`, and a Java
  `this(...)` or `super(...)`. The candidates are collected in
  `signature/candidates.rs`. Only the bodies around the call are lowered
  (`cursor_scope::bodies_around`).
- The receiver class and its supertypes supply accessible methods of the
  same name. An array receiver has the methods of the array class, not
  of its element. A type name before the dot takes static methods only,
  except that in Kotlin the name of an `object` is a value and that of a
  class with a companion object is the companion. A class that a body
  declares, a local or an anonymous one, has its members from
  `vlie_hir_queries::local_or_anon_members`. Signature help substitutes
  inherited type arguments before comparing erased signatures and keeps
  the closest override. A call inference resolves to no method, such as
  `xs.add()` with no argument typed yet, lists the methods of its name
  on the receiver or, without one, on the classes around the call: in
  Java the innermost class that has one, in Kotlin all of them.
- After the methods, a Kotlin call without a receiver lists the
  top-level functions of its name in scope that are no extension, and a
  call on a value the extensions in scope that take it. Both come from
  `kotlin_callables` (`SPC-0270`), so workspace and library
  declarations, from any file of a package, are listed alike. In scope
  are the file's own package, its imports and the packages Kotlin
  imports by default. An import alias selects a function by its declared
  name. A call through a package's name, `p.q.go()`, lists the functions
  named `go` in `p.q` that are no extension, imported or not.
- `vlie_inference_bodies::extension_overloads` keeps the extensions that
  take the receiver, and puts before the top-level ones those that a
  class in scope declares, which inference's scoped lookup finds. An
  extension takes the receiver when inference solves its type parameters
  for it, with their bounds, the receiver type's arguments and
  nullability: `<T : Any> T.f()` takes no `String?`, and
  `<T> Pair<String, T>.g()` takes no `Pair<Int, Boolean>`. An extension
  whose receiver type is unresolved takes any value. A receiver of
  unknown type lists no extension.
- Before the methods, a Kotlin call lists what else its name stands for
  (`signature/values.rs`), a local function or a value that the call's
  scope or inference finds:
  - a function a body declares, by its written parameters.
  - a local, parameter, property or field of a function type, by the
    type's parameters, with the names the declaration, or the typealias
    it names, writes in the type (`b(Int, s: String)`). A parameter
    whose type doesn't resolve has the type written there, and `<error>`
    where neither writes one, as for a value declared by another one. A
    function type's receiver is the first parameter, unless the call is
    written on it or takes it from the scope. A call of the type's own
    `invoke`, which a call of any other expression is too, lists that
    function alone.
  - any other value, by the `invoke` operators of its class and the
    `invoke` operator extensions in scope
    (`vlie_inference_bodies::operator_functions`). A call that writes
    `.invoke` itself lists the functions without the modifier too. Those
    of the object or the companion object that a class's name stands for
    come after the constructors.
- Before inference, no local function or value is listed.
- A Kotlin call of the value of a Java getter's property,
  `r.callback(1)` (`REQ-9917`), shows no signature: the getter it
  resolves to doesn't take the arguments.
- Constructor calls list only accessible constructors of the constructed
  class. A Kotlin call uses the constructor selected by inference to
  choose its active signature. A Kotlin implicit default construction
  presents the zero-parameter signature of its class. For a bare Kotlin
  call with only a constructed type, signature help can list its
  constructors and suggest a signature from the written arguments.
- Returns every overload rather than only the best match or a top-N
  subset, because LSP supports `activeSignature` cycling and hiding
  non-matching overloads fails when the user intends another overload.
  Overload list ordering is unspecified (declaration order, not ranked
  by match score).
- An overload takes the call when it has a parameter for each argument,
  those after the cursor included. Empty parentheses are no argument. An
  empty place after the last comma is one in Java, and in Kotlin only
  with the cursor in it. Where no overload takes the call with that
  place, those that take it without the place do. Among the overloads
  that take the call the active one is the resolved one, or else the
  first with the best fit: before a lambda after the parentheses, one
  whose last parameter takes a function (a function type, a functional
  interface, a type parameter or `Any`) comes before one whose type is
  unknown, and that before any other; then one with an argument for each
  parameter, except one that takes any number, comes before one that
  leaves only parameters with defaults, and that before one that misses
  a required one. Where no overload takes the call, the active one is
  the first with the parameter the argument at the cursor names, then
  index `0` (`REQ-1369`). Before inference a function type is known only
  where the declaration writes it.
- A Kotlin annotation lists the constructors of the class its name
  denotes at the annotation, the whole name read as navigation reads it
  (`navigation::qualified_symbol`, `SPC-0280`): qualified or nested,
  through an import alias or a type alias, with a use-site target, in a
  `@[...]` group, or on a type. An annotation of a class is outside the
  scope of that class. A class that Java declares as an annotation has
  no constructor. In Kotlin, one signature shows its elements as
  parameters, `value` first and the others as declared, for an
  annotation and for a call that creates one
  (`signature/annotations.rs`). A `value` of an array type is a `vararg`
  of its elements. An argument without a name is passed to `value`
  alone. No element is null, and one of the type `Class` is a `KClass`.
- **Instantiated signatures (`REQ-8778`, `signature/instantiate.rs`)**:
  each overload's parameter and return types are written with type
  arguments in place of type parameters, keeping the declared form of
  the rest. In Kotlin, a platform declaration type retains `!` when
  instantiated. The callable omits type parameter declarations whose
  arguments are known. A qualified name is a class, not a parameter, and
  a nullable function type takes parentheses before its `?`. The
  function type's own nullability is independent of its return type's
  nullability. A written context function type retains its context
  parameters before the receiver and value parameters.
  - The declaring class's parameters take the receiver's arguments, read
    through its supertypes and enclosing types. A constructor reads the
    created type, and an unqualified call to an inherited method reads
    the enclosing class. A wildcard, projected, raw or unknown argument
    decides nothing.
  - A method's own parameters, which shadow the class's, take the call's
    written type arguments. Without them the overload inference chose
    takes the arguments inference solved for that callee
    (`solved_method_type_args`), and a Kotlin extension parameter still
    undecided takes what the call's receiver decides for it, so
    `listOf<Int>().map(` shows `transform: (Int) -> R` in the extension
    signature. A Java call still missing arguments has no solution and
    keeps the method's parameters.
  - A Kotlin local function's parameters take the call's written type
    arguments. Without them they keep their names, as inference solves
    none for a call of a local function.
- **Kotlin library parameters**: a Kotlin caller reads a compiled Kotlin
  function's name, parameters and parameter names from its metadata,
  which lists neither the extension receiver nor the continuation of the
  JVM signature. A Java caller reads the JVM method.
- **Library parameter names (`REQ-8706`)**: `render::parameters` names a
  library member's parameters from its stub (`MethodParameters`, else
  the `LocalVariableTable`, `SPC-0730`). When the stub names none, it
  reads them from the class's attached source archive
  (`library::source_parameter_names`): the archive the build model
  names, else a `-sources.jar` beside the jar, else the JDK's `src.zip`.
  Source queries use the classpath's reader view and depend on its
  identity. A missing class has no parameter table. A known class
  without matched source has an empty name entry for each stub member. A
  bounded salsa query parses the class's source document once and pairs
  each stub member with the source method or constructor of its name and
  arity. Where several overloads share both, it compares normalized
  erased simple names and explicit Java type qualifiers, unwrapping
  annotations and Kotlin definitely-non-null types and mapping Kotlin
  primitive, array, object and function types to their JVM spelling (a
  stub keeps a type variable's own name, and a varargs parameter is an
  array); a stub read from a descriptor alone, which erases a type
  variable to its bound, matches a type-variable-typed declaration
  instead. A member that no declaration, or more than one, matches keeps
  no names, and a parameter without a name renders as its type: its
  type, never `argN`.
- **LSP encoding (`crates/app/vlie-lsp/src/assist.rs`)**:
- Source overload labels use `<name>(<params>)` when the declaration and
  caller share a language. A parameter that takes any number of
  arguments is written `vararg xs: Int` in Kotlin and `int... xs` in
  Java. Library and cross-language overload labels use the shared
  declaration renderer, including parameter types and return types, with
  documentation from the corresponding method or constructor. Parameter
  byte ranges are recorded as the renderer writes the label.
  `Signature.variadic` says whether the last parameter takes any number
  of arguments, from its declaration's modifiers, its Kotlin metadata or
  its class file's flag (`render::vararg_parameter`).
- Emits parameter labels as `(start, end)` UTF-16 offsets within the
  signature label when `labelOffsetSupport` is negotiated, or substrings
  otherwise. These offsets are independent of document position
  encoding, as specified by LSP `ParameterInformation.label`. The
  converter counts UTF-16 units in parameter order, making one pass over
  the relevant portions of the signature.
- For a client that declares `activeParameterSupport`, each
  `SignatureInformation` has the active parameter of its own overload,
  since a named argument can have another place in each, and the
  top-level `SignatureHelp.active_parameter` is `None`. Any other client
  gets the active overload's at the top level and none in a signature.
  Where `Signature.active_parameter` is `None`, emits
  `ActiveParameter::Null` if the client declares
  `noActiveParameterSupport`, or omits `active_parameter` otherwise
  (`REQ-9878`).

## Failure paths

- Target latency budgets are 100 ms for hover (`REQ-1365`) and 50 ms for
  signature help (`REQ-1366`). `cargo xtask bench lsp` reports hover's
  p50 and p95 with a verdict against both the 100 ms limit (met at 100
  ms or less) and the warm target (met under 50 ms, `REQ-1478`), and the
  nightly release gate enforces both limits (SPC-0830). Error replies
  are counted apart from the latencies.
- Unresolvable offsets, unsupported `DefKind` variants, or non-call
  positions return `None` (`null` in LSP).
- Missing doc comments omit the documentation section without error.
