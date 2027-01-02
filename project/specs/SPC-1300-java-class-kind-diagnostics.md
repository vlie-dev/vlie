---
id: SPC-1300
artifact: spec
status: live
revised: 2026-12-31
states:
  [
    REQ-6875,
    REQ-5451,
    REQ-5452,
    REQ-6867,
    REQ-6869,
    REQ-5453,
    REQ-5454,
    REQ-5455,
    REQ-4800,
    REQ-4801,
    REQ-4802,
    REQ-4803,
    REQ-4804,
    REQ-4805,
    REQ-4806,
    REQ-6847,
    REQ-6021,
    REQ-6022,
    REQ-4808,
    REQ-4809,
    REQ-4810,
    REQ-4811,
    REQ-6023,
    REQ-6024,
    REQ-4813,
    REQ-4814,
    REQ-4815,
    REQ-4816,
    REQ-4817,
    REQ-4818,
    REQ-4819,
    REQ-9740,
    REQ-9758,
    REQ-5536,
    REQ-6830,
  ]
---

# Java class-kind semantics diagnostics (theme 14)

## Status

Theme `14` defines **39** `Error` descriptors in
`crates/base/vlie-diagnostics/src/diagnostics/kind.rs`
(`J14001`–`J14006`, `J14008`–`J14013`, `J14015`–`J14041`), all mapped to
`Counterpart::Javac` and emitted by the crates below. The **116** gold
fixtures in theme `14` count once for each code they name in the table
below. `J14007` and `J14014` are unassigned. Forbidden class
declarations in statement positions report `J01075`.

**Emitting crates:** `vlie-parser-java` (`J14001`),
`vlie-syntax-check-java` (`J14002`–`J14006`, `J14019`, `J14020`,
`J14028`, `J14029`), `vlie-inference-bodies` (`J14008`), and
`vlie-analysis` (`J14009`–`J14013`, `J14015`–`J14018`,
`J14021`–`J14027`, `J14030`–`J14041`).

| Code     | Variant                                    | Level | Stage      | Emitting crate           | Fixtures |
| -------- | ------------------------------------------ | ----- | ---------- | ------------------------ | -------- |
| `J14001` | `JEnumWithExtendsClause`                   | Error | `Syntax`   | `vlie-parser-java`       | 3        |
| `J14002` | `JRecordWithExtendsClause`                 | Error | `Syntax`   | `vlie-syntax-check-java` | 3        |
| `J14003` | `JInterfaceWithConstructor`                | Error | `Syntax`   | `vlie-syntax-check-java` | 4        |
| `J14004` | `JAnnotationTypeWithBody`                  | Error | `Semantic` | `vlie-syntax-check-java` | 3        |
| `J14005` | `JRecordWithInstanceInitializer`           | Error | `Parser`   | `vlie-syntax-check-java` | 3        |
| `J14006` | `RecordInstanceField`                      | Error | `Syntax`   | `vlie-syntax-check-java` | 5        |
| `J14008` | `AbstractTypeInstantiation`                | Error | `Infer`    | `vlie-inference-bodies`  | 8        |
| `J14009` | `InterfaceExpected`                        | Error | `Semantic` | `vlie-analysis`          | 10       |
| `J14030` | `NoInterfaceExpected`                      | Error | `Semantic` | `vlie-analysis`          | 3        |
| `J14010` | `EnumSemantics`                            | Error | `Semantic` | `vlie-analysis`          | 5        |
| `J14011` | `InvalidRecordComponent`                   | Error | `Semantic` | `vlie-analysis`          | 3        |
| `J14012` | `CanonicalConstructorParameterTypes`       | Error | `Semantic` | `vlie-analysis`          | 4        |
| `J14031` | `CanonicalConstructorLessAccess`           | Error | `Semantic` | `vlie-analysis`          | 1        |
| `J14032` | `CanonicalConstructorTypeParameters`       | Error | `Semantic` | `vlie-analysis`          | 1        |
| `J14033` | `CanonicalConstructorThrows`               | Error | `Semantic` | `vlie-analysis`          | 3        |
| `J14034` | `CanonicalConstructorInvokesConstructor`   | Error | `Semantic` | `vlie-analysis`          | 1        |
| `J14035` | `CanonicalConstructorParameterNames`       | Error | `Semantic` | `vlie-analysis`          | 1        |
| `J14036` | `CompactConstructorReturns`                | Error | `Semantic` | `vlie-analysis`          | 1        |
| `J14013` | `InvalidRecordAccessor`                    | Error | `Semantic` | `vlie-analysis`          | 5        |
| `J14015` | `PermitsClauseOnUnsealedType`              | Error | `Semantic` | `vlie-analysis`          | 3        |
| `J14037` | `PermitsTypeVariable`                      | Error | `Semantic` | `vlie-analysis`          | 2        |
| `J14038` | `PermitsEntryDuplicated`                   | Error | `Semantic` | `vlie-analysis`          | 1        |
| `J14039` | `PermitsSelf`                              | Error | `Semantic` | `vlie-analysis`          | 1        |
| `J14040` | `PermitsNonSubtype`                        | Error | `Semantic` | `vlie-analysis`          | 1        |
| `J14016` | `IllegalSealedSubtype`                     | Error | `Semantic` | `vlie-analysis`          | 10       |
| `J14017` | `SealedTypeWithoutSubtypes`                | Error | `Semantic` | `vlie-analysis`          | 2        |
| `J14018` | `PermittedSubtypeNotClosed`                | Error | `Semantic` | `vlie-analysis`          | 3        |
| `J14019` | `JInitializerInInterface`                  | Error | `Parser`   | `vlie-syntax-check-java` | 2        |
| `J14020` | `JRecordComponentModifier`                 | Error | `Parser`   | `vlie-syntax-check-java` | 3        |
| `J14021` | `JInvalidSupertype`                        | Error | `Semantic` | `vlie-analysis`          | 6        |
| `J14022` | `EnumDeclaresFinalize`                     | Error | `Semantic` | `vlie-analysis`          | 2        |
| `J14023` | `NonSealedWithoutSealedSupertype`          | Error | `Semantic` | `vlie-analysis`          | 3        |
| `J14024` | `LocalClassExtendsSealed`                  | Error | `Semantic` | `vlie-analysis`          | 3        |
| `J14025` | `ImplicitClassWithoutMain`                 | Error | `Semantic` | `vlie-analysis`          | 3        |
| `J14026` | `NonCanonicalConstructorWithoutDelegation` | Error | `Semantic` | `vlie-analysis`          | 7        |
| `J14027` | `PermittedSubtypeInOtherPackage`           | Error | `Semantic` | `vlie-analysis`          | 3        |
| `J14041` | `PermittedSubtypeInOtherModule`            | Error | `Semantic` | `vlie-analysis`          | 0        |
| `J14028` | `GenericEnum`                              | Error | `Parser`   | `vlie-syntax-check-java` | 1        |
| `J14029` | `SealedLocalClass`                         | Error | `Parser`   | `vlie-syntax-check-java` | 3        |

## Scope

Theme `14` covers rules specific to each kind of Java type
declaration—enums, records, interfaces, annotation interfaces,
compact-source implicit classes, and sealed hierarchies
(`J14001`–`J14006`, `J14008`–`J14013`, `J14015`–`J14041`): illegal
supertype clauses, forbidden constructors, initializers, bodies, and
modifiers, abstract/enum instantiation, record components,
canonical/non-canonical constructors, and accessors, sealed-hierarchy
`permits` and closure legality, generic enums, sealed local classes, and
compact-source `main` methods.

## Boundary

- The parser reports `J14001`. Other syntax-level shape rules run in
  `vlie-syntax-check-java` (`J14002`–`J14006`, `J14019`, `J14020`,
  `J14028`, `J14029`), reading `context.java_enclosing_type` from the
  traversal-context type stack pushed for each type declaration and
  anonymous-class body.
- Rules requiring a resolved type model run in `vlie-analysis`
  (`J14009`–`J14013`, `J14015`–`J14018`, `J14021`–`J14027`,
  `J14030`–`J14041`).
- `J14008` is emitted by `vlie-inference-bodies` during expression
  typing of `Expr::New` and enum constant initializations.
- Every code in theme `14` has `Error` severity.
- Header-positioned diagnostics (`J14016`, `J14017`, `J14018`, `J14023`,
  and `J14024` on local classes) record the declaration keyword past any
  modifiers (`class`, `interface`, etc.) as their reported position,
  matching `javac` and keeping them distinct from modifier-level errors
  such as `J27003` (`REQ-5353`).

## Behaviour

### Sealed hierarchies and permitted lists

A `sealed` class or interface without a `permits` clause implicitly
permits the direct subclasses and subinterfaces declared in its own
compilation unit (`REQ-9740`, JLS 8.1.6, 9.1.4). The
`vlie-declaration-index` collector populates an omitted `permits` clause
in the per-file `item_tree` with compilation-unit types naming the
sealed type as a direct supertype (resolved via lexical scope, inherited
compilation-unit member types, package qualification, and imports).
`J14016`, `J14017` and `J14018` use the permitted list whether explicit
or implied. A sealed interface with same-file implementations and no
`permits` clause reports nothing.

The checks for JLS 8.1.1.2, 8.1.6 and 9.1.4 (`REQ-9758`) identify the
visited type by its own declaration even when it inherits a member class
of the same name (`REQ-6869`). They check the declaration of `sealed` at
a `permits` clause (`J14015`), its entries (`J14037` to `J14040`), and
the package or module of each listed type (`J14027`, `J14041`). They
also check for sealed types with no permitted subtypes (`J14017`),
permitted subtypes lacking `final`, `sealed` or `non-sealed` (`J14018`),
non-permitted subtypes (`J14016`) and `non-sealed` types without a
sealed direct supertype (`J14023`). Local and anonymous declarations are
excluded from the collector's implicit permitted list. Local classes,
interfaces, records, and anonymous classes use `J14024`. Local enums use
`J14016`. Both checks resolve written supertypes in their header or
creation scope.

### J14001 JEnumWithExtendsClause

The parser reports an `extends` clause of an enum over the clause,
starting at `extends` (`REQ-4800`), beside `J01021` for the `{` missing
at the end of the enum's name. An `ERROR` node holds the keyword, and no
`EXTENDS_LIST` is built: as in `javac`'s parser, the enum's body opens
at the token after the keyword, so the type the clause names reads as
the first constant of the `ENUM_BODY` and isn't resolved.

- **Level:** Error
- **Stage:** `Syntax` (`vlie-parser-java`: `driver/decl_types.rs`)
- **javac ref:** `compiler.err.enum.constant.expected`,
  `compiler.err.expected`, `compiler.err.premature.eof`
- **Message:** `"enum types may not be subclassed"`

### J14002 JRecordWithExtendsClause

`TypeDeclCheck` on `RECORD_DECL` fires on any direct `EXTENDS_LIST`
child, reported over the clause starting at `extends` with the end of
the record header recorded as its reported position (where `javac`
expects the body `{`; `REQ-4801`). Types named in the clause are not
resolved.

- **Level:** Error
- **Stage:** `Syntax` (`vlie-syntax-check-java`: `type_decl.rs`)
- **javac ref:** `compiler.err.expected`
- **Message:** `"'extends' not allowed here"`

### J14003 JInterfaceWithConstructor

`TypeMemberCheck` on `CONSTRUCTOR_DECL` fires when the enclosing type is
`INTERFACE_DECL` (`REQ-4802`). A constructor inside a class nested in an
interface is not flagged.

- **Level:** Error
- **Stage:** `Syntax` (`vlie-syntax-check-java`: `type_decl.rs`)
- **javac ref:** `compiler.err.expected`
- **Message:** `"interface cannot have a constructor"`

### J14004 JAnnotationTypeWithBody

`TypeMemberCheck` on `METHOD_DECL` fires when the enclosing type is
`ANNOTATION_DECL` and the typed `MethodDecl` has a `body`, reported over
the block (`REQ-4803`). An explicitly `abstract` element with a body
also receives only `J14004`. The class method check excludes annotation
interfaces.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-syntax-check-java`: `type_decl.rs`)
- **javac ref:** `compiler.err.intf.meth.cant.have.body`
- **Message:** `"annotation type members cannot have bodies"`

### J14005 JRecordWithInstanceInitializer

`TypeMemberCheck` on `INITIALIZER_BLOCK` fires when the enclosing type
is `RECORD_DECL` and the block has no `STATIC_KW` (`REQ-4804`).

- **Level:** Error
- **Stage:** `Parser` (`vlie-syntax-check-java`: `type_decl.rs`)
- **javac ref:**
  `compiler.err.instance.initializer.not.allowed.in.records`
- **Message:** `"instance initializers not allowed in records"`

### J14006 RecordInstanceField

`TypeMemberCheck` on `FIELD_DECL` fires when the enclosing type is
`RECORD_DECL` and the `MODIFIER_LIST` has no `STATIC_KW` (`REQ-4805`).
This fires on any non-`static` record field, including `final` instance
fields, matching JLS 8.10.3 and `javac`'s
`record.cannot.declare.instance.fields`. `javac` checks a field once it
has read its `;`, so a missing `;` (`J01001`) hides the code. A
recovered field with no declared name uses the field's own range.

- **Level:** Error
- **Stage:** `Syntax` (`vlie-syntax-check-java`: `type_decl.rs`)
- **javac ref:** `compiler.err.record.cannot.declare.instance.fields`
- **Message:**
  `"field declarations in records cannot declare instance fields"`

### J14008 AbstractTypeInstantiation

Type inference on a non-anonymous `Expr::New` fires when the resolved
target type is an interface (including annotation types), an enum, or an
`abstract` class (`REQ-4806`). Also fires at the constant's arguments or
name for an enum constant without a class body when another constant of
the same enum has a class body and the enum leaves an abstract method
unimplemented, marking the enum abstract
(`ClassSymbol.markAbstractIfNeeded`, `REQ-6847`).

- **Level:** Error
- **Stage:** `Infer` (`vlie-inference-bodies`: `walk/expr.rs`)
- **javac ref:** `compiler.err.abstract.cant.be.instantiated`,
  `compiler.err.enum.cant.be.instantiated`
- **Message:**
  `"'{0}' is abstract and cannot be instantiated. Provide a concrete implementation, e.g. an anonymous class or a lambda."`

### J14009 InterfaceExpected

A non-interface appears in a class's `implements`, an interface's
`extends`, or as an additional bound of a type variable (`REQ-6021`,
`REQ-6022`). Lexically visible local declarations participate in the
same class-kind checks as source and class-file declarations.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.intf.expected.here`
- **Message:**
  `"Interface expected here: '{0}' is a class. Name an interface, or move the class to the first bound or to 'extends'."`

### J14030 NoInterfaceExpected

An interface appears in a class's `extends` (`REQ-6021`, `REQ-6022`),
including interfaces declared in the enclosing method body.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.no.intf.expected.here`
- **Message:**
  `"'{0}' is an interface, not a class. Use 'implements {0}' instead of 'extends'."`

### J14010 EnumSemantics

`EnumSubclassCheck` fires when a `SUPER_CLASS` clause resolves to an
`enum` type, including a locally declared enum (`REQ-4808`). On an
implicitly `final` enum (no constant class bodies), `J13011` reports
`cant.inherit.from.final` at the superclass reference and `J14010`
reports `enum.types.not.extensible` at the subclass keyword
(`REQ-4808`). An enum with any constant class body is sealed, so
`J14010` fires only for a permitted non-local subclass that is `final`,
`sealed`, or `non-sealed`; directly or indirectly local subclasses
report `J14024`, and other subclasses report `J14018` or `J14016`
instead (`REQ-5536`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.enum.types.not.extensible`
- **Message:**
  `"'{0}' cannot subclass the enum '{1}'. Enum types are implicitly final and cannot be extended."`

### J14011 InvalidRecordComponent

Semantic analysis fires at the component name when a record component is
named `hashCode`, `toString`, `clone`, `finalize`, `getClass`, `wait`,
`notify`, or `notifyAll` (`REQ-4809`). The synthesized accessor for an
invalid component is excluded from override diagnostics.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.illegal.record.component.name`
- **Message:**
  `"Illegal record component name '{0}': it collides with an 'Object' method. Rename the component."`

### J14012 CanonicalConstructorParameterTypes

A canonical record constructor's parameter types differ from the
components' types (`REQ-4810`, `REQ-6867`). A constructor with
parameters whose resolved erasures match the components' erasures is
canonical. The parameter types must then match exactly, including type
arguments, parameterized enclosing instances and type-variable
declarations. Unbounded wildcards and `? extends Object` denote the same
type (JLS 4.5.1). A parameter must also be variable arity exactly when
its corresponding record component is variable arity.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.invalid.canonical.constructor.in.record`
- **Message:**
  `"The canonical constructor's parameter types must be exactly the record components' types. Declare each parameter with its component's type."`

### J14031 CanonicalConstructorLessAccess

A canonical record constructor gives less access than its record
(`REQ-4810`, `REQ-6867`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.invalid.canonical.constructor.in.record`
- **Message:**
  `"The canonical constructor gives less access than its record. Declare it at least as accessible as the record."`

### J14032 CanonicalConstructorTypeParameters

A canonical record constructor declares type parameters (`REQ-4810`,
`REQ-6867`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.invalid.canonical.constructor.in.record`
- **Message:**
  `"The canonical constructor declares type parameters. Remove them."`

### J14033 CanonicalConstructorThrows

A canonical record constructor declares `throws` (`REQ-4810`,
`REQ-6867`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.invalid.canonical.constructor.in.record`
- **Message:**
  `"The canonical constructor declares 'throws'. Remove the 'throws' clause."`

### J14034 CanonicalConstructorInvokesConstructor

A canonical record constructor invokes another constructor (`REQ-4810`,
`REQ-6867`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.invalid.canonical.constructor.in.record`
- **Message:**
  `"The canonical constructor invokes another constructor. Remove the 'this(...)' call."`

### J14035 CanonicalConstructorParameterNames

A canonical record constructor names its parameters differently from the
components (`REQ-4810`, `REQ-6867`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.invalid.canonical.constructor.in.record`
- **Message:**
  `"The canonical constructor's parameters are not named as the record components are. Rename each parameter to its component's name."`

### J14036 CompactConstructorReturns

A compact record constructor returns (`REQ-4810`, `REQ-6867`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.invalid.canonical.constructor.in.record`
- **Message:**
  `"A compact constructor cannot return. Remove the 'return' statement."`

### J14013 InvalidRecordAccessor

Semantic analysis fires when a method with no value parameters in a
record with the same name as a component has a different return type, is
not `public`, is `static`, declares type parameters, or declares a
`throws` clause (`REQ-4811`, JLS 8.10.3). Accessor return-type matching
compares the resolved type, including enclosing instance arguments and
type-variable declarations (`REQ-6867`), so qualified and imported
spellings of the same type match.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.invalid.accessor.method.in.record`
- **Message:**
  `"Invalid accessor '{0}': its return type must match the component type, and it must be public, neither static nor generic, and declare no 'throws'."`

### J14015 PermitsClauseOnUnsealedType

A type that is not sealed has a `permits` clause (`REQ-6023`,
`REQ-6024`). The check reads the declaration's own modifiers. A member
of a local class can be sealed. HIR supplies its class item because the
file's declaration tree omits local classes and their members. A release
that reads no `permits` clause, where
`JavaFeature::SealedClasses.parsed_in` is false (below 17 and not the
compiler's own preview release), reports `J01021` instead (`REQ-5252`).
At such a release `InvalidPermitsClauseCheck` (`J14015`, `J14027`,
`J14037`–`J14041`) stays silent on a sealed type too.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.invalid.permits.clause`
- **Message:**
  `"'{0}' is not sealed, so it cannot have a 'permits' clause. Remove the clause, or declare '{0}' 'sealed'."`

### J14037 PermitsTypeVariable

A `permits` entry is a type variable (`REQ-6023`, `REQ-6024`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.invalid.permits.clause`
- **Message:**
  `"Permits entry '{0}' is a type variable, which cannot be permitted. Name a class or interface."`

### J14038 PermitsEntryDuplicated

A `permits` entry is listed more than once (`REQ-6023`, `REQ-6024`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.invalid.permits.clause`
- **Message:**
  `"Permits entry '{0}' is listed more than once. Remove the duplicate."`

### J14039 PermitsSelf

A `permits` entry is the sealed type itself (`REQ-6023`, `REQ-6024`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.invalid.permits.clause`
- **Message:**
  `"Permits entry '{0}' is the sealed type itself. Remove it."`

### J14040 PermitsNonSubtype

A `permits` entry—resolved across source, bytecode, and local-member
declarations—doesn't directly extend or implement the sealed type, when
no higher-precedence package or module placement check (`J14027`,
`J14041`) claims the entry (`REQ-6023`, `REQ-6024`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.invalid.permits.clause`
- **Message:**
  `"Permits entry '{0}' does not directly extend or implement the sealed type. Make it a direct subtype, or remove the entry."`

### J14016 IllegalSealedSubtype

Semantic analysis fires over the subtype's declaration header when a
named class, interface, record, or enum extends or implements a `sealed`
supertype that does not permit it via its explicit `permits` clause, its
compilation-unit implicit permitted list, or a class file's
`PermittedSubclasses` attribute (`REQ-4813`). Where
`JavaFeature::SealedClasses.parsed_in` is false for the declaring file,
the implied compilation-unit list replaces any written `permits` clause,
and where it is false for the consuming file,
`vlie_resolve::permitted_subtypes` returns `None`. The check reports the
first unpermitted supertype in declaration order. A local enum uses this
same check; local classes, interfaces, and records use `J14024`.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`, `lib.rs`)
- **javac ref:** `compiler.err.cant.inherit.from.sealed`
- **Message:**
  `"'{0}' is not allowed to extend sealed type '{1}': it is not listed in the 'permits' clause. Add it to 'permits', and mark '{0}' 'final', 'sealed', or 'non-sealed'."`

### J14017 SealedTypeWithoutSubtypes

Semantic analysis fires over the declaration header of a `sealed` class
or interface whose permitted list (explicit or implied) is empty
(`REQ-9758`). At a release that reads no `permits` clause, `javac` still
keeps the `sealed` modifier it reports, so the type permits what its
compilation unit implies (`vlie_def::implied_permits`), whatever a
written clause names (`REQ-6830`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.sealed.class.must.have.subclasses`
- **Message:**
  `"Sealed type '{0}' permits no subtype. Declare a subtype that extends it, or remove 'sealed'."`

### J14018 PermittedSubtypeNotClosed

Semantic analysis fires over the declaration header when a class
permitted by a sealed type is neither `final`, `sealed`, nor
`non-sealed`, or a permitted interface is neither `sealed` nor
`non-sealed` (`REQ-9758`). Records and enums are implicitly `final`.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.non.sealed.sealed.or.final.expected`,
  `compiler.err.non.sealed.or.sealed.expected`
- **Message:**
  `"'{0}' extends a sealed type, so it must be declared 'final', 'sealed' or 'non-sealed'."`

### J14019 JInitializerInInterface

Syntax analysis (`structure`) fires at the block when an instance or
static initializer block appears directly inside an interface body
(`REQ-4814`).

- **Level:** Error
- **Stage:** `Parser` (`vlie-syntax-check-java`: `structure.rs`)
- **javac ref:** `compiler.err.initializer.not.allowed`
- **Message:**
  `"An interface cannot have an initializer block. Move the code into a method, or into a class."`

### J14020 JRecordComponentModifier

Syntax analysis (`structure`) fires at the modifier when a record
component carries any modifier other than an annotation (`REQ-4815`).
The three tokens of `non-sealed` are one modifier.

- **Level:** Error
- **Stage:** `Parser` (`vlie-syntax-check-java`: `structure.rs`)
- **javac ref:** `compiler.err.record.cant.declare.field.modifiers`
- **Message:**
  `"A record component cannot have modifiers. Remove the modifier."`

### J14021 JInvalidSupertype

Semantic analysis (`inheritance`) fires at the `class` keyword (past any
modifiers) when a class declaration, including a local class, explicitly
extends `java.lang.Record` or `java.lang.Enum`, which only record and
enum declarations extend implicitly (`REQ-4816`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-inheritance-java`:
  `inheritance.rs`)
- **javac ref:** `compiler.err.invalid.supertype.record`,
  `compiler.err.enum.no.subclassing`
- **Message:**
  `"'{1}' is extended only implicitly, by {0} declarations. Declare one instead, or extend another class."`

### J14022 EnumDeclaresFinalize

Semantic analysis (`class_kind`) fires when an enum declares a
zero-parameter `finalize` method, which would override the `final`
`Enum.finalize` (`REQ-4817`, JLS 8.9.2).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.enum.no.finalize`
- **Message:**
  `"An enum cannot declare 'finalize': 'Enum.finalize' is final. Remove the method."`

### J14023 NonSealedWithoutSealedSupertype

Semantic analysis (`class_kind`) fires over the declaration header when
a `non-sealed` class or interface has no `sealed` direct supertype
(`REQ-4818`, JLS 8.1.1.2).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.non.sealed.with.no.sealed.supertype`
- **Message:**
  `"'{0}' is 'non-sealed' but has no sealed direct supertype. Remove 'non-sealed', or seal the supertype."`

### J14024 LocalClassExtendsSealed

Semantic analysis (`class_kind`) fires over a directly or indirectly
local class, interface, or record's header, or an anonymous class's
body, when it directly extends or implements a `sealed` type, including
an implicitly sealed local enum (`REQ-4819`, JLS 8.1.1.2). It reports
the first sealed supertype in declaration order. A local enum is checked
by `J14016`.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.local.classes.cant.extend.sealed`
- **Message:**
  `"A local or anonymous class cannot extend the sealed type '{0}'. Declare a named member or top-level class instead."`

### J14025 ImplicitClassWithoutMain

Semantic analysis (`class_kind`) fires at the first member of a compact
source file's implicit class when it declares no launchable `main`
method (non-`private`, `void` return, taking either no parameters or a
single one-dimensional array whose element resolves to
`java.lang.String`; `REQ-5451`, JLS 7.3, 12.1.4). The formal type
includes varargs and dimensions after the parameter name. A type
variable or another class named `String` does not denote the platform
type. An unresolved parameter type leaves the signature undecided, so
its resolution error takes precedence.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:** `compiler.err.implicit.class.does.not.have.main.method`
- **Message:**
  `"A compact source file needs a main method, 'void main' or 'void main(String[] args)', to start from. Declare one."`

### J14026 NonCanonicalConstructorWithoutDelegation

Semantic analysis (`class_kind`) fires at the constructor name when a
record constructor whose parameter types do not erase to the record's
components does not begin with an explicit `this(...)` invocation
(`REQ-5452`, JLS 8.10.4). Canonical constructor matching compares
resolved type erasures (`vlie_analysis::semantic::declared_erasure`)
rather than raw source text (`REQ-6867`), so qualified and imported
spellings of the same type (for example,
`record Point(java.lang.String name)` with `Point(String name)`) are
recognized as canonical. A type variable erases to the erasure of its
leftmost bound, resolved at the bound's declaration, or to
`java.lang.Object` when unbounded. Arrays preserve their dimensions, and
parameterized class types erase to their resolved class. Matching
erasures identify canonical constructors even when their written types
differ; J14012 then enforces the exact component types.

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`)
- **javac ref:**
  `compiler.err.non.canonical.constructor.invoke.another.constructor`
- **Message:**
  `"A constructor of the record '{0}' that isn't its canonical one must begin by invoking another constructor with 'this(...)'. Add the call."`

### J14027 PermittedSubtypeInOtherPackage

A sealed type of the unnamed module permits a subtype in another package
(`REQ-5453`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`, `lib.rs`)
- **javac ref:**
  `compiler.err.class.in.unnamed.module.cant.extend.sealed.in.diff.package`
- **Message:**
  `"The sealed type permits '{0}', which is in another package of the unnamed module. Move '{0}' next to the sealed type."`

### J14041 PermittedSubtypeInOtherModule

A sealed type permits a subtype in another named module (`REQ-5453`).

- **Level:** Error
- **Stage:** `Semantic` (`vlie-analysis-declarations-java`:
  `class_kind.rs`, `lib.rs`)
- **javac ref:**
  `compiler.err.class.in.module.cant.extend.sealed.in.diff.module`
- **Message:**
  `"The sealed type permits '{0}', which is in another module. Move '{0}' next to the sealed type."`

### J14028 GenericEnum

Syntax analysis (`type_decl`) fires when an `enum` declaration declares
a type parameter list after its name (`REQ-5454`, JLS 8.9).

- **Level:** Error
- **Stage:** `Parser` (`vlie-syntax-check-java`: `type_decl.rs`)
- **javac ref:** `compiler.err.enum.cant.be.generic`
- **Message:**
  `"An enum cannot be generic. Remove the type parameters."`

### J14029 SealedLocalClass

Syntax analysis (`type_decl`) fires when a local class, enum or
interface carries the `sealed` or `non-sealed` modifier (`REQ-5455`, JLS
14.3).

- **Level:** Error
- **Stage:** `Parser` (`vlie-syntax-check-java`: `type_decl.rs`)
- **javac ref:**
  `compiler.err.sealed.or.non.sealed.local.classes.not.allowed`
- **Message:**
  `"A local class cannot be 'sealed' or 'non-sealed'. Remove the modifier, or declare the class as a member."`

### Conditions

Each condition each code's rule has, and so each fixture the theme needs
(`REQ-9433`). A near miss is a condition the reference compiler accepts,
tested by a fixture that names it with `//! tests:` and expects nothing.

| Code     | Condition                                                | What the fixture shows                                                                                                                                                                                         |
| -------- | -------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `J14001` | `extends-class`                                          | an enum names a class in `extends`                                                                                                                                                                             |
| `J14001` | `extends-interface`                                      | an enum names an interface in `extends`                                                                                                                                                                        |
| `J14001` | `extends-undeclared-name`                                | an enum names an undeclared type in `extends`                                                                                                                                                                  |
| `J14002` | `extends-class`                                          | a record names a class in `extends`                                                                                                                                                                            |
| `J14002` | `extends-interface`                                      | a record names an interface in `extends`                                                                                                                                                                       |
| `J14002` | `extends-undeclared-name`                                | a record names an undeclared type in `extends`                                                                                                                                                                 |
| `J14003` | `no-parameter-constructor`                               | an interface declares a constructor with no parameters                                                                                                                                                         |
| `J14003` | `constructor-with-parameters`                            | an interface declares a constructor with parameters                                                                                                                                                            |
| `J14003` | `constructor-in-nested-class`                            | near miss: a class nested in an interface declares a constructor                                                                                                                                               |
| `J14003` | `constructor-in-enum`                                    | near miss: an enum declares a constructor                                                                                                                                                                      |
| `J14004` | `element-with-body`                                      | an annotation interface element has a method body                                                                                                                                                              |
| `J14004` | `anonymous-class-method-in-field`                        | near miss: an annotation interface's field initializer holds an anonymous class whose method has a body                                                                                                        |
| `J14004` | `after-failed-parse`                                     | an annotation member with a body in a file whose parse failed, which javac reports past the parse error                                                                                                        |
| `J14006` | `instance-field`                                         | a record body declares a field without `static`                                                                                                                                                                |
| `J14006` | `final-instance-field`                                   | a record body declares a `final` field without `static`                                                                                                                                                        |
| `J14006` | `static-field`                                           | near miss: a record body declares a `static` field                                                                                                                                                             |
| `J14006` | `syntax-error-in-initializer`                            | near miss: `int area = 1 + ;` in a record body, where javac's syntax error in the initializer comes first and hides the check                                                                                  |
| `J14006` | `beside-later-stage-errors`                              | an instance field beside a type mismatch, which is reported too                                                                                                                                                |
| `J14008` | `source-interface`                                       | `new` names an interface declared in source                                                                                                                                                                    |
| `J14008` | `jdk-interface`                                          | `new` names a JDK interface                                                                                                                                                                                    |
| `J14008` | `abstract-class`                                         | `new` names an `abstract` class                                                                                                                                                                                |
| `J14008` | `enum`                                                   | `new` names an enum                                                                                                                                                                                            |
| `J14008` | `anonymous-subclass`                                     | near miss: `new` with a class body subclasses an abstract class or a JDK interface                                                                                                                             |
| `J14008` | `constant-of-enum-marked-abstract`                       | a constant without a class body, with and without arguments, of an enum another constant's body leaves abstract                                                                                                |
| `J14008` | `lombok-super-builder-is-abstract`                       | `new Base.BaseBuilder()` creates `@SuperBuilder`'s abstract builder, while `Sub.builder()...build()` goes through its concrete one (REQ-1492)                                                                  |
| `J14008` | `constant-of-enum-not-marked-abstract`                   | near miss: a constant without a class body of an enum that implements the method its other constant's body overrides                                                                                           |
| `J14008` | `sealed-kotlin-class`                                    | `new` of a Kotlin sealed class, abstract on the JVM                                                                                                                                                            |
| `J14009` | `class-in-implements`                                    | a class names a class in `implements`                                                                                                                                                                          |
| `J14009` | `interface-extends-class`                                | an interface names a class in `extends`                                                                                                                                                                        |
| `J14009` | `local-class-as-interface`                               | a local class names another local class in `implements`                                                                                                                                                        |
| `J14030` | `local-interface-as-superclass`                          | a local class names a local interface in `extends`                                                                                                                                                             |
| `J14009` | `class-among-interfaces`                                 | a class names a class beside an interface in `implements`                                                                                                                                                      |
| `J14030` | `interface-in-extends`                                   | a class names a source interface in `extends`                                                                                                                                                                  |
| `J14030` | `jdk-interface-in-extends`                               | a class names a JDK interface in `extends`                                                                                                                                                                     |
| `J14009` | `jdk-class-in-implements`                                | a class names a JDK class in `implements`                                                                                                                                                                      |
| `J14009` | `qualified-class-beside-interface`                       | near miss: a class extends a qualified nested class named like a top-level interface                                                                                                                           |
| `J14009` | `nested-interface-shadows-class`                         | near miss: nested classes implement a member interface that shadows a top-level class                                                                                                                          |
| `J14010` | `class-extends-enum`                                     | a class names an enum in `extends`                                                                                                                                                                             |
| `J14010` | `class-superclass`                                       | near miss: a class extends a class beside an enum declaration                                                                                                                                                  |
| `J14010` | `nested-class-shadows-enum`                              | near miss: a nested class's simple name shadows a top-level enum                                                                                                                                               |
| `J14010` | `qualified-class-beside-enum`                            | near miss: a class extends a qualified nested class named like a member enum                                                                                                                                   |
| `J14010` | `closed-subclass-of-sealed-enum`                         | a `final` and a `non-sealed` class of its compilation unit extend an enum one of whose constants has a class body                                                                                              |
| `J14010` | `local-enum-superclass`                                  | a local class extends a locally declared enum                                                                                                                                                                  |
| `J14018` | `enum-with-constant-body-extended`                       | a class of its compilation unit that is neither `final`, `sealed` nor `non-sealed` extends an enum one of whose constants has a class body                                                                     |
| `J14016` | `subclass-of-sealed-enum-in-another-file`                | a class in another compilation unit extends an enum one of whose constants has a class body                                                                                                                    |
| `J14011` | `public-object-method-name`                              | a record component is named like a public `Object` method                                                                                                                                                      |
| `J14011` | `protected-object-method-name`                           | a record component is named `clone`                                                                                                                                                                            |
| `J14011` | `object-method-with-a-parameter`                         | near miss: a record component is named `equals`, an `Object` method that takes an argument                                                                                                                     |
| `J14033` | `throws-checked-exception`                               | a canonical constructor declares a checked exception                                                                                                                                                           |
| `J14033` | `throws-unchecked-exception`                             | a canonical constructor declares an unchecked exception                                                                                                                                                        |
| `J14033` | `throws-error`                                           | a canonical constructor declares an `Error`                                                                                                                                                                    |
| `J14013` | `wrong-return-type`                                      | an accessor's return type differs from its component's type                                                                                                                                                    |
| `J14013` | `not-public`                                             | an accessor isn't `public`                                                                                                                                                                                     |
| `J14013` | `declares-throws`                                        | an accessor declares `throws`                                                                                                                                                                                  |
| `J14013` | `matching-public-accessor`                               | near miss: a `public` accessor returns its component's type                                                                                                                                                    |
| `J14039` | `permits-itself`                                         | a sealed interface lists itself in `permits`                                                                                                                                                                   |
| `J14040` | `permits-non-subclass`                                   | a sealed class lists a class that doesn't extend it                                                                                                                                                            |
| `J14040` | `local-non-subclass-in-permits`                          | a member sealed class lists a non-subclass in `permits`                                                                                                                                                        |
| `J14031` | `less-access-than-record`                                | a package-private compact constructor of a public record                                                                                                                                                       |
| `J14032` | `type-parameters`                                        | a canonical constructor declares `<T>`                                                                                                                                                                         |
| `J14034` | `invokes-another-constructor`                            | a canonical constructor calls `super()`                                                                                                                                                                        |
| `J14035` | `parameter-name-mismatch`                                | a canonical constructor's parameter is named `y` for component `x`                                                                                                                                             |
| `J14036` | `compact-returns`                                        | a compact constructor holds `return;`                                                                                                                                                                          |
| `J14012` | `valid-canonical-and-other-constructors`                 | near miss: a public compact constructor with a `return` only in a lambda, a delegating non-canonical constructor, and an explicit canonical one                                                                |
| `J14013` | `static-accessor`                                        | a `public static` method named like a component                                                                                                                                                                |
| `J14013` | `generic-accessor`                                       | a `public <T>` method named like a component                                                                                                                                                                   |
| `J14015` | `permits-on-unsealed-class`                              | a class that isn't `sealed` declares `permits`                                                                                                                                                                 |
| `J14038` | `permits-entry-listed-twice`                             | a `permits` clause that lists one subclass twice                                                                                                                                                               |
| `J14037` | `type-variable-entry`                                    | `permits T` where `T` is an enclosing class's type parameter                                                                                                                                                   |
| `J14037` | `member-type-shadows-type-variable`                      | near miss: `permits T` in a member class names the member type that shadows the enclosing class's type parameter                                                                                               |
| `J14015` | `listed-direct-subclass`                                 | near miss: `permits` lists only direct subtypes, including an enum implementing a sealed interface inside a local class                                                                                        |
| `J14016` | `unlisted-subclass`                                      | a class extends a sealed class whose `permits` doesn't list it                                                                                                                                                 |
| `J14016` | `declaration-shadowed-by-inherited-member`               | the unpermitted subclass has the same name as a member type it inherits                                                                                                                                        |
| `J14016` | `unlisted-implementation`                                | a class implements a sealed interface whose `permits` doesn't list it                                                                                                                                          |
| `J14016` | `listed-subclass`                                        | near miss: `final` and `non-sealed` subclasses the `permits` clause lists                                                                                                                                      |
| `J14016` | `jdk-sealed-interface`                                   | a class implements the JDK's sealed `ConstantDesc`, whose `PermittedSubclasses` doesn't list it                                                                                                                |
| `J14016` | `implicit-permits`                                       | near miss: classes of a sealed interface's own compilation unit implement it, with no `permits` clause                                                                                                         |
| `J14016` | `supertype-shadowed-by-own-member`                       | near miss: `class Shapes extends Shape` declares a sealed member class `Shape`; the `extends` clause, outside the body, names the top-level `Shape` (JLS 6.3)                                                  |
| `J14016` | `qualified-permits-entry-names-a-member-type`            | near miss: `permits Ingredient.Item` names a member type through its enclosing type, which resolves in the declaring class's scope (JLS 6.5.5.2)                                                               |
| `J14016` | `jdk-sealed-interface-below-source-17`                   | near miss: a class implements the JDK's `ConstantDesc` at source 16, where javac reads no `PermittedSubclasses`                                                                                                |
| `J14017` | `sealed-class-without-subclass`                          | a `sealed` class with no `permits` clause has no subclass in its compilation unit                                                                                                                              |
| `J14017` | `permits-clause-below-release-17`                        | `sealed class Shape permits Shape, Unrelated {}` at release 16, where the clause is unread and no class of the file extends `Shape`                                                                            |
| `J14017` | `implicitly-permitted-nested-subtypes`                   | near miss: a sealed interface's own member types implement it                                                                                                                                                  |
| `J14018` | `permitted-class-not-closed`                             | a class a sealed interface permits is neither `final`, `sealed` nor `non-sealed`                                                                                                                               |
| `J14018` | `closed-permitted-subtypes`                              | near miss: the permitted subtypes are `final`, `non-sealed` or a record                                                                                                                                        |
| `J14019` | `instance-initializer-in-an-interface`                   | an instance initializer block in an interface                                                                                                                                                                  |
| `J14019` | `static-initializer-in-an-interface`                     | a static initializer block in an interface                                                                                                                                                                     |
| `J14019` | `initializers-in-a-class-and-an-enum`                    | near miss: static and instance initializers in a class and an enum                                                                                                                                             |
| `J14020` | `final-component`                                        | a `final` record component                                                                                                                                                                                     |
| `J14020` | `private-component`                                      | a `private` record component                                                                                                                                                                                   |
| `J14020` | `annotated-components`                                   | near miss: an annotated component and a variable arity component                                                                                                                                               |
| `J14020` | `non-sealed-component`                                   | a `non-sealed final` component, reported at `non`                                                                                                                                                              |
| `J14021` | `class-extends-record`                                   | `class Tuple extends Record`                                                                                                                                                                                   |
| `J14021` | `local-explicit-record-superclass`                       | a local class explicitly extends `java.lang.Record`                                                                                                                                                            |
| `J14021` | `local-explicit-enum-superclass`                         | a local class explicitly extends `java.lang.Enum`                                                                                                                                                              |
| `J14021` | `annotated-class-extends-record`                         | an annotated `class Tuple extends Record`, reported at the `class` keyword's line                                                                                                                              |
| `J14021` | `class-extends-record-without-its-methods`               | `class Tuple extends Record {}`, whose unimplemented abstract methods javac doesn't report, because it keeps one error per position                                                                            |
| `J14021` | `class-extends-enum`                                     | `class Colors extends Enum<Colors>`                                                                                                                                                                            |
| `J14021` | `record-and-enum-declarations`                           | near miss: a record and an enum declaration, and a class extending `Object`                                                                                                                                    |
| `J14022` | `enum-overrides-finalize`                                | an enum declaring `protected void finalize()`                                                                                                                                                                  |
| `J14022` | `finalize-overload-and-class-finalize`                   | near miss: an enum's `finalize(int)` and a class's `finalize()`                                                                                                                                                |
| `J14023` | `non-sealed-class-of-an-open-superclass`                 | a `non-sealed` class extending a class that is not sealed                                                                                                                                                      |
| `J14023` | `declaration-shadowed-by-inherited-member`               | a non-sealed class with an open superclass inherits a member type of its own name                                                                                                                              |
| `J14023` | `non-sealed-interface-of-an-open-superinterface`         | a `non-sealed` interface extending an interface that is not sealed                                                                                                                                             |
| `J14023` | `sealed-direct-supertype`                                | near miss: a `non-sealed` class and interface whose direct supertype is sealed                                                                                                                                 |
| `J14024` | `local-class-of-a-sealed-interface`                      | a local class implementing a sealed interface                                                                                                                                                                  |
| `J14024` | `anonymous-class-of-a-sealed-interface`                  | an anonymous class of a sealed interface                                                                                                                                                                       |
| `J14024` | `local-class-extends-a-sealed-class`                     | a local class extending the sealed class whose method declares it                                                                                                                                              |
| `J14024` | `indirectly-local-sealed-subtypes`                       | classes, records, and interfaces nested inside a local class, or extending an implicitly sealed local enum, extend a sealed supertype                                                                          |
| `J14009` | `class-as-additional-bound`                              | a type variable bounded by `Base & Other`, both classes                                                                                                                                                        |
| `J14009` | `member-type-as-additional-bound`                        | an additional bound names a class that is a member of the class around it and shadows its type variable                                                                                                        |
| `J14009` | `interfaces-as-additional-bounds`                        | near miss: bounds whose first is a class or `Object` and the rest interfaces                                                                                                                                   |
| `J14012` | `parameter-type-erases-to-component-type`                | a constructor taking a raw `List` in a record whose component is a `List<String>`, or whose variable-arity syntax differs from the component                                                                   |
| `J14012` | `canonical-record-ctor-nested-type-arg`                  | near miss: a canonical constructor taking `Map<String, Item>` in a record whose component is a `Map<String, OuterResult.Item>`, where `Item` names the same member type the record inherits from `OuterResult` |
| `J14012` | `canonical-record-ctor-enclosing-type`                   | parameterized enclosing class of a constructor parameter differs from the component                                                                                                                            |
| `J14013` | `enclosing-type-arguments`                               | a record accessor returns the same member type with different enclosing type arguments                                                                                                                         |
| `J14013` | `explicit-receiver-accessor`                             | an incompatible accessor return type even though the method writes an explicit receiver                                                                                                                        |
| `J14022` | `explicit-receiver-finalizer`                            | an enum finalizer writes a receiver parameter                                                                                                                                                                  |
| `J14025` | `no-main-method`                                         | a compact source file declaring one method, not `main`                                                                                                                                                         |
| `J14025` | `main-of-the-wrong-shape`                                | a private `main()`, an `int main(String[])` and a `main(int)`                                                                                                                                                  |
| `J14025` | `launchable-main-method`                                 | near miss: a field and a `void main(String...)`                                                                                                                                                                |
| `J14026` | `non-canonical-constructor-without-this-call`            | a constructor `Point(int x)` of `record Point(int x, int y)` assigning the fields                                                                                                                              |
| `J14026` | `non-canonical-constructor-delegates`                    | near miss: non-canonical constructors that call `this(...)`                                                                                                                                                    |
| `J14026` | `canonical-constructor-written-with-other-names`         | near miss: a canonical constructor and accessors whose types are written qualified or imported where the components' aren't, compared by resolved erasure (REQ-6867)                                           |
| `J14026` | `nested-record-components`                               | near miss: the canonical constructor of a record declaring a nested record, whose components are not the outer record's (JLS 8.10.1, REQ-6875)                                                                 |
| `J14027` | `permitted-subtype-in-another-package`                   | a sealed class of package `shapes` permits `circles.Circle`, in the unnamed module                                                                                                                             |
| `J14027` | `permitted-subtype-in-the-same-package`                  | near miss: the permitted subtypes share the sealed class's package                                                                                                                                             |
| `J14027` | `permitted-subtype-in-another-package-of-a-named-module` | near miss: both packages are patched into `java.base`                                                                                                                                                          |
| `J14028` | `enum-with-type-parameters`                              | `enum Shade<T>`                                                                                                                                                                                                |
| `J14029` | `sealed-local-class`                                     | a local class declared `sealed`                                                                                                                                                                                |
| `J14029` | `non-sealed-local-class`                                 | a local class declared `non-sealed`                                                                                                                                                                            |
| `J14029` | `other-local-class-modifiers`                            | near miss: `final` and `abstract` local classes, and a local variable named `sealed`                                                                                                                           |
| `J14029` | `other-local-kinds`                                      | a local enum and a local interface declared `sealed` or `non-sealed`                                                                                                                                           |
| `J14024` | `local-class-of-an-unsealed-supertype`                   | near miss: a local and an anonymous class of a `non-sealed` subinterface                                                                                                                                       |

## Failure paths

Each failure enters the declaration best-effort so its API and members
continue resolving without cascading errors.

| Code               | Recovery                                                                                               | `quickfix` code action                         |
| ------------------ | ------------------------------------------------------------------------------------------------------ | ---------------------------------------------- |
| `J14001`, `J14002` | Ignore the stray `extends` clause and skip resolving its types when entering the enum or record.       | Remove the `extends` clause.                   |
| `J14003`           | Ignore the constructor when entering the interface.                                                    | Remove the constructor.                        |
| `J14004`           | Enter the annotation element without its body.                                                         | Remove the body, adding a `default` if needed. |
| `J14005`           | Ignore the instance initializer block when entering the record.                                        | Move the logic into the canonical constructor. |
| `J14006`           | Ignore the instance field when entering the record.                                                    | Move into the record header or mark `static`.  |
| `J14008`           | Type the instantiation expression as the target type `X` so downstream uses stay typed.                | —                                              |
| `J14009`           | Enter the supertype with the corrected role (treating `extends I` as `implements I` for an interface). | —                                              |
| `J14030`           | Enter the supertype with the corrected role (treating `extends I` as `implements I` for an interface). | —                                              |
| `J14010`           | Enter the enum and subclass best-effort so members keep resolving.                                     | —                                              |
| `J14011`           | Enter the component and synthesized accessor anyway.                                                   | —                                              |
| `J14012`           | Enter the canonical constructor regardless of the violated constraint.                                 | —                                              |
| `J14031`           | Enter the canonical constructor regardless of the violated constraint.                                 | —                                              |
| `J14032`           | Enter the canonical constructor regardless of the violated constraint.                                 | —                                              |
| `J14033`           | Enter the canonical constructor regardless of the violated constraint.                                 | —                                              |
| `J14034`           | Enter the canonical constructor regardless of the violated constraint.                                 | —                                              |
| `J14035`           | Enter the canonical constructor regardless of the violated constraint.                                 | —                                              |
| `J14036`           | Enter the canonical constructor regardless of the violated constraint.                                 | —                                              |
| `J14013`           | Keep the declared accessor signature and synthesized component type.                                   | —                                              |
| `J14015`           | Drop the invalid entry from the permitted set and continue checking remaining entries.                 | —                                              |
| `J14037`           | Drop the invalid entry from the permitted set and continue checking remaining entries.                 | —                                              |
| `J14038`           | Drop the invalid entry from the permitted set and continue checking remaining entries.                 | —                                              |
| `J14039`           | Drop the invalid entry from the permitted set and continue checking remaining entries.                 | —                                              |
| `J14040`           | Drop the invalid entry from the permitted set and continue checking remaining entries.                 | —                                              |
| `J14016`–`J14018`  | Keep the sealed hierarchy and subtypes entered for member and type resolution.                         | —                                              |
| `J14019`           | Ignore the initializer block when entering the interface.                                              | —                                              |
| `J14020`           | Ignore the disallowed modifier and keep the record component entered.                                  | —                                              |
| `J14021`           | Enter the class without treating it as a record or enum declaration.                                   | —                                              |
| `J14022`           | Keep the `finalize` declaration on the enum without further cascade.                                   | —                                              |
| `J14023`, `J14024` | Keep the class or interface declaration entered for downstream resolution.                             | —                                              |
| `J14025`           | Keep the implicit class and all its declared members entered for analysis.                             | —                                              |
| `J14026`           | Keep the non-canonical constructor entered for body and overload analysis.                             | —                                              |
| `J14027`           | Keep the permitted subtype relationship entered for hierarchy resolution.                              | —                                              |
| `J14041`           | Keep the permitted subtype relationship entered for hierarchy resolution.                              | —                                              |
| `J14028`, `J14029` | Ignore the enum type parameters or local-class sealed modifier and continue entering the declaration.  | —                                              |
