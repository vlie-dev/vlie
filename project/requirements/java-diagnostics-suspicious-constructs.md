---
artifact: requirements
topic: java-diagnostics-suspicious-constructs
revised: 2026-12-27
---

# Java Diagnostics Suspicious Constructs requirements

## REQ-5300

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- elaborates: [REQ-9720]

When a `synchronized` statement's lock expression has the static type of
a class marked value-based with `@jdk.internal.ValueBased`, whether in
its class file or on its source declaration, type inference MUST report
the warning J32001 SynchronizedOnValueBasedClass at the `synchronized`
keyword, in javac's lint category `identity`, on by default, because
javac 25 sets the `VALUE_BASED` flag for both class-file and source
annotations and `Attr.visitSynchronized` reports
`compiler.warn.attempt.to.synchronize.on.instance.of.value.based.class`
there (JLS 14.19).

## REQ-5301

- class: functional
- status: approved
- revised: 2026-11-14
- verification: behavioural
- elaborates: [REQ-9720]
- tests: [tests/crates/vlie-analysis-hir-java-tests/tests/it/divzero.rs]

When an integral `/`, `%`, `/=` or `%=` has a divisor that is a constant
expression equal to zero, type inference MUST report the warning J32002
DivisionByConstantZero at the divisor, in javac's lint category
`divzero`, off by default, because javac 25 reports
`compiler.warn.div.zero` there under `-Xlint:divzero` (JLS 15.17.2,
15.17.3).

## REQ-5302

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/32-suspicious-construct-warnings/ExplicitCloseOfTryResource.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/ExplicitCloseOfTryResource_after_failed_parse.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/ExplicitCloseOfTryResource_negative.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/ExplicitCloseOfTryResource_nested.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/ExplicitCloseOfTryResource_non_closeable_negative.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/ExplicitCloseOfTryResource_shadowed_negative.java]

When a zero-argument `close()` call has a receiver that resolves to a
resource declared by an enclosing try-with-resources statement and its
resolved method overrides `java.lang.AutoCloseable.close()`, flow
analysis MUST report the warning J32003 ExplicitCloseOfTryResource at
`.close`, in javac's lint category `try`, off by default, because javac
25 reports `compiler.warn.try.explicit.close.call` there under
`-Xlint:try` (JLS 14.20.3); calls on shadowed locals or fields, aliases,
existing-variable resources (`try (outer)`), and calls whose resolved
method or `AutoCloseable` override cannot be established are not
reported.

## REQ-5305

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-analysis-types-java-tests/tests/it/identity.rs,
  tests/diagnostics/java/32-suspicious-construct-warnings/ValueBasedWhereIdentityExpected_argument.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/ValueBasedWhereIdentityExpected_class_header.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/ValueBasedWhereIdentityExpected_declared_type.java]

When a type the source writes out, as a class's supertype or type
parameter bound, a method's return type or type parameter bound, a
field's, parameter's, local variable's or record component's declared
type, a cast's type, a binding pattern's type, a class instance
creation's class type or an explicit type argument, gives a value-based
class as the argument of a type parameter its class file or source
declaration marks `@jdk.internal.RequiresIdentity`, directly, inside
another type argument, a wildcard bound, an array's element type, an
enclosing type or the one bound of a type variable it names, the
semantic validator MUST report the warning J32006
ValueBasedWhereIdentityExpected at javac's position for that type, in
javac's lint category `identity`, on by default, with the declaration's
own `@SuppressWarnings` left out for a variable's type and a method's
return type and type parameters, because javac 25 reports
`compiler.warn.attempt.to.use.value.based.where.identity.expected` there
(`Check.checkRequiresIdentity` and `RequiresIdentityVisitor`, called
from `Attr.attribClass`, `visitMethodDef`, `visitVarDef`,
`visitTypeCast`, `visitBindingPattern` and `visitNewClass`, with the
environment around the declaration).

## REQ-5306

- class: functional
- status: approved
- revised: 2026-12-04
- verification: behavioural
- elaborates: [REQ-9720]

When a try-with-resources declares a named resource that no name
resolving to the resource's variable refers to, in a later resource's
initializer or the `try` block, a lambda body or a class body there
included, flow analysis MUST report the warning J32004 UnusedTryResource
at the resource's name, in javac's lint category `try`, off by default,
because javac 25's `Flow.AssignAnalyzer` reports
`compiler.warn.try.resource.not.referenced` there under `-Xlint:try`
(JLS 14.20.3); a same-named field, catch parameter or variable in the
statement's `catch` or `finally`, a field selection such as `System.in`
and the left side of a plain assignment refer to nothing, and a compound
assignment does.

## REQ-5307

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/32-suspicious-construct-warnings/ValueBasedWhereIdentityExpected_argument.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/ValueBasedWhereIdentityExpected_class_header.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/ValueBasedWhereIdentityExpected_declared_type.java]

When the type inference gives a `var` local or `for` variable, a lambda
parameter with no declared type, a diamond class instance creation or a
method reference's target gives a value-based class as the argument of a
type parameter marked `@jdk.internal.RequiresIdentity`, directly or
through a type argument, a wildcard bound, an array's element type or
the bounds of a type or captured variable, type inference MUST report
the warning J32006 ValueBasedWhereIdentityExpected at the variable
declaration's first token, the diamond's class type or the method
reference's qualifier, with a variable's own `@SuppressWarnings` left
out, because javac 25 reports
`compiler.warn.attempt.to.use.value.based.where.identity.expected` there
(`Check.checkRequiresIdentity` from `Attr.visitVarDef`, `visitNewClass`
and `visitReference`).

## REQ-5308

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/diagnostics/java/32-suspicious-construct-warnings/ValueBasedWhereIdentityExpected_argument.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/ValueBasedWhereIdentityExpected_class_header.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/ValueBasedWhereIdentityExpected_declared_type.java]

When a method invocation, a class instance creation, an explicit
constructor invocation or the constructor javac gives an anonymous class
passes an argument whose type is a value-based class to a parameter
marked `@jdk.internal.RequiresIdentity`, an argument past the last
parameter counting as passed to it, or gives a value-based class as an
explicit type argument to a type parameter of the invoked method or
constructor that is so marked, type inference MUST report the warning
J32006 ValueBasedWhereIdentityExpected at javac's position for the
argument, or at the anonymous class's body, because javac 25 reports
`compiler.warn.attempt.to.use.value.based.where.identity.expected` there
(`Check.checkRequiresIdentity` and `checkIfTypeParamsRequiresIdentity`,
from `Attr.visitApply` and `visitNewClass`);
`new WeakReference<>(Integer.valueOf(1))` is the case the JDK's own
classes reach.

## REQ-5625

- class: functional
- status: approved
- revised: 2026-12-27
- verification: behavioural
- elaborates: [REQ-9720]
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment_after_enum_constant_name.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment_before_close.java]

The CST validator MUST read a run of `///` lines that only one line
break and spaces, tabs or form feeds separate as one documentation
comment for J32005 DanglingDocComment, reported at its first line unless
it starts the file and ends on its first line, because javac 25's
`JavaTokenizer.readToken` joins such lines into one Markdown comment on
every release and `JavacParser.shebang` skips that first-line comment.

A licence header framed by `////` lines before `package`, as every
checkstyle source has, is a dangling comment javac reports under
`-Xlint:dangling-doc-comments`, and a blank line between two `///` runs
makes the first one dangle.

## REQ-5691

- class: functional
- status: approved
- revised: 2026-12-01
- verification: behavioural
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/declarations.rs,
  tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs]
- elaborates: [REQ-9720]

When a documentation comment outside a method, constructor, initializer
or lambda body, and outside a module declaration, documents no
declaration, the CST validator MUST report the warning J32005
DanglingDocComment at the comment, in javac's lint category
`dangling-doc-comments`, off by default, because javac 25's
`JavacParser` queues each doc comment it scans and reports the ones
still queued, other than a declaration's own, when it reaches the end of
the next declaration's signature (`saveDanglingDocComments`). A comment
documents no declaration when another doc comment follows it before the
declaration's first token, or when it stands inside a declaration's
signature. A comment in a field's initializer, before a body's `;` or
`}`, an import or the package declaration is reported only when a
declaration follows it in the file, and one before the `}` that ends an
enum's constants with no `;` is never reported.

## REQ-5711

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment_after_enum_constant_name.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment_before_close.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment_queue.java]

The syntax analysis MUST NOT report J32005 DanglingDocComment for a
documentation comment that directly follows an unannotated enum
constant's name, before its `,`, `(`, `;` or the enum body's `}`; one in
or after the constant's arguments still dangles, as does one after an
annotated constant's name, because javac 25's
`JavacParser.enumeratorDeclaration` saves the queued comments once it
has read the name and reports none that follows an unannotated one.

## REQ-5714

- class: functional
- status: approved
- revised: 2026-12-29
- verification: behavioural
- elaborates: [REQ-7200]
- tests:
  [tests/crates/vlie-syntax-check-java-tests/src/cases/doc_comments.rs,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment_after_enum_constant_name.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment_before_close.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment_local_type.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment_queue.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment_switch_group.java,
  tests/diagnostics/java/32-suspicious-construct-warnings/DanglingDocComment_unattached_body.java]

The syntax analysis MUST report J32005 DanglingDocComment for exactly
the documentation comments javac 25's `JavacParser` saves as dangling,
replaying its queue in token order: `/**/` and a comment opened with
more than two stars count as documentation comments; the queue is
dropped after a block's `{`, after each statement and `case` group, at
the start of a statement that begins with a keyword or `;`, and at the
`{` of an anonymous class body or initializer block; type, method,
constructor, enum constant and variable declarators save it once their
header is read, replacing what was saved under the same comment; a local
variable declaration with a comment of its own saves the earlier ones
where nothing reports them; and a switch expression drops nothing at its
keyword, because `JavaTokenizer` gives `/**` the `JAVADOC_BLOCK` style
whatever follows and `attach` reports only what is saved under a parsed
declaration's comment.
