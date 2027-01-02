---
id: SPC-1854
artifact: spec
status: live
revised: 2027-01-02
states: [REQ-8975, REQ-8976, REQ-8977, REQ-8978, REQ-8979, REQ-8980]
---

# Java simplifiable library calls diagnostics (theme 54)

## Status

| Field                         | Value                                                                                                                                                                                                                                                                                                                                                                                             |
| ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Theme metadata                | Theme `54` (`Category::SimplifiableLibraryCalls`), slug `simplifiable-library-calls`, directory `54-simplifiable-library-calls`, kind `ThemeKind::Advisory` (`crates/base/vlie-diagnostics/src/diagnostics/category.rs`), languages `[Java, Kotlin]`                                                                                                                                              |
| Implemented codes (`kind.rs`) | `6` (`J54001 TemporaryObjectOnStringParse`: `REQ-8975`; `J54002 TemporaryObjectOnToString`: `REQ-8976`; `J54003 ManualPrimitiveHashCode`: `REQ-8977`; `J54004 HashOfHashCode`: `REQ-8978`; `J54005 DoubleDateComparison`: `REQ-8979`; `J54006 ManualHashCombination`: `REQ-8980`), `3` gold fixtures each for `J54001`, `J54002`, and `J54004`, and `4` each for `J54003`, `J54005`, and `J54006` |
| Emitting crates               | `vlie-analysis` (`crates/analysis/vlie-analysis-hir-java/src/java/library_calls/mod.rs`, matching through `crates/analysis/vlie-analysis-hir-java/src/java/jdk_methods.rs`); the `quickfix` code action in `vlie-ide-edit` (`replace_text.rs`)                                                                                                                                                    |

## Scope

Theme `54` (`Category::SimplifiableLibraryCalls`, `ThemeKind::Advisory`)
holds Java advice about calls into the JDK that one JDK method already
answers: a wrapper built from a string or a primitive only to read it
back, a `long` hash folded by hand, a hash of a hash and a date compared
twice. Every rule reads the method a call resolved to and the types
inference gave its operands, never the spelling of a type name. The
whole-catalog contract lives in `SPC-1000`, and configurable lint
mechanics live in `SPC-0250`.

## Boundary

- `Category::SimplifiableLibraryCalls` maps to theme number `54`, slug
  `simplifiable-library-calls`, directory name
  `54-simplifiable-library-calls`, and `ThemeKind::Advisory`.
- A user disables or re-levels the whole theme in `.vlie.toml` under
  `[lint.categories]` using its slug `simplifiable-library-calls`
  (`SPC-0770`). A `[lint.rules]` level for a code (`J54001` to `J54006`)
  or a matching `[lint.groups]` level (`unused`, `java/unused`,
  `java/advisories`, or `all-advisories`) turns it on, and a code turned
  on via `[lint.rules]` keeps its own level over its category's and
  group's; a category level turns none of them on (`SPC-0250`).
- Individual codes can be suppressed inline with
  `@SuppressWarnings("J54001")` or `// noinspection J54001`
  (`SPC-0240`).

## Behaviour

### Kind and defaults

Every diagnostic in theme `54` is an advisory (`ThemeKind::Advisory`,
`Counterpart::VlieOnly`) with no `javac` counterpart, is configurable,
and is off by default (`default = off`), because each rewrite changes
allocation or evaluation rather than a defect (`REQ-3429`). The check is
one per-body HIR check (`SimplifiableLibraryCalls`) that runs on a file
only when at least one of its six codes is enabled and tests each code's
own switch per body (`REQ-3915`).

### Matching

- A call or object creation matches a table entry of the JDK method
  table (`jdk_methods.rs`) when the method the call resolved to has the
  entry's name, parameter erasures and declaring class, so a class of
  the file named `Integer` never matches. A constructor is an entry
  named `<init>`.
- A wrapper class matches its own methods exactly; `Object.hashCode`
  matches the method and every override of it, because a hash of any
  override is a hash.
- An entry carries the release that has the method the fix calls
  (`Integer.compare` from Java 7, `Long.hashCode(long)` and the
  wrappers' static `hashCode` from Java 8); a file below it reports
  nothing for that entry.
- Two reads agree when they resolve to the same local, or when they
  resolve to the same field through a simple name or unqualified `this`,
  including one read of each form. A field accessed through another
  receiver cannot establish the same value from its declaration alone.
- A rewrite replaces the range of an expression without its parentheses
  and without the trivia around it, and a comment before its first token
  keeps the code silent. Its text is copied from the source. A comment
  inside the replaced range keeps the diagnostic but not its fix,
  because the new text would drop the comment.

### The rewrite

Each diagnostic carries its `quickfix` code action as a
`TextReplacement` (`SPC-0230`): the range, the text, the title and the
types the text names by their simple names. The `ReplaceText` provider
writes such a type in full (`java.lang.Integer`, `java.util.Objects`)
where an import, a class of the file, a type parameter or a variable in
scope takes the simple name, and otherwise by its simple name, importing
a type outside `java.lang` unless an import already brings it in. It
offers no fix where the first segment of the full name means a type or a
variable (JLS 6.4.2). It puts a space between the new text and an
identifier character next to the range, so a rewrite never fuses with
the token before or after it. `Fix all` applies the imports of its
rewrites as one insertion. The provider offers it as the only fix of the
diagnostic (`SPC-0370`). Analyzing a rewritten source reports neither
the code nor an error.

### J54001 TemporaryObjectOnStringParse

- **Rule**: A call `valueOf(s)` or `valueOf(s, radix)`, or a creation
  `new W(s)`, of a primitive wrapper `W` with a `parse` method
  (`Integer`, `Long`, `Short`, `Byte`, `Double`, `Float`, `Boolean`)
  that is the receiver of `W`'s own unboxing method fires on the
  unboxing call (`REQ-8975`). A radix is matched only for `Integer`,
  `Long`, `Short` and `Byte`, the wrappers whose `parse` takes one.
- **Exclusions**: Another primitive than the wrapper's own
  (`Integer.valueOf(s).longValue()`), a factory that takes a primitive,
  `Character`, `toString()` of the temporary and a class of the file
  that spells the same names stay silent.
- **Level and message**: `Warning`.
  `"A temporary '{0}' is created from a string only to call '{1}'."`,
  where `{0}` is the wrapper's simple name and `{1}` the unboxing
  method.
- **Fix**: `Call 'Integer.parseInt'` (named for the wrapper) rewrites to
  `Integer.parseInt(s)` or `Integer.parseInt(s, radix)`.

### J54002 TemporaryObjectOnToString

- **Rule**: A call `valueOf(v)` or a creation `new W(v)` of a primitive
  wrapper with an argument of primitive type that is the receiver of
  `W`'s own `toString()`, or of `W`'s own `compareTo` with an argument
  that is not the `null` literal, fires on that call (`REQ-8976`).
  `compareTo` is matched from the release that has the wrapper's static
  `compare`.
- **Exclusions**: An argument of boxed or `String` type, `hashCode()` of
  the temporary, a `compareTo(null)` and a class of the file that spells
  the same names stay silent.
- **Level and message**: `Warning`.
  `"A temporary '{0}' is created from a primitive only to call '{1}'."`,
  where `{0}` is the wrapper's simple name and `{1}` is `toString` or
  `compareTo`.
- **Fix**: `Call the wrapper's static toString` rewrites to
  `W.toString(v)`; `Call the wrapper's static compare` rewrites to
  `W.compare(v, other)`.

### J54003 ManualPrimitiveHashCode

- **Rule**: A cast to `int` of `v ^ (v >>> 32)`, in either operand
  order, where both reads are the same variable and `v` has type `long`,
  fires on the cast, in a release that has `Long.hashCode(long)`
  (`REQ-8977`).
- **Exclusions**: A signed shift, another shift distance, a second
  variable, a `volatile` field (whose two reads cannot be collapsed
  without changing synchronization semantics), an operand that is not a
  `long`, an expression with a side effect such as `values[i++]` and a
  cast to another type stay silent.
- **Level and message**: `Warning`.
  `"This expression folds a 'long' into an 'int' by hand, as 'Long.hashCode' does."`.
- **Fix**: `Call 'Long.hashCode'` rewrites to `Long.hashCode(v)`.

### J54004 HashOfHashCode

- **Rule**: A call of `java.util.Objects.hash` with one argument, a call
  of `hashCode()` that resolves to `Object.hashCode` or an override,
  fires on the `Objects.hash` call (`REQ-8978`).
- **Exclusions**: Several arguments, an argument that is no `hashCode()`
  call, `Objects.hashCode(x)` and a `hash` method of the file stay
  silent.
- **Level and message**: `Warning`.
  `"'Objects.hash' hashes the result of 'hashCode()', which it computes itself."`.
- **Fix**: `Remove the redundant 'Objects.hash'` replaces the call with
  its argument.

### J54005 DoubleDateComparison

- **Rule**: `d.before(x) || d.equals(x)` and
  `d.after(x) || d.equals(x)`, and each with its operands swapped, where
  `d` and `x` read the same variables in both calls and the callees are
  the methods `java.util.Date` itself declares, fires on the `||`
  expression (`REQ-8979`).
- **Exclusions**: A subclass that declares its own `equals`, `before` or
  `after`, other arguments or receivers, `volatile` fields, receivers or
  arguments that are not simple variables, and `&&` stay silent. The
  complement the fix calls is resolved on the receiver's type: a class
  that declares its own `before` or `after` between the receiver's type
  and `Date` keeps the code silent, because the rewrite would call it.
- **Level and message**: `Warning`.
  `"This comparison calls '{0}' and 'equals' on the same date, which '{1}' answers alone."`,
  where `{0}` is `before` or `after` and `{1}` the other.
- **Fix**: `Call '!after'` (or `!before`) rewrites to `!d.after(x)` (or
  `!d.before(x)`).

### J54006 ManualHashCombination

- **Rule**: An instance `hashCode()` of no parameters whose body is
  `int result = <init>;`, one `result = 31 * result + <term>;` per
  further term and `return result;`, with at least two terms and every
  term hashing a field, fires on the statements from the declaration to
  the `return` (`REQ-8980`). A term is `f.hashCode()`,
  `f != null ? f.hashCode() : 0` or `f == null ? 0 : f.hashCode()`,
  `Objects.hashCode(f)`, a wrapper's static `hashCode(f)`, or an `int`,
  `short`, `byte` or `char` field read directly. The initial value is an
  `int` literal or the first term; `result * 31` is accepted for
  `31 * result`.
- **Exclusions**: The contents of an array (`Arrays.hashCode`), a
  repeated-read null-guarded `volatile` field
  (`f != null ? f.hashCode() : 0` or `f == null ? 0 : f.hashCode()`,
  whose two reads cannot be collapsed without changing synchronization
  semantics; single-read `volatile` terms such as `volatileInt`,
  `Objects.hashCode(volatileRef)`, `Long.hashCode(volatileLong)`, and
  `volatileRef.hashCode()` still fold), any other bit operation, another
  multiplier, a statement beyond the fold, a result cached in a field, a
  single term, a term that is no field and a method that takes a
  parameter and a `hashCode` of an anonymous or local class stay silent.
  A declaration with an annotation is reported without a fix.
- **Level and message**: `Hint`.
  `"This 'hashCode' folds the hashes of {0} fields by hand, as 'Objects.hash' does."`,
  where `{0}` is the number of fields.
- **Fix**:
  `Call 'Objects.hash' (allocates an array and boxes primitive fields)`
  rewrites to `return Objects.hash(f1, f2, ...);` over the same fields
  in the same order and imports `java.util.Objects` when no import binds
  it.

### Conditions

Each condition the code's rule has, and so each fixture the theme needs
(`REQ-9433`, `REQ-8916`). A near miss is a condition the rule accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.
The `off-by-default` fixture of each code is its positive source with
the code left at its default.

| Code     | Condition                     | What the fixture shows                                                                                                                                                                                                         |
| -------- | ----------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `J54001` | `string-parse`                | `valueOf(s)` of each wrapper with a `parse` method unboxed by its own method, and `new Integer(s)`                                                                                                                             |
| `J54001` | `string-parse-radix`          | `Integer.valueOf(s, 16).intValue()`                                                                                                                                                                                            |
| `J54001` | `other-primitive-or-factory`  | near miss: another primitive's unboxing method, a factory that takes a primitive, `toString()`, a direct `parseInt` and a class of the file named `Long`                                                                       |
| `J54001` | `off-by-default`              | near miss: the positive source with nothing enabled                                                                                                                                                                            |
| `J54002` | `to-string`                   | `toString()` of a temporary built by `valueOf`, `new`, from a `char` and from a widened `byte`                                                                                                                                 |
| `J54002` | `compare-to`                  | `compareTo` of a temporary against a primitive and against a boxed value                                                                                                                                                       |
| `J54002` | `boxed-or-string-argument`    | near miss: a string argument, a boxed argument, `Integer.toString(i)`, `hashCode()`, `compareTo(null)`, `Integer.compare` and a class of the file named `Long`                                                                 |
| `J54002` | `off-by-default`              | near miss: the positive source with nothing enabled                                                                                                                                                                            |
| `J54003` | `long-hash`                   | the fold of a parameter in either operand order, of a field, of a field through `this` and inside a sum                                                                                                                        |
| `J54003` | `not-long-hash`               | near miss: a signed shift, another operand, another shift distance, an `int`, a cast to `long`, a sum, `Long.hashCode` and an operand with a side effect                                                                       |
| `J54003` | `off-by-default`              | near miss: the positive source with nothing enabled                                                                                                                                                                            |
| `J54004` | `hash-of-hash-code`           | `Objects.hash` of a field's, an own, a parameter's and a qualified `hashCode()`                                                                                                                                                |
| `J54004` | `other-hash-argument`         | near miss: several arguments, a plain argument, `Objects.hashCode`, `toString()` and a `hash` method of the file                                                                                                               |
| `J54004` | `off-by-default`              | near miss: the positive source with nothing enabled                                                                                                                                                                            |
| `J54005` | `before-or-equal`             | `before` and `equals` on a field, in either order, and on a `Date` subclass                                                                                                                                                    |
| `J54005` | `after-or-equal`              | `after` and `equals`                                                                                                                                                                                                           |
| `J54005` | `different-operands`          | near miss: another argument, another receiver, `&&`, `before` with `after`, `!after`, a subclass with its own `equals` and operands with a side effect                                                                         |
| `J54005` | `overridden-complement`       | near miss: a `Date` subclass that overrides `after` and one that overrides `before`, each compared by the other method with `equals`                                                                                           |
| `J54005` | `off-by-default`              | near miss: the positive source with nothing enabled                                                                                                                                                                            |
| `J54006` | `hash-fold`                   | a fold over a null-checked field, an `int`, `Objects.hashCode`, `Long.hashCode`, single-read `volatile` fields, and a fold that starts from its first term with `result * 31`                                                  |
| `J54006` | `other-hash-shape`            | near miss: `Arrays.hashCode`, a null-guarded `volatile` field, a hand-folded `long`, a cached result, one term, another multiplier, a method with a parameter, local variables, `Objects.hash` and a statement beyond the fold |
| `J54006` | `anonymous-class`             | near miss: the fold in the `hashCode` of an anonymous class                                                                                                                                                                    |
| `J54006` | `off-by-default`              | near miss: the positive source with nothing enabled                                                                                                                                                                            |
| `J54001` | `suppressed-by-foreign-names` | `@SuppressWarnings` with `unnecessary-boxing`, `DM_BOXED_PRIMITIVE_FOR_PARSING`, and `java:S2130` silences `J54001` while leaving unrelated enabled diagnostics (`J32002`) and unsuppressed calls visible                      |

## Failure paths

- **Unresolved calls**: A call inference did not resolve matches no
  entry, so a file missing its imports reports nothing from theme `54`;
  the unresolved name reports `J06004` or `J06007` instead.
- **Comments**: A comment before a node's first token keeps that
  diagnostic from being reported. A comment inside the range a rewrite
  replaces leaves the diagnostic without a fix.
- **Release**: A Java release without the method a rewrite calls keeps
  the code silent (`SPC-0180`).
