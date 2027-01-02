---
id: SPC-0300
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-1345,
    REQ-1346,
    REQ-1347,
    REQ-1348,
    REQ-1349,
    REQ-1351,
    REQ-1352,
    REQ-1353,
    REQ-1354,
    REQ-1355,
    REQ-1356,
    REQ-8354,
    REQ-8355,
    REQ-8454,
    REQ-8758,
    REQ-8773,
    REQ-8774,
    REQ-8775,
    REQ-8776,
    REQ-8706,
    REQ-9836,
    REQ-9934,
    REQ-9314,
    REQ-9316,
    REQ-9318,
    REQ-9320,
    REQ-9322,
    REQ-9324,
    REQ-9326,
    REQ-9328,
    REQ-9330,
    REQ-9332,
    REQ-9334,
    REQ-9338,
    REQ-9340,
  ]
---

# Completion engine

## Status

| Aspect            | State                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| ----------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Owning crates     | `crates/ide/vlie-ide-completion/src/completion.rs`, `crates/ide/vlie-ide-completion/src/completion/`, `crates/ide/vlie-ide-source-generation/src/member_stub.rs`, `crates/analysis/vlie-analysis-symbols/src/callables.rs`, `crates/ide/vlie-ide-symbol-search/src/importable.rs`, `crates/ide/vlie-ide-edit/src/imports.rs`, `crates/ide/vlie-ide-symbol-queries/src/usages.rs`, `crates/app/vlie-lsp/src/completion.rs`, `crates/app/vlie-lsp/src/completion/`, `crates/app/vlie-lsp-protocol/src/recency.rs`, `crates/app/vlie-lsp-scheduling/src/superseding.rs`, `crates/app/vlie-lsp-session/src/usages.rs`, `crates/app/vlie-lsp-usage-collection/src/`, `crates/app/vlie-lsp-protocol/src/registration.rs` |
| Provided requests | `textDocument/completion`, `completionItem/resolve`, `textDocument/inlineCompletion` (`REQ-9836`)                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                  |

## Scope

LSP 3.18 wire definitions:
[completion](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_completion),
[inline completion](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#textDocument_inlineCompletion),
[completionItem/resolve](https://microsoft.github.io/language-server-protocol/specifications/lsp/3.18/specification/#completionItem_resolve).

This specification defines context classification, candidate gathering,
expected-type and usage-weighted scoring, import-on-accept edits, inline
completion, and the LSP handlers for `textDocument/completion`,
`completionItem/resolve`, and `textDocument/inlineCompletion`.

LSP framing and client-capability downgrading belong to `SPC-0260` and
`SPC-0262`, documentation rendering belongs to
`vlie_ide_declaration_rendering::hover`, declaration type spelling uses
the shared renderer (`SPC-0310`), with platform markers omitted from
snippet placeholders and nullability ignored when comparing unresolved
written override parameter types, shared usage extraction belongs to
`SPC-0290`, and plugin- or script-contributed completions belong to
`SPC-0330`.

## Boundary

```mermaid
flowchart TD
 LSP["vlie-lsp: textDocument/completion"] --> SVC["vlie_ide_completion::completion (untracked)"]
 SVC --> CST["vlie_parse_queries::queries::full_cst (tracked)"]
 SVC --> HIR["item_tree / owner_ranges / function_body / workspace_types (tracked)"]
 SVC --> CP["classpath_types / classpath_member_types (tracked)"]
 SVC --> STATS["CompletionStats input (from background usages::Collector)"]
 SVC --> OUT["Completions { replace, items, is_incomplete }"]
 OUT --> ENC["vlie-lsp encoding + CapabilityFilter"]
 ENC -. "lazy resolve" .-> RES["vlie-lsp: completionItem/resolve (docs + import_transaction)"]
```

`vlie_ide_completion::completion` exposes three plain (non-Salsa) entry
points:

- `completion(db: &VlieDatabase, file: SourceFile, offset: TextSize) -> Completions`
- `inline_suggestion(found: Completions) -> Option<InlineSuggestion>`
- `override_insertion(db: &dyn Db, file: SourceFile, replace: TextRange, item: &CompletionItem, options: &FormatOptions) -> Option<OverrideInsertion>`

Its public data types are `Completions`, `CompletionItem`,
`CompletionKind`, `InlineSuggestion`, `OverrideInsertion`, and
`MemberStub`. Context filtering, candidate gathering, and ranking live
in protocol-agnostic `vlie-ide-completion` rather than `vlie-lsp`
(`REQ-8751`), so CLI and agent callers receive the same service ranking;
the language server adds session recency on top (see Session recency).
Salsa memoization happens at the underlying inputs and indexes
(`full_cst`, `item_tree`, `owner_ranges`, `function_body`,
`visible_names_in_scope`, `workspace_types`, `classpath_types`,
`classpath_member_types`, and `CompletionStats`).

## Behaviour

### Startup

At `Lexical`, completion returns an empty incomplete list with a
zero-width replacement range and inline completion returns `None`. At
`OpenFilesParsed` and `FullyParsed`, the server answers static requests
from the open CST alone. The list stays incomplete. Comments and strings
suppress suggestions except for Javadoc block tags.

- Imports and member selectors (`.`, `?.`, `::`) offer no speculative
  candidates.
- Type positions offer source types from the file. After `@`, only
  annotation types qualify.
- Plain names include language keywords, top-level declarations, members
  of enclosing classes, and in-scope parameters and locals. Block-local
  declarations stay within their block, and the members of an anonymous
  class within its body.
- The syntax path gathers at most 1,000 prefix matches and returns at
  most 100. Matching statement keywords keep their places at a statement
  start. Inline completion uses the same candidates and tie rule.

The full pipeline below and dynamic completion registration require
`FullSemantic`.

### Context detection

`completion` first classifies the cursor position from the existing CST.
It also uses the syntax around a placeholder inserted at the cursor for
the semantic request (REQ-8758). Within a reparseable Java or Kotlin
body, the incremental reparser splices the body containing the
placeholder into the existing full tree, sharing the other subtrees.
Where the splice declines, cursor recovery parses the whole buffer.
Kotlin script cursor recovery uses the regular Kotlin grammar. If the
recovered parse has more than three errors strictly before the cursor,
recovery parses the prefix with a detached placeholder and a closing
brace. The recovered parse supplies context only. A source range mapper
projects receiver and argument positions back to the original buffer,
whose Salsa inputs, inferred types, and replacement span stay
authoritative.

1. **Cursor-token guard (`cursor_token` and `open_at_end`)**: inspects
   the token holding `offset` first.

- A cursor at a token's start offset is outside that token; a cursor at
  a token's end offset is inside that token only when the token is still
  open. A `LINE_COMMENT` is, and so are the parts of a Kotlin string
  that more of the string follows: `STRING_TEMPLATE_START`,
  `STRING_TEMPLATE_PART` and the `TEMPLATE_ENTRY_END` of a `${}`. A
  comment, a string or a text block is open where the lexer (`lexed`)
  reports that its closing delimiter is missing. So a Kotlin comment is
  open until the comments nested in it and the comment itself are
  closed, while a Java comment ends at the first `*/`, and a Java
  unicode escape closes what the character it stands for closes. A
  character literal the lexer reports a fault in is open unless its text
  ends with an unescaped quote.
- Inside a string literal, character literal, text block, string
  template literal, line comment, or non-doc block comment, completion
  returns an empty list (`REQ-9314`).
- Inside a Java `DOC_COMMENT`, `@` triggers block-tag completion only at
  the start of a line (after indentation/`*` or `/**`), never mid-line
  (such as `mail@`), returning the 16 JDK 25 Javadoc block tags
  (`@author`, `@deprecated`, `@exception`, `@hidden`, `@param`,
  `@provides`, `@return`, `@see`, `@serial`, `@serialData`,
  `@serialField`, `@since`, `@throws`, `@uses`, `@version`, `@spec`)
  filtered by the typed prefix (`REQ-9316`).
- Inside Java documentation, `{@` starts an inline tag anywhere in the
  comment. Completion replaces only the typed name and offers `code`,
  `docRoot`, `index`, `inheritDoc`, `link`, `linkplain`, `literal`,
  `return`, `snippet`, `summary`, `systemProperty`, and `value`.
- Inside a Kotlin `DOC_COMMENT`, `cursor_token` treats the comment as
  plain text and returns an empty list.

1. **Prefix and preceding-token classification**: outside strings and
   comments, `completion` extracts `typed_prefix` (producing the
   `replace` range) from any word token whose start lies before `offset`
   — `IDENT`, alphabetic/underscore keywords (excluding
   operator-punctuated tokens such as `as?` and `non-sealed`), and
   boolean/null literals (`true`, `false`, `null`). Because a trailing
   space moves `offset` past the keyword, `new ` routes to
   `Context::Type` while mid-word member prefixes such as `this.new` or
   `this.for` see `.` as the preceding token and stay in member
   completion. `completion` inspects the significant token immediately
   before `replace.start()` to select an internal `Context`. It skips
   trivia and zero-width recovery nodes, so the `=` before an empty
   initializer still supplies context for expected-type ranking and
   local visibility.

| Context variant                     | Trigger in the existing CST                                                                                                                                                                                                                                                                                                                                                                                                                          |
| ----------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `Members { owner, statics, value }` | After `.` or `?.` when the receiver resolves to a class/interface/enum/record type (including Kotlin primitive types such as `Int` resolving to `kotlin.Int`, `REQ-8773`). `statics` is `Some(true)` after a type name and `Some(false)` after a value expression. `value` is the receiver with its type at the cursor, which extensions are checked against. A Kotlin value whose type is no single class has no `owner`.                           |
| `MemberTypes { owner }`             | Triggered by `type_qualifier` in any `CLASS_TYPE` or `KT_USER_TYPE` position after `.` (such as `void g(Outer.\| p)` or `new Outer.\|`) when the qualifier resolves to a type (`REQ-9322`).                                                                                                                                                                                                                                                          |
| `ArrayMembers`                      | After `.` on an array receiver (`REQ-9326`).                                                                                                                                                                                                                                                                                                                                                                                                         |
| `Untyped`                           | After `.`, `?.`, or `::` whenever `receiver_before` finds no receiver expression or `receiver_class` yields `None` (unknown value type, or array `::` with no `java.lang.Object`); returns an empty list (`REQ-9330`), as does an import after the last name of its path, rather than falling back to `Context::Name`, `Context::Type`, or `java.lang.Object` members, while a package qualifier (`Receiver::Package`) routes to `Context::Package`. |
| `MethodReference { owner, value }`  | After `::` when the qualifier is a type or a value.                                                                                                                                                                                                                                                                                                                                                                                                  |
| `CallableReference`                 | After a Kotlin `::` with no qualifier.                                                                                                                                                                                                                                                                                                                                                                                                               |
| `Annotation`                        | After `@` outside doc comments (`REQ-9320`, `REQ-9332`).                                                                                                                                                                                                                                                                                                                                                                                             |
| `Package { qualifier, types }`      | After `.` outside an import when the qualifier names a package, and, in a type, whenever it names no type. `types` is true in a type and after `new`.                                                                                                                                                                                                                                                                                                |
| `Import { qualifier }`              | Inside an `IMPORT_DECL` or `KT_IMPORT_DIRECTIVE`, after `import`, `static` or a `.`. The directive ends with its `;` or, in Kotlin, with its line unless the path is still open there.                                                                                                                                                                                                                                                               |
| `Type`                              | After `new`, `extends`, `implements`, `throws`, `instanceof`, `is`, `as`, `as?`, or a Kotlin type annotation `:`.                                                                                                                                                                                                                                                                                                                                    |
| `Name`                              | Any other code position.                                                                                                                                                                                                                                                                                                                                                                                                                             |

**Receiver lookup (`receiver_before` and `receiver_class`, `REQ-8758`,
`REQ-8773`)**:

- `receiver_before` selects the last child of the operator's parent
  ending at or before the operator. When the operator is the first
  significant token of an `ERROR` node, `receiver_before` also checks
  the immediately preceding sibling expression (or unterminated
  `EXPR_STMT` expression) in the grandparent when no significant token
  separates it from the operator.
- A receiver in parentheses, `(b).`, is the expression in them.
- `receiver_class` resolves the receiver in this order:
  1. A Kotlin `this@Label` whose label names an enclosing class
     declaration returns that class, before any source map lookup, so an
     inner class's own members never stand for the labeled outer class.
  2. The receiver expression's source-map entry, read through HIR
     accessors in the bodies `cursor_scope::bodies_at` finds, whose
     inferred type or named type gives the receiver.
  3. When the receiver has no source map entry, `completion::unlowered`
     resolves it structurally. Java parses `this` after a dot as
     qualified `this` when the receiver is a name such as `Outer`. After
     an expression such as `this`, `getTimer()`, or `this.box`, the
     following `this` token becomes the selected name (`J01099`), so the
     receiver keeps its inferred type even when the token comes from the
     next line. Recovery can also absorb a receiver into a qualified
     `this`, `super`, class literal, or explicit constructor invocation.
     When lowering keeps that qualifier as text, structural lookup
     recovers the receiver's type from the CST and its enclosing scope.
- The structural lookup by receiver kind:
  - `THIS_EXPR` / `KT_THIS_EXPR`: resolves valid class qualifiers
    (`Outer.this`; invalid qualifiers such as `this.this.` yield `None`)
    and for unqualified `this` the innermost enclosing Kotlin extension
    receiver, anonymous or local class, or declared type
    (`source_type`), with and without a JDK. An anonymous or local class
    is found by the declaration site its creating body records, not by
    the code inside it, so a class body that holds only the incomplete
    `this.` still resolves.
  - `SUPER_EXPR` / `KT_SUPER_EXPR`: resolves explicit Kotlin
    `super<Type>` qualifiers, Java interface qualifiers (`I.super`), or
    the target enclosing class's first supertype via `all_supertypes`.
  - `NAME_EXPR` / `KT_NAME_EXPR`: resolves the name as a variable,
    `NAME_EXPR` with `resolve_name_in_body` and `KT_NAME_EXPR` with
    `resolve_kotlin_variable_in_body`, which takes no function
    (REQ-9716), in the scope of the innermost lowered expression
    covering the receiver, so the names in force there decide: a local,
    a parameter, a captured local, or a field, property or enum constant
    of an enclosing class, the innermost first. A Java pattern variable
    is in force only where its check is statically known to be true
    (`REQ-2544`), so after `if (o instanceof A x) {}` the simple name
    `x` is the field `x`, and after `if (!(o instanceof A x)) return;`
    it is the pattern variable. The value's class comes from the
    binding's inferred type or declared type, or from the member's
    declared type. A name that is a value of unknown type yields `None`
    (`Context::Untyped`); a name that is no value falls through to
    `named_type` (`Receiver::Type`) or `package` (`Receiver::Package`).
  - `FIELD_ACCESS_EXPR` / `KT_DOT_EXPR` / `KT_SAFE_ACCESS_EXPR`
    (`completion::unlowered::chain`): reads the chain one name at a time
    from its first, with no recursion, so a chain of any length
    completes on any stack (`REQ-9889`). The chain's base is `this`,
    `super` or a simple name, read by the rules above. Each further name
    after a value is the field, property or enum constant that the
    value's class or one of its supertypes declares, read with
    `vlie_inference_bodies::member_field_type` as a member of the
    value's type, so the receiver's type arguments replace the type
    variables of the declared type: `box.value.` on a `Box<Timer>`
    offers the members of `Timer`. After a type, a name is a static
    field or else a member type (`named_type`); after a package, it is a
    type or a subpackage. An access on a value that names no such
    member, or any other receiver expression, yields `None`.

### Candidate gathering

Each `Context` gathers candidates from the database:

- **`Members`**: collects members of `owner` (base score `+40`) and its
  supertypes (`+35`), reading `vlie_hir_queries::local_or_anon_members`
  for local classes, Java anonymous classes and Kotlin object
  expressions, and `type_decl` for declared and classpath types, telling
  a method's overloads apart by parameter types, skipping static
  initializers (`REQ-9324`). Two methods with one name are one candidate
  when their parameter types are equal as
  `vlie_inference_bodies::member_parameters` reads them on `owner`,
  which substitutes the supertype arguments `owner` gives, so an
  override of `A<T>.put(T)` in `B<S> extends A<S>` as `put(S)` is one
  candidate while `put(N)` beside the inherited `put(S)` is two; a
  method's own type variables at the same index are equal. Where either
  side's parameter types don't resolve, the written types decide, a type
  variable matching any type. A `Visibility::Private` member is offered
  only where its language lets the cursor reach it: in Java inside the
  top-level class that encloses its declaring class (JLS 6.6.1), and in
  Kotlin inside its declaring class, or for a companion object's member
  inside the companion's containing class. The declaring class of a
  local class, an anonymous class or a Kotlin object expression is found
  by the declaration site its creating body records, so `o.hidden` on
  `val o = object { private fun hidden() {} }` is offered at `this.`
  inside the object and not at `o.` outside it. Protected access also
  uses those actual local or anonymous subtype identities and the
  receiver restrictions of the source language. Their declaration sites
  are read only in the enclosing bodies of the cursor. `statics` keeps
  the static members after a type name and the instance ones after a
  value, in Java and in Kotlin; the name of a Kotlin `object` is a
  value. After a type name (`statics == Some(true)`), accessible member
  types of `owner` join the list (`REQ-9322`). The detail of a method,
  here and in every other context, writes a parameter that takes any
  number of arguments as the language declares it, `int... xs` or
  `vararg xs: Int` (`items::parameter_texts`). A member of a local or an
  anonymous class gains the expected-type points as any other.
- **`MemberTypes`**: collects accessible member types of `owner` and its
  supertypes (`REQ-9322`), enforcing private (same top-level class) and
  package-private (same package) visibility and discovering classpath
  member types via the tracked `classpath_member_types(db)` query
  (excluding anonymous and local `$<digit>` names).
- **`ArrayMembers`**: offers `length`, `clone`, and the instance members
  of `java.lang.Object`, omitting element-type members (`REQ-9326`).
- **`MethodReference`**: takes `members(class, statics: None)` of each
  class of the receiver, as after `.`, adds in Kotlin the extensions on
  the receiver (see Kotlin extensions), and keeps in Java the methods
  (`CompletionKind::Method`) and in Kotlin the functions, properties and
  fields. None has a snippet.
- **`CallableReference`**: offers what a Kotlin `::name` can refer to:
  the local functions in scope, the functions and properties of the
  enclosing classes, and the top-level functions and properties that are
  no extension in the file's package, its imports and
  `TargetPlatform::kotlin_imports`. A local variable has no reference
  and is left out, and nothing here adds an import.
- **`Annotation`**: gathers workspace annotation types and in-scope
  classpath types up front (`REQ-9332`). To avoid loading every
  classpath stub eagerly, unimported classpath types from
  `classpath_types` are checked for annotation kind only during
  post-sort ranking, stopping after `LIMIT` matches or `2 * LIMIT` (200)
  non-annotation drops (`REQ-9320`).
- **`Import`**: offers the next package segment
  (`CompletionKind::Module`) or type under `qualifier` that the typed
  prefix matches, from workspace types, the classpath class index and,
  for member types, `classpath_types` (`REQ-1353`). A workspace type is
  offered only where the file can access it. A type of the unnamed
  package is offered to Kotlin alone, since no Java import names one
  (JLS 7.5).
- **`Package`**: offers the subpackages and types that an import of the
  same qualifier offers, and in Kotlin the package's typealiases,
  functions and properties, or its typealiases alone where a type goes.
  The qualifier names them already, so none carries an import. A type
  gains the expected-type match as in `Type`.
- **`Type`**: in a Kotlin file, the typealiases that the callable index
  finds (below) join the list. It gathers workspace types (same-file
  `+40`, imported `+30`, same-package `+20`, other top-level or nested
  member types as qualified imports `+5` per `REQ-9334`; a type of
  another file only where the file can access it, which the ranking asks
  of a top-level type of another package), classpath types from
  `classpath_types` (excluding JDK internal packages and known Kotlin
  file facades; a candidate from an archive with incomplete facade
  metadata is checked against its selected stub during ranking;
  dollar-bearing binary candidates use the enclosing class's member
  declarations in each archive copy, retaining literal dollars in
  written class names; top-level types of the file's own package score
  `+20` and of an implicit package `+30`, others `+5`; the implicit
  packages are `java.lang` in Java and `TargetPlatform::kotlin_imports`
  in Kotlin; a type whose simple name another named import holds scores
  `+5` and carries its qualified name as the inserted text), and in both
  languages the member types declared or inherited by enclosing classes
  (`enclosing_member_types`, `REQ-9338`, JLS 8.5).
- **`Name`**: combines:

1. Locals and parameters (`+50`) come from the scope in force at the
   cursor. Within the innermost enclosing expression, `cursor_scope`
   restricts the search to the current Java `switch` arm or Kotlin
   `when` entry when present. A Java case pattern is visible in its own
   guard and body. Locals declared directly in a colon-form group remain
   in scope in subsequent groups, even an empty final group. Before the
   next node, completion uses the scope before that node opens its own
   scopes. A Java cursor before a declarator's binding name cannot see
   that binding, including when its initializer is the next HIR node. A
   Kotlin lambda's trailing blank or comment gap stays in the lambda
   body scope until its closing brace, or the end of the file when the
   brace is missing. A declaration with an empty initializer does not
   introduce its own binding in the gap after `=`. After the last node,
   it exits scopes confined to that construct and includes declarations
   and pattern introductions that remain in force, including every bound
   component of a completed Kotlin destructuring declaration. For equal
   source ranges, both the next node and the last node use the outermost
   scope, since a statement that closes a block records the scope
   outside it. A body or a block without its closing brace holds all
   blanks and comments up to the end of the file, as does the class
   around it (`cursor_scope::unclosed_around`). The body in force is
   found without lowering unrelated bodies: `cursor_scope::bodies_at`
   reads the file's declaration ranges from the tracked
   `owner_ranges(db, file)` in `vlie-analysis-symbols::body_owners`
   (`lru = 128`, sized by `vlie_analysis::set_memo_capacity`), whose
   entries are the top-level functions, members, Kotlin class
   initialization steps (each initializer and `init` block, addressed by
   `FunctionLoc::class_init`), annotation bodies of the file, and the
   file-scope executable statement body of a Kotlin script, sorted by
   start. It takes the innermost syntax ancestor of the cursor whose
   range is a body's declaration range and, in Java, descends into the
   member of a local or anonymous class holding the cursor. A Kotlin
   class initialization body answers only within a property initializer
   or `init` block, or right after an `=`.
   `vlie_resolve::visible_names_at` enumerates that scope's value names
   using `vlie_inference_bodies::InferredFacts`, including the locals a
   local or anonymous class captures. Value-namespace scopes outside
   local or anonymous classes with no enclosing conditional Java pattern
   introduction read the per-scope `visible_names_in_scope` Salsa memo;
   scopes inside a local or anonymous class or under a conditional Java
   pattern introduction evaluate directly with `InferredFacts` so
   completion observes pattern bindings introduced after enhanced
   switches and inherited fields of qualified anonymous classes without
   putting `visible_names_in_scope` on a query cycle. Completion omits
   synthetic bindings without a source name, declarations at or after
   the cursor, and locals inside their own initializer
   (`still_declaring`, `REQ-9328`), except a Kotlin local function,
   which is visible in its own body. A Kotlin primary-constructor
   parameter, offered in the class's property initializers and `init`
   blocks, completes as a parameter. In a Kotlin extension function, the
   members of the extension receiver that a bare name reaches there are
   offered as members.
2. In Kotlin, the members of each implicit lambda receiver in force
   (`completion::implicit`), innermost first, `-5` per level. The
   receivers are those inference gave the function literals around the
   cursor (`InferenceResult::lambda_receiver`), including the literals
   around the class whose member the cursor's body is. A receiver whose
   class shares a `@DslMarker` annotation with a nearer lambda receiver
   is hidden, as are the members of an enclosing class that shares one.
   A receiver whose type is a type parameter offers the members of its
   bounds. A nullable receiver offers no member, since a bare name can't
   reach one. A local hides a property or field of its name. A
   configured Kotlin DataFrame compiler plugin supplies schema
   properties for each typed receiver. Their completion details give the
   substituted element or column type, and accepting a property requires
   no import. An ordinary member or a nearer local hides a generated
   property of the same name. The same candidates are available after a
   non-null explicit value receiver or a safe-call qualifier. A nullable
   receiver does not offer a generated column after an ordinary dot.
3. Members of enclosing classes (innermost first, `-5` per nesting
   level).
4. All `Type` candidates (including `enclosing_member_types` in both
   languages).
5. In Kotlin, the top-level functions, properties and typealiases of the
   callable index (`completion::top_level`, `SPC-0270`) whose name the
   typed prefix matches, from the workspace and the classpath, as far as
   the file's compilation reads and may refer to them. Extensions are
   offered for the implicit lambda receivers only, under their own name
   or an import alias: those on the receiver's class, a supertype or
   `Any` that also take the receiver by its type arguments, bounds and
   nullability (`vlie_inference_bodies::extensions_accepting`, the check
   member completion uses). Every receiver in force is asked, so an
   outer one can take an extension that an inner one of the same class
   can't. A typealias has its own `CompletionKind::TypeAlias`, which the
   LSP sends as a class: the classpath's nameability check and the
   deduplication never take it for a class of the same qualified name.
6. `JAVA_KEYWORDS` or `KOTLIN_KEYWORDS` (base score `0`).

Only a type whose name the typed prefix matches becomes a candidate. The
classpath types are ranked by name before any item is made
(`completion::library_types`). An item is made for each type the file
names without an import, each type `CompletionStats` counts a use of,
the expected type of a `Type` context, and the best `GATHERED` (1,000)
of the others by name match and then name. No other bonus applies to
those others, so the list equals the one that ranking an item per type
gives.

A top-level declaration of the file's own package (`+20`), or one that a
named, star or default import brings in (`+30`), needs no import. Any
other carries the import of its qualified name (`+5`), or, where another
named import holds the simple name, inserts the qualified name, in the
text and in the snippet alike, a segment that is no identifier in
backticks. An extension that only a qualified name could reach isn't
offered. A type or a declaration imported under an alias is offered by
the alias alone. An extension that needs no import is a `Member`
candidate (`+35`).

The overloads of one top-level name in one package are one item. An item
starts with the declaration's qualified name alone, and the ranking
reads the signature, snippet, location and deprecation of the items it
walks to fill the list, because reading them decodes class files. A
function's detail is its signature and package, with the number of
further overloads, and several overloads insert `name($0)`. The
deprecation penalty and the usage points of these items apply once they
are read, and the list is sorted again.

Names in a Kotlin string template, `${…}` or `$name`, are expression
positions like any other; only the literal text of a string offers
nothing.

Each `Name` candidate belongs to one locality group, which the ranking
places before every candidate of a farther group (`REQ-8775`):

| Group    | Members                                                                                                                                                                                                                                                                                   | Band    |
| -------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------- |
| `Scope`  | Locals and parameters in scope, and keywords the typed prefix starts                                                                                                                                                                                                                      | `+3000` |
| `Member` | Members of enclosing classes and of implicit lambda receivers, the extensions of those lambda receivers that need no import, the extension receiver's members, the member types that enclosing classes declare or inherit, and every keyword while no prefix is typed                     | `+2000` |
| `Near`   | Types and top-level declarations the file names without an import: its own, its package's (workspace and classpath), the imported ones, and the implicit ones (`java.lang` in Java; `kotlin`, `kotlin.collections`, `kotlin.text` and the other Kotlin default-import packages in Kotlin) | `+1000` |
| `Remote` | Types and top-level declarations that carry an import, or that carry the qualified name because a named import holds the same simple name (an implicit or same-package type that import shadows included), and keywords that match only by scattered letters of a typed prefix            | `0`     |

The band is added to the candidate's score, so the group decides the
order whatever the expected-type, usage, depth, deprecation and
name-match points the candidate gains inside it, and the order survives
where a caller sorts the list by score again. The other contexts add no
band.

A keyword carries base score `0` and gains its group's band, so a
keyword the typed prefix starts leads the list, one at an empty prefix
ranks with the members (below the locals, ordered with them by the
expected type), and one that only matches by scattered letters ranks
with the remote types.

A statement starts after a block's or a Kotlin lambda's `{`, a case
label, the arrow of a `when` entry or of a lambda, a statement header's
`)`, `else` or `do`, and after a statement of a block that ends there,
with `;` or `}` in Java and with a line break in Kotlin. At a statement
start (`statement_start`), matching `JAVA_STATEMENT_KEYWORDS` or
`KOTLIN_STATEMENT_KEYWORDS` are partitioned ahead of the `LIMIT = 100`
cap without boosting their score and then re-sorted among the remaining
`LIMIT - required.len` items so classpath types cannot push them out
(`REQ-9318`).

### Kotlin extensions

In a Kotlin file, the top-level extension functions and properties that
take the receiver join its members (`REQ-1352`): after `value.`,
`value?.` and `::`, and after a type name that is a value, the
extensions on its companion object or on the object it names. `super`
takes none. A Java file is offered none.

- **Receiver type**: the type inference records for the receiver
  expression, so a smart cast in force at the cursor gives the narrowed
  type. A receiver with no inferred type is its class with star
  projections. Extensions are checked against the type itself, whether
  or not it is a class: a class type, a primitive, `Unit`, an integer
  literal, a type parameter, a function type or an intersection.
- **Members of a type that is no class**: `.`, `?.` and `::` offer the
  members of each class `member_classes` reads from the type: each class
  a cast intersects, the classes that transitively bound a type
  parameter or a captured wildcard's upper bound, and `Any` for an
  unbounded parameter. The bound walk visits each type once, without an
  arbitrary depth cutoff, so cyclic malformed bounds terminate and long
  acyclic chains still supply their classes. It also reads the Kotlin
  class of a primitive, of `Unit` or of an integer literal, and `Any`
  for a function type. Flexible receivers use their lower type,
  consistent with member lookup during inference. A Java intersection
  cast offers the members of each of its classes too.
- **Candidates**: `kotlin_callables` with `CallableLookup::Receiver`
  (`SPC-0270`), which reads the receiver's class, its supertypes and
  `Any`, from the workspace and the classpath. Only names the typed
  prefix matches go on.
- **Applicability**: `vlie_inference_bodies::extensions_accepting`
  solves each declared receiver against the receiver type, with type
  parameters, bounds, type arguments and nullability, as a call does.
  The selector after `?.` sees the receiver's non-null type, so
  applicable extensions taking non-null and nullable receivers are
  offered. After an ordinary dot, a nullable receiver takes only an
  extension whose receiver admits `null`: a nullable type or a type
  parameter whose bounds allow it (`REQ-1352`). Members of the
  receiver's class are offered either way.
- **Names and imports**: an extension of the file's package, of a named
  or star import or of an implicit package needs no import, and an
  import alias is offered under the alias. Any other carries the import
  of its qualified name. A clash of simple names adds no qualified call,
  since an extension can't be called by one.
- **One item per signature**: an extension with the signature detail of
  a member of the same name is hidden by the member. Of the others with
  one label, kind, import and value parameter types, the first is kept,
  the one on the nearest receiver class, so overloads stay apart.
- **Item**: the Kotlin signature without the receiver as detail, a
  snippet for a function's value parameters, and
  `CompletionKind::Function` or `Property`.

### Override stubs

In a class body, completion offers each inherited member the class can
override and doesn't declare yet (`REQ-8774`). The class is a declared,
local or anonymous class, an enum constant's body or a Kotlin object
expression. The position is read from the body's tokens since its last
member, so a half-written declaration that parses as something else
still counts. The text of a string and a name spelled as a modifier,
such as the value in `val x = actual`, are part of the member before.

- **Kotlin**: the cursor follows `override`, with any other modifiers
  around it, and optionally `fun`, `val` or `var`, which limit the list
  to functions, `val` properties, or properties of either mutability.
  `var` may override an inherited `val` as well as a `var`, and the stub
  declares a `var`; `val` overrides only a `val`. The list holds the
  stubs alone, plus the keywords `fun`, `val` and `var` while none is
  written.
- **Java**: the cursor starts a member, after only annotations and
  modifiers. `static`, `private`, `abstract` and `native` rule an
  override out, and an enum body takes one only after the `;` that ends
  its constants. The stubs join the other candidates in the `Member`
  locality group and stand in for a method candidate of the same name.

Methods come from `vlie_inference_bodies::inherited_method_closure`, so
private members, static interface methods and package-private members of
another package are absent, and Kotlin properties from the closure's
types. Two methods are one when their names and parameter erasures as
members of the class agree, with a Kotlin class and the JVM class it is
taken as one; the most derived declaration wins. A `final` or `static`
member is left out, and so are `equals`, `hashCode` and `toString` in an
interface of either language, which may not implement them. A Kotlin
declaration also needs `open`, `abstract`, `override` or an interface
owner when a Kotlin file reads it, and of `java.lang.Object` a Kotlin
file takes only `equals`, `hashCode` and `toString`. It takes no
accessor of a compiled Kotlin property, which it overrides as the
property.

A Kotlin file overrides the methods of a Java class that a Kotlin type
stands for, and of its subclasses, as that type declares them:
`Collection.size()` as the property `size`, `Map.keySet()` as `keys`,
`List.remove(int)` as `removeAt`, `Collection.remove(Object)` as
`remove(element: E)`, and `iterator()` with a `MutableIterator`. The
match goes by the usage keys of the two members (`SPC-0270`). A Java
class that narrows the result to another class keeps its own result
type, as `ConcurrentSkipListMap.keySet()` its `NavigableSet`. Such a
property isn't offered after `fun`, and a member that the class already
overrides with Kotlin's parameter types isn't offered again.

An item's label is the member's name, its `detail` the signature it
declares and its `symbol` the overridden member. An abstract member
scores `+45`, any other `+40`.

`member_stub` renders every generated member declaration:

- The declaring type's parameters take the arguments the class gives
  them. A class name the file doesn't read by its simple name is written
  qualified, so accepting adds no import; Kotlin quotes a package
  segment that is a keyword. A type parameter of the method whose name
  one of those arguments uses gets a new name, as `T2`. An unwritten
  Kotlin result type is the inferred one, and a member whose inferred
  type no declaration can write is not offered.
- A Kotlin override of a Java signature writes the Kotlin class of each
  mapped Java one: `Any`, `Int?`, `Map.Entry`, and `IntArray` for
  `int[]`. A raw type takes `*` arguments. A wildcard that opposes the
  variance of the Kotlin parameter becomes `*`, except that a collection
  with a `? super` element is the mutable one,
  `MutableCollection<in T>`. The parameter of a Java `equals(Object)` is
  `Any?`, or `kotlin.Any?` where the file gives the name `Any` to
  another class. A type is nullable where an annotation says so, as
  `String?` for `@Nullable String`, and otherwise non-null, except that
  the wrapper class of a primitive is nullable unless it is known to be
  non-null: `Int?` for `Integer` and `Int` for `@NotNull Integer`. In a
  `@NullMarked` scope (`vlie_inference_bodies::java_null_marked`) every
  unannotated type is known to be, type arguments included, and a type
  parameter bounded by `Object` is written `<T : Any>`. A class file's
  annotation on a type argument or a bound is not read.
- An override of a compiled Kotlin member reads the metadata in Kotlin
  and the JVM signature in Java. Java writes a `vararg` parameter that
  isn't the last as an array, and gives a parameter whose name it
  reserves another one, as `defaultValue`. It overrides an `internal`
  member by its JVM name, `f$core` in the module `core`, or by its
  Kotlin name where the compilation has no module name. A member whose
  JVM name Java can't write, such as a function with a value class
  parameter, is not offered.
- A member inherited from a raw supertype has its erased signature (JLS
  4.8).
- What a declaration leaves out is decided by the class a type names,
  not by its spelling: the result `kotlin.Unit`, a bound `kotlin.Any?`,
  and in Java a lone bound `java.lang.Object`. A class of the project
  named `Unit`, `Any` or `Object` is written. Java writes `void` for a
  Kotlin function whose inferred result is `Unit`.
- Java writes `@Override` unless it is already there
  (`@java.lang.Override` when another type binds the name), keeps a
  written wider visibility, writes `default` in an interface and repeats
  the `throws` clause.
- Kotlin writes `override`, keeps `protected`, `internal`, `suspend` and
  a written `public` that widens the inherited visibility, writes the
  context parameters and the receiver of a function or property, and
  moves the bounds of a multiply bounded type parameter to a `where`
  clause.
- A qualified generic type keeps the type arguments of its enclosing
  classes. Types are rewritten down to 32 levels of nesting; deeper ones
  stand as declared.
- The body calls `super` where there is a class implementation to call,
  and otherwise throws: `UnsupportedOperationException` in Java, and in
  Kotlin the standard library's not-implemented error.

The stub replaces the typed prefix, and `CompletionItem::remove` deletes
the written modifiers and `fun`, `val` or `var`, which the stub repeats
as needed; annotations stay, and comments among the deleted modifiers
move above the declaration. `override_insertion` lays the stub out with
the file's indentation settings and normalizes its text through the
generated-edit path (`normalize_generated_edit`). Continuation lines are
relative to the first, and the server sends
`insertTextMode: adjustIndentation`. A snippet-capable client gets the
same normalized text with the body's statement as the selected tab stop.
Inline completion never suggests a stub.

### Named arguments

At the start of an argument of a Kotlin call, after `(` or `,`,
completion offers `name =` for each parameter the argument can name,
inserting `name = `, or the name alone before an existing `=`. The
overloads are those signature help lists (`SPC-0310`); a Java method
qualifies with the names of the Kotlin function it overrides, since no
other parameter of Java can be named.
`vlie_inference_bodies::kotlin_nameable_parameters` decides for each
overload:

- The other arguments, those after the cursor and a trailing lambda
  included, bind to parameters as `vlie_def::map_kotlin_call_args` binds
  them, without requiring the parameters still missing. A name is left
  out when its parameter is already bound, `vararg` elements included,
  or when naming it would leave a later positional argument nowhere to
  go.
- The bound arguments must be applicable to their parameters, as the
  shared call selection decides. A parameter whose type mentions a type
  variable accepts any argument.

The items are `CompletionKind::Parameter` items in the `Scope` locality
group with base score `+70`.

### Postfix templates

After `.` on a Kotlin value expression (`Members` with
`statics == Some(false)`; not `?.`, not a type name, not Java),
completion offers seven `CompletionKind::Snippet` items after the
members (`REQ-9340`). Each replaces the typed prefix with the template
text, and `CompletionItem::remove` records the receiver expression and
the dot, which end where the prefix starts and which accepting the item
also deletes, so the text edit stays on the cursor's line however many
lines the receiver spans. The receiver's text is the expression written
before the dot, ending on the dot's line. `super` is no expression, so
it gets no template.

| Label    | Offered for                                                                                                | Snippet                                        |
| -------- | ---------------------------------------------------------------------------------------------------------- | ---------------------------------------------- |
| `let`    | any expression                                                                                             | `expr.let { $0 }`                              |
| `also`   | any expression                                                                                             | `expr.also { $0 }`                             |
| `apply`  | any expression                                                                                             | `expr.apply { $0 }`                            |
| `if`     | a `kotlin.Boolean` that is not nullable                                                                    | `if (expr) {` newline, `$0`, `}`               |
| `for`    | a non-nullable value that Kotlin's `for` can loop over, as `vlie_inference_bodies::for_loop_takes` decides | `for (${1:item} in expr) {` newline, `$0`, `}` |
| `val`    | any expression                                                                                             | `val ${1:name} = expr$0`                       |
| `return` | any expression                                                                                             | `return expr$0`                                |

`for_loop_takes` looks up the functions of the loop as the convention
diagnostics do (`SPC-1690`): `iterator()` on each class that the type at
the cursor gives the value members of, a smart cast's and a type
parameter's bounds included, and `hasNext()` and `next()` on its result.
An array needs no lookup. Each function has to be a member or an
extension in scope that takes no argument and is an operator, by its
modifier, by a function it overrides or as a Java method, and
`hasNext()` has to give a `Boolean` known not to be null, which a Java
method's boxed `Boolean` without an annotation isn't. A nullable result
of `iterator()` needs extensions that take `null`. As kotlinc does, the
lookup accepts a member whatever its visibility.

The receiver text escapes `\`, `$` and `}` as snippet text. A client
without snippet support receives the same text with no tab stops in
`insert`. The typed prefix keeps the templates `name_score` matches. The
items score from `-1000` downward, below every member score, join the
reserved items, with the statement keywords at a statement start, so the
`LIMIT` cut keeps them, and are skipped by `inline_suggestion`, because
inline text replaces only the typed prefix. The receiver's nullability
comes from its inferred type; a receiver with no inferred type counts as
nullable, so it gets neither `if` nor `for`.

### Expected type and scoring

`expected_type` uses the surrounding syntax and the requesting file’s
class view.

- A thrown expression expects `Throwable`, `kotlin.Throwable` in Kotlin.
- `if`, `while`, and `do-while` conditions, between the parentheses of
  the statement, and operands of `!`, `&&`, and `||` expect a boolean,
  `kotlin.Boolean` in Kotlin.
- A return expression uses the declared result type of its enclosing
  method or function. One in a lambda, an anonymous function or a
  property accessor expects nothing.
- Initializers use the declaration’s type annotation. An assignment uses
  the inferred or declared type of its left operand, for the value on
  its right alone.
- An argument uses, by the matching of signature help
  (`signature::argument_type_ref`), the parameter type of the resolved
  method or constructor, a named Kotlin argument the parameter of that
  name. Each argument of a variable number of them uses the element
  type.
- The operands of a comparison, an index, and the body of a lambda or of
  a statement expect nothing from the expression around them. A branch
  of a Kotlin `if` expects what the `if` does.

The service resolves written types in their declaring scope and reads
inferred binding types for locals. `type_match` uses `SubtypeChecker`
for Java assignment conversions and Kotlin subtyping. A compatible value
gains `+100`. Type positions compare workspace types semantically and
classpath types by their archive-qualified identity, keeping broad
classpath searches lazy. Unresolved types receive no bonus.

A Kotlin member or extension that writes no type, a property or a
function with an expression body, gains the points by its inferred type
(`expression_types::inferred_member_type`), also when Java reads it. Its
type is inferred only where a type is expected and only for the items
the ranking walks to fill the list, at most `LIMIT + 1` a request,
because it needs the member's body. The list is then sorted again. A
member ranked below those items keeps its place, and the list is
`is_incomplete`, so the next typed letter asks again.

Gathering never excludes candidates by expected type; within a locality
group wrong-type candidates stay in the list ranked below matches,
because telling the type of every candidate during gathering would add
latency to every gather call (distinct from `TypeRef` bounds filtering).

Every gathered candidate is filtered by `name_score` and scored as the
sum of its locality band (`Name` context only, see above) and:

| Factor                                                 | Points                                     |
| ------------------------------------------------------ | ------------------------------------------ |
| Exact prefix match                                     | `+30`                                      |
| Case-sensitive prefix match                            | `+22`                                      |
| Case-insensitive prefix match                          | `+20`                                      |
| Camel-case match                                       | `+10`                                      |
| Fuzzy subsequence match                                | `+5`                                       |
| Local variable or parameter                            | `+50`                                      |
| Member of receiver / own class / same-file type        | `+40`                                      |
| Inherited member                                       | `+35`                                      |
| Imported or implicit (`java.lang` / `kotlin`) name     | `+30`                                      |
| Same-package type or top-level declaration             | `+20`                                      |
| Type or declaration requiring an import (or FQN)       | `+5`                                       |
| Extension of a lambda receiver that needs no import    | `+35`                                      |
| Extension in scope, or declared by the project         | `+30` less the name's length, at most `20` |
| Library extension requiring an import                  | `+5`                                       |
| Top-level function or property after a bare `::`       | `+30`                                      |
| Keyword                                                | `0`                                        |
| Expected-type match (class, primitive, or `Throwable`) | `+100`                                     |
| Project usage count `n`                                | `min(25, round(8 * ln(1 + n)))`            |
| `java.lang.Object` / `kotlin.Any` member               | `-30`                                      |
| `@Deprecated` / `@kotlin.Deprecated`                   | `-50`                                      |

Results sort by score descending with alphabetical tie-breaking on
`label`. A receiver can have more extensions than a list holds, so the
name's length puts a base operation such as `map` ahead of its longer
variants, and the project's own extensions ahead of library ones that
need an import. Candidates are distinct by label, kind, detail and
import. The list keeps the best `GATHERED = 1,000` distinct candidates
by that order, whatever order they were gathered in, and truncates to
`LIMIT = 100` (`REQ-1347`). Matching statement keywords stay in both
cuts. `is_incomplete` is `true` whenever truncation occurs or an
annotation scan exhausts its drop budget.

### Project usage statistics

Completion boosts symbols frequently used in the workspace without
collecting external telemetry:

- `UsageIndex` stores each file’s resolved non-local references in the
  `usage` table under its path in the worktree, compilation identity if
  present, and content hash. Each archived `FileUsages` carries the
  stamp of the declarations it was resolved under (`SPC-0270`).
- `vlie_ide_symbol_queries::usages::usage_counts_for` reads matching
  archives in place and calls `file_usages` for missing or stale lists
  only for files admitted by its caller. Background collection admits
  open document views; counts from unopened files with missing or stale
  archives are omitted. It counts each logical path once, leaves out the
  operators that call a function without writing its name, and builds
  three maps keyed by `SymbolId::index_key` (`SPC-0270`), sharing
  library member counts across archives holding the same usage identity.
- `by_receiver`: member uses grouped by receiver class (or enclosing
  class for unqualified calls)
- `by_expected`: symbols used as arguments or local initializers grouped
  by declared expected class
- `overall`: total uses across all contexts
- The LSP `Collector` runs aggregation on a background snapshot after
  indexing, document opens and closes, and saves. Aggregation stops
  between files once an edit cancels its revision. Document edits
  schedule collection once edits pause. It writes missing entries for
  all seven content indexes and missing or stale usage lists for saved
  open files in batches (`SPC-0175`). Each folder's store tracks its
  live files and compilation views in insertion order, with an indexed
  membership lookup. A disk change, discovery, or document close removes
  a retired ID from every covering store when the database no longer
  holds it and no editor overlay owns it. A recreated file reenters at
  the end of the order, while surviving files retain their order. The
  main loop drops counts of a revision that no longer stands and
  collects again (`SPC-0260`). Else it refreshes changed persisted
  handles and installs the `CompletionStats` Salsa input when counts
  change. An unchanged collection completes without a database mutation
  or refresh. Resolving an open Kotlin body can read inferred types from
  closed declarations (`SPC-0470`).
- During scoring, a candidate uses the first applicable count
  (`by_receiver` in member access, else `by_expected`, else `overall`)
  and receives `min(25, round(8 * ln(1 + count)))` points. Until the
  first collection completes, `CompletionStats` is empty and completion
  ranks without usage boosts.

### Import on accept, LSP encoding, and `completionItem/resolve`

- **Registration (`crates/app/vlie-lsp-protocol/src/registration.rs`)**:
  `textDocument/completion` registers at
  `AvailabilityLevel::FullSemantic` with
  `triggerCharacters: [".", ":", "@"]` and `resolveProvider: true`.
  Library documents return `null`.
- **Single complete response**: `textDocument/completion` always returns
  one complete `CompletionList` per request rather than streaming via
  `partialResultToken`, because progressive completion is not
  universally supported by LSP clients and adds significant complexity;
  the 50 ms p95 budget (`REQ-1345`) applies to the full response.
- **Import placement and clashes (`Imports::offer`,
  `vlie_ide_edit::imports::ImportBlock`)**:
- If another named import already binds the same simple name,
  `Imports::offer` emits no import and sets `insert` to the fully
  qualified name at the call site (`REQ-1349`). Kotlin writes a segment
  that is no identifier in backticks, in the import too.
- `importable::package_is_importable` says whether an import can name a
  declaration of a package, for completion and the import fix alike: no
  Java import names a type of the unnamed package or a member of one
  (JLS 7.5.1). A Java file of a named package is therefore offered none,
  and a file of the unnamed package needs no import for one.
- Classpath nameability and every enclosing or nested class visibility
  check resolve through the requesting file's compilation view,
  including Kotlin internal declarations and friend compilations.
- Otherwise, `import` holds the FQN and `import_transaction` inserts it
  through `ImportBlock`: Java places single-type imports in path order
  after module imports and, by default, before static imports (after
  them under `static_imports = "first"`), or after the package
  declaration / file header (`REQ-9934`); Kotlin inserts alphabetically
  in the import block, and an unaliased import goes before the trailing
  alias section under `alias_imports = "last"` (`REQ-1351`, `REQ-3313`).
- **Lazy vs. eager `additionalTextEdits`**:
- When the client advertises `completionItem.resolveSupport.properties`
  containing `"additionalTextEdits"`, `textDocument/completion` omits
  `additionalTextEdits` and attaches `ResolveData.import`, letting
  `completionItem/resolve` compute the `ImportBlock` edit on demand. A
  refused import transaction returns a request error. An import that is
  already present needs no additional edit.
- `import_transaction` takes the file's resolved `FormatOptions`, which
  `vlie-lsp` resolves on the request worker for
  `textDocument/completion` and `completionItem/resolve` (`REQ-3313`).
- For clients without that capability, `textDocument/completion`
  computes `import_transaction` eagerly and drops any candidate whose
  transaction fails.
- Deferring `additionalTextEdits` to `completionItem/resolve` avoids
  computing `import_transaction` eagerly for thousands of unimported
  candidates, which would dominate the 50 ms completion budget.
- **Snippets and documentation**:
- Each item replaces the `replace` range via `TextEdit`; a postfix
  template also deletes its `remove` range through an additional edit,
  and its filter text stays its label. When the client advertises
  `snippetSupport`, `method_snippet` emits one named tab stop per
  parameter plus a trailing `$0` (`name(${1:param1}, ${2:param2})$0` or
  `name`), satisfying `REQ-8776`. A tab stop reads the parameter's name,
  and a parameter no name is known for reads its type
  (`Gauge.builder(${1:String}, ${2:T}, ${3:ToDoubleFunction<T>})`),
  never `argN` (`REQ-8706`). A library member's names come from the
  class file, else from the attached source archive, as `SPC-0310`
  describes.
- A stub's continuation lines are relative when the client supports
  `AdjustIndentation` or declares it as its default insertion mode.
  Otherwise the server inserts the existing line indentation into each
  continuation line and omits the mode, so applying literal text
  produces the same declaration.
- `completionItem/resolve` renders documentation lazily from
  `ResolveData`: by `SymbolId` for types and members (valid across
  document edits and resolved in the archive view named by the symbol),
  or by declaration offset for locals only when the document's content
  hash still matches. A resolve response preserves documentation and
  additional edits already present in the incoming item. Additional
  edits must not overlap the main edit, including insertions at the same
  position. An eager candidate with an overlapping edit is omitted. If a
  lazy import's edit overlaps the incoming item's text edit, including
  either the insert or replacement range of an `InsertReplaceEdit`,
  resolve returns `ContentModified`, so the client requests a fresh
  completion list. Both ranges are normalized before the overlap check.
- **Capability downgrading**: both `textDocument/completion` and
  `completionItem/resolve` pass through `CapabilityFilter::apply`. A
  deprecated candidate carries the deprecated flag for a legacy client
  that supports it, a deprecated tag for a client that supports tags,
  and neither field when neither capability is declared.

### Session recency

`ServerState` holds a session-scoped list of the symbols the user
accepted (`crates/app/vlie-lsp-protocol/src/recency.rs`), most recent
first, keyed by the owned `SymbolId` and bounded to 200 entries;
accepting a symbol already listed moves it to the front, and the oldest
entry beyond 200 is evicted. It is not a Salsa input: accepting writes
nothing to `VlieDatabase`, so no revision passes and no memoized query
is invalidated (`REQ-1348`). The list is not persisted across server
restarts.

Each `textDocument/completion` request copies the list's boosts before
it runs. After `vlie_ide_completion::completion` has scored and capped
its list, the handler adds `ceil(25 * (200 - rank) / 200)` (rank 0 the
most recent, so every listed symbol gains at least 1) to the score of
each item whose `symbol` is listed, and sorts the items again by score,
then label, before it assigns `sortText`. An item with a `symbol`
carries the command `vlie.completion.accepted` with that `SymbolId` as
its one argument; the client runs it through `workspace/executeCommand`
when the user accepts the item, and the server records the symbol. A
missing or malformed argument is refused with `InvalidParams`. Items
without a `symbol`, such as locals and keywords, carry no command and
get no boost.

### Inline completion

`textDocument/inlineCompletion` registers at
`AvailabilityLevel::FullSemantic`. The handler re-ranks
`vlie_ide_completion::completion` with the session recency boosts and
picks its suggestion through `vlie_ide_completion::inline_suggestion`,
so after an accept it suggests the candidate `textDocument/completion`
ranks first (`REQ-9836`). Inline completion reuses completion's
top-ranked candidate rather than a statistical multi-token model because
guessed suggestions would violate Vlie's zero-false-positive guarantee.
It returns the first-ranked candidate from `completion`, skipping
postfix templates because inline text replaces only the typed prefix, as
inline text over `replace`, and returns `None` when:

- no prefix has been typed (`replace` is empty),
- only postfix templates match,
- the top two candidates tie in score, where a candidate's locality band
  is part of its score,
- the top candidate requires an import (`item.import.is_some`), or
- a selected completion is provided and the suggestion does not extend
  its text over exactly the selected completion's replacement range.

## Failure paths

- Expected unresolvable contexts (unknown receivers, unsupported syntax
  positions, or unreadable positions) return an empty completion list. A
  panic inside `completion` is logged and answers an empty, incomplete
  list instead of an LSP `InternalError`; a `salsa::Cancelled` still
  unwinds and cancels the request.
- A newer `textDocument/completion` for the same document supersedes the
  earlier request (`REQ-1355`). Closing the document or sending
  `$/cancelRequest` also stops it. The executor answers
  `-32800 RequestCancelled`, releases any unclaimed snapshot, stops
  waiting for reruns and signals the worker to stop before further
  completion or eager import work. Completions in other documents and
  other methods on the same document are independent.
- A document edit alone reruns the cancelled completion on the updated
  snapshot (`REQ-9818`). The same rule applies when the snapshot
  mutation guard sheds a queued run during an edit (`REQ-8796`,
  `SPC-0260`). Internal changes that invalidate a completion produce
  `-32801 ContentModified`.
