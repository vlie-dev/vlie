---
id: SPC-0330
artifact: spec
status: live
revised: 2026-12-24
states:
  [
    REQ-5869,
    REQ-1395,
    REQ-1396,
    REQ-1397,
    REQ-1398,
    REQ-1399,
    REQ-1400,
    REQ-1401,
    REQ-1402,
    REQ-1403,
    REQ-1404,
    REQ-1405,
    REQ-1406,
    REQ-1407,
    REQ-1408,
    REQ-1409,
    REQ-1410,
    REQ-1411,
    REQ-1412,
    REQ-1413,
    REQ-1414,
    REQ-1415,
    REQ-7116,
    REQ-7117,
    REQ-8893,
    REQ-8894,
    REQ-8895,
    REQ-8897,
    REQ-8900,
    REQ-8901,
    REQ-0794,
    REQ-0796,
    REQ-8903,
    REQ-1447,
    REQ-1448,
    REQ-1456,
    REQ-1457,
    REQ-1458,
    REQ-1459,
    REQ-1470,
    REQ-1471,
    REQ-1472,
    REQ-1473,
    REQ-1474,
    REQ-1484,
    REQ-1485,
    REQ-1490,
    REQ-1491,
    REQ-1492,
    REQ-1493,
    REQ-1494,
    REQ-1495,
    REQ-1496,
    REQ-1497,
    REQ-1498,
    REQ-1499,
    REQ-1509,
    REQ-6219,
    REQ-0663,
    REQ-0665,
    REQ-0666,
    REQ-0778,
    REQ-0779,
    REQ-0780,
    REQ-0781,
    REQ-0782,
    REQ-0783,
    REQ-0784,
    REQ-0785,
    REQ-0786,
    REQ-0787,
    REQ-0788,
    REQ-0789,
    REQ-0790,
    REQ-0791,
    REQ-0792,
    REQ-0793,
    REQ-0795,
  ]
---

# Starlark extension engine (`vlie-starlark`)

## Status

| Aspect               | Current state                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                         |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                       |
| Owning crates        | `crates/vlie-ext-abi` (versioned data model, host contract), `crates/vlie-starlark` (host implementation, runtime, manifest, Starlark conversion), `crates/vlie-def/src/extensions.rs` (Salsa adapter), `crates/vlie-workspace/src/extensions.rs` (discovery and config loading), `crates/vlie-salsa/src/db.rs` (`ActiveExtensions`, host), `inputs.rs` (`ExtensionConfigFiles`), `crates/vlie-analysis/src/semantic/java/extensions.rs` (`J33058`–`J33060`), `crates/vlie-lsp/src/watch.rs` (live config watching and reload), `extensions/lombok/` (bundled plugin) |

Java processor plugins (API `2.0.0`), the bundled Lombok extension,
manifest validation, and live configuration watching operate across
`vlie check` and `vlie lsp`.

## Scope

This specification defines Vlie's Starlark extension engine for Java
processor plugins (API `2.0.0`): its manifest format, discovery and
activation rules, sandboxed evaluation model, Salsa query integration,
live configuration watching, and plugin API, with Lombok as its bundled
extension (`SPC-0331`). Built-in compiler-mirror diagnostics and the
built-in `Lint` catalog stay in Rust (`REQ-1412`) because they need
direct Salsa query access to resolution, inference, and CFG internals
withheld from the untrusted-code sandbox, run on every `vlie check`, and
running built-ins inside Starlark would invert the trust boundary for no
incrementality gain. `.vlie.toml` schema parsing lives in `SPC-0770`.
The stability window for the API version is set by `SPC-0785`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Pipeline overview

```mermaid
flowchart LR
 Disk[".vlie/extensions/ + bundled extensions/"] --> Ws["vlie-workspace::extensions"]
 Cfg["Extension config files + imports"] --> Ws
 Toml[".vlie.toml [extensions]"] --> Ws
 Ws --> Inputs["Salsa inputs: ActiveExtensions, ExtensionConfigFiles"]
 Inputs --> Def["vlie-def::extensions (java_declarations, extension_config)"]
 Ws --> Star["vlie-starlark (StarlarkHost, Manifest, Extension, prelude.star)"]
 Def -->|"Db::extension_host"| Host["ExtensionHost"]
 Star -->|"implements"| Host
 Abi["vlie-ext-abi (ClassDecl, PluginOutput, PluginFailure, API_VERSION)"] -.->|"data model"| Def
 Abi -.->|"data model"| Star
 Def --> HirCfg["vlie-hir / vlie-cfg (field_init, default ctor)"]
 Def --> Res["vlie-resolve (field constants, WrittenNames)"]
 Def --> Inf["vlie-infer (processor_facts, delegates)"]
 Def --> Ana["vlie-analysis (J33058, J33059, J33060)"]
 Lsp["vlie-lsp::workspace (file watchers)"] --> Inputs
```

`vlie-ext-abi` owns the `ExtensionHost: Send + Sync` interface,
structural `ActiveExtensions` and `ExtensionInfo` descriptors, and the
data model every extension runtime shares: the declaration view a plugin
reads (`ClassDecl` and its member declarations), the member outputs
(`Member` and the `*Out` types), the facts (`Fact`), the plugin output
(`PluginOutput`), typed evaluation failure (`PluginFailure`) and call
outcome (`CallError`), and the interface version (`API_VERSION`). It
depends on no Vlie crate and on no runtime, Salsa, or `rowan`, so code
that reads a plugin's output needs no Starlark.

`vlie-starlark` depends on `vlie-ext-abi` and no other Vlie crate; it
owns the manifest parser (`manifest.rs`), the Starlark prelude
(`prelude.star`), conversion between Starlark values and the data model
(`convert.rs`), and the metered evaluator (`engine.rs`).
`vlie-def/src/extensions.rs` adapts `ItemTree` declarations to and from
the `vlie_ext_abi` types inside tracked Salsa queries, and
`vlie-workspace/src/extensions.rs` loads extension sources and
configuration files and installs the immutable `StarlarkHost`
identically for `vlie check` and `vlie lsp` (`REQ-1457`).

### Packaging, manifest, and API versioning

An extension is a directory containing a `vlie-extension.toml` manifest
and the `.star` entry file it names (`REQ-1456`):

```toml
[extension]
id = "lombok"
version = "1.5.0"
api = ">=1.5, <2.0"
kinds = ["plugin"]
description = "What Lombok 1.18 gives a Java class"

[plugin]
entry = "lombok.star"
config = ["lombok.config"]
config_import = "import"

[enable]
processor = "lombok.launch.AnnotationProcessorHider$AnnotationProcessor"
library = "org.projectlombok:lombok"
library_versions = ">=1.18.0, <1.19.0"
```

`Manifest::parse` (`crates/vlie-starlark/src/manifest.rs`) validates
every manifest as untrusted input with `#[serde(deny_unknown_fields)]`
before any Starlark runs:

- `extension.id`: 1–64 ASCII characters drawn from lowercase letters,
  digits, `-`, and `_`.
- `extension.version`: valid SemVer.
- `extension.api`: valid SemVer range that must match either
  `vlie_ext_abi::API_VERSION` (`2.0.0`) or the supported interface
  version `1.5.0`, or the extension is refused. Minor API versions add
  `cls` fields, kinds, or constructors; major versions may remove or
  rename them. The version check reads this range alone.
  `vlie_ext_abi::ApiVersion::supports` is a separate predicate that
  compares two interface versions: they are compatible when their major
  versions are equal, whatever their minor versions (`REQ-1432`). It
  decides nothing about which extensions or major versions a release
  loads, and `Manifest::parse` doesn't call it.
- `extension.kinds`: non-empty list accepting `"plugin"`.
- `plugin.entry`: relative `.star` path inside the extension directory
  with no `..`, `.`, `\`, `:`, or leading `/`, reached through no
  symbolic link, and at most `MAX_SOURCE_BYTES` (1 MiB).
- `plugin.config`: optional list of bare file names (1–64 chars, no
  separators, `:`, or `\0`), such as `["lombok.config"]`.
- `plugin.config_import`: optional single alphabetic word (1–32 chars),
  such as `"import"`.
- `enable`: must specify either `processor` (a valid dotted binary class
  name) or `always = true` (mutually exclusive). Optional `library`
  (`group:artifact`) and `library_versions` (SemVer range, defaulting to
  `*`) are parsed and validated by `Manifest::parse`, while activation
  checks `processor` or `always`.

Invalid manifests return a typed `ManifestError` with a human-readable
refusal reason. The `extension_manifest` fuzz target exercises the
parser and checks refusal reasons and rejection of unknown keys on input
seeded by the bundled manifest (see `SPC-0790`).

### Discovery and activation

`vlie_workspace::extensions::collect_extensions` and `apply_extensions`
load the Starlark host and install its structural `ActiveExtensions`
Salsa input for both `vlie check` (`crates/vlied/src/lib.rs`) and
`vlie lsp` (`crates/vlie-lsp/src/server.rs`):

| Source         | Location                                         | Loading                                                                                                                 |
| -------------- | ------------------------------------------------ | ----------------------------------------------------------------------------------------------------------------------- |
| Bundled        | `extensions/<id>/` compiled into `vlie-starlark` | Listed by `StarlarkHost::bundled_sources` (`extensions/lombok/`)                                                        |
| In the project | `.vlie/extensions/<dir>/vlie-extension.toml`     | Read in trusted workspaces at startup, each daemon workspace call, and config or trust reload; sorted by directory path |

No user-level extension directory is read. The loader checks workspace
trust before reading or evaluating any in-project extension, including
processors (REQ-0792). CLI checks consult the per-user list; the
language server uses the first folder’s client trust policy or the
per-user list when the client supplies no decision. Untrusted extension
directories are named in a single notice, and bundled extensions remain
available. The notice explains that diagnostics about generated members
may be wrong until trust is granted and names the grant method for the
active trust policy. In a trusted workspace, an in-project extension
with the same `id` as a bundled extension replaces the bundled one; two
in-project extensions declaring the same `id` are both refused.
`StarlarkHost::load_source` also refuses an id already installed on the
host and retains the first extension and its descriptor. Refused
manifests and duplicate IDs are logged and returned as
`RefusedExtension`s, which `vlie check` prints as warnings on stderr and
`vlie lsp` logs (`REQ-1459`).

The daemon's session checks per-user trust each call, rebuilds when it
changes, and applies the same validation and skipped-extension reporting
before each warm request. `set_extension_host` replaces the host and its
structural `ActiveExtensions` input only when their identities or
options change. `apply_extensions` keeps the existing
`ExtensionConfigFiles` input when present, setting each field only when
its value changes, so unchanged definitions retain their Salsa memos. A
manifest or entry change updates the loaded host before the request
reads it (`REQ-0664`).

`vlie_def::extensions::enabled_extensions(db, file)` determines which
loaded plugins run on a `SourceFile` (`REQ-1446`):

1. Non-Java files always get an empty list (`REQ-1447`).
2. If `.vlie.toml`'s `[extensions].disable` lists the extension `id`, it
   never runs.
3. Otherwise, if `[extensions].enable` lists the `id`, or the manifest
   declares `always = true`, it runs.
4. Otherwise (`Enable::Processor(binary_name)`), it runs when the file's
   compilation does not pass `-proc:none` or `--processor-module-path`,
   any `-processor` list includes `binary_name`, and the compilation's
   processor path (or its class path when it has no processor path)
   contains an archive listing `binary_name` under
   `META-INF/services/javax.annotation.processing.Processor`.

### Sandbox and evaluation limits

The threat model that states what an extension may reach, the actors,
and the test for each limit is `SPC-0332`.

`crates/vlie-starlark/src/engine.rs` evaluates Starlark on
`starlark = "=0.14.3"` (an exact pin, because which calls the bytecode
compiler inlines decides which calls tick) inside an isolated temporary
heap per call:

| Constraint           | Current value / mechanism                                                                                                     |
| -------------------- | ----------------------------------------------------------------------------------------------------------------------------- |
| Dialect              | `Dialect::Standard` with `enable_load: false` (single entry file; no `load`)                                                  |
| Globals              | Standard Starlark globals + `LibraryExtension::StructType` + `prelude.star`                                                   |
| Ambient capabilities | No filesystem, network, clock, RNG, or cross-call global mutation (`REQ-1399`)                                                |
| Tick budget          | `Budget::default.ticks = 82_430`; one tick is one function call or one loop or comprehension iteration (`set_max_tick_count`) |
| Heap budget          | `Budget::default.heap_bytes = 10 MiB` of peak heap plus frozen heap (`set_max_heap_size`)                                     |
| Cancellation         | `members_within` takes a probe that the evaluator asks (`set_check_cancelled`)                                                |
| Entry source         | `MAX_SOURCE_BYTES` (1 MiB) and `MAX_EXPRESSION_DEPTH` (500 tokens of expression depth), checked before parsing                |
| Result size          | `MAX_OUTPUT_ITEMS = 10_000` members and facts per call                                                                        |
| Call stack depth     | `MAX_CALL_STACK = 200`                                                                                                        |
| Output nesting depth | `MAX_DEPTH = 32` for types, annotations, and nested classes (`convert.rs`)                                                    |
| Report message cap   | 1,000 bytes for `report` and `report_uses` messages (`convert.rs`)                                                            |

Each evaluator runs under `Budget::default` or, for a call, the budget
`members_within` is given: the prelude's and the entry file's while
`Extension::load` loads a plugin, and the one of each `members(cls)`
call. The evaluator checks the tick and heap limits every 1,000 ticks
and when an evaluation ends, so a single statement that allocates past
the heap budget fails too. A budget of no ticks or no bytes fails before
anything runs. After a failed evaluation, `budget_failure` in
`engine.rs` compares the evaluator's tick count and peak heap with the
budget to tell a passed budget from the plugin's own error: a load
reports `LoadError::Budget`, and a call `PluginFailure::StepBudget` or
`PluginFailure::HeapBudget`. Vlie meters ticks and heap bytes rather
than wall-clock time, so the same input has the same outcome across
machine speeds and load (`REQ-1402`). The trade-off is that neither
limit bounds wall-clock latency (`REQ-1395`, `REQ-1396`): a native
builtin such as `sorted` on a large list costs one tick however long it
runs, and only the heap limit bounds it.

Only a `members(cls)` call can be cancelled; loading is bounded by its
budget alone. `Extension::members_within` asks its cancellation probe at
the same checks and returns `CallError::Cancelled`, never a
`PluginFailure`, once it answers `true`. The `plugin_outputs` adapter
passes its probe through `ExtensionHost` to `StarlarkHost`. The probe
calls `unwind_if_revision_cancelled` inside `salsa::Cancelled::catch`,
so no unwind crosses a plugin's frames; after the evaluator is dropped
the adapter calls it again to unwind the query, so a cancelled run is
not memoized and the next run calls the plugin again.

#### Budget calibration

The default tick budget is ten times the largest tick count of one
Lombok `members(cls)` call, and the 10 MiB heap budget is above the
largest peak heap. Measured with `starlark` 0.14.3 on a Linux aarch64
container (OrbStack, 16 cores, 54 GiB, Rust 1.100.1):

| Input                                                                                                                                                                    | Calls | Largest tick count | Largest peak heap |
| ------------------------------------------------------------------------------------------------------------------------------------------------------------------------ | ----- | ------------------ | ----------------- |
| Lombok gold fixtures                                                                                                                                                     | 468   | 859                | 35,264 bytes      |
| Corpus sources that use Lombok: `testcontainers-java`, `clickhouse-java`, `dnsjava`, `spring-boot`, `logbook`, `micronaut-core`, `shiro`, `querydsl`, `jdbi`, `nullaway` | 1,474 | 8,243              | 587,712 bytes     |

The corpus sources were checked at their pinned revisions without a
build sync, with Lombok enabled by `.vlie.toml`. A call's ticks grow
with the class: a class with `@Data`, `@Builder`, `@With` and both
all-arguments and no-arguments constructors takes about 190 ticks per
field, so the default covers about 430 such fields, and a larger class
reports `J33058`.

Every returned Starlark value crosses a strict validation boundary in
`convert.rs` (checking Java identifiers via `is_java_identifier`, access
levels, type shapes, and constant ranges) and a class-level validation
boundary in `vlie-def`'s `Checked::of` (checking slot bounds, causes,
field names, and annotations) so a plugin's output applies atomically or
not at all (`REQ-1448`).

### Processor plugin API (versions 1.0–2.0)

#### Registration and candidate selection

A plugin's entry file assigns one top-level frozen value using the
prelude constructor:

```python
PLUGIN = plugin(
 annotations = ["lombok.Getter", "lombok.Builder"],
 members = _members,
 local_types = {"lombok.val": "final", "lombok.var": "mutable"},
 helpers = ["lombok.experimental.Helper"],
 stripped_elements = ["onMethod_", "onParam_", "onConstructor_"],
)
```

- `annotations`: qualified annotation names making a Java class a
  candidate. `ClassDecl::mentions_any` checks annotations on the class
  itself, its fields, properties, record components, methods, and
  constructors. `vlie_def::extensions::WrittenNames` resolves plugin
  candidate annotations, local-class `helpers` annotations, and
  `report_uses` local types and annotations by the file's declarations
  and imports alone, ensuring candidate selection and body facts agree.
- `members(cls)`: called once per candidate Java class; returns a list
  of member structs and fact structs. A class is also a candidate when
  `cls.config` is non-empty (`Extension::applies_to`), so any class
  under a directory with a `plugin.config` file (such as a root
  `lombok.config`) becomes a candidate and parses its config per class.
- `local_types` (API 1.1): dict mapping a qualified type name to
  `"final"` or `"mutable"`; Java local variables and enhanced `for`
  variables with that written type infer their type from their
  initializer (`REQ-1471`), and `"final"` locals are checked as `final`
  (`J21006` / `J21002`, `REQ-1496`).
- `helpers` (API 1.2): qualified annotation names marking a Java local
  class whose methods resolve unqualified calls in subsequent statements
  of its block (`REQ-1494`). The latest `@Helper`-annotated local class
  declared before an unqualified call in an enclosing block (at any
  depth, including across lambdas and local or anonymous classes) wins
  over enclosing class methods.
- `stripped_elements` (API 1.2): element names stripped from the
  plugin's own annotations before `javac` reads them, suppressed from
  annotation-element checks.

#### Input model (`cls`)

`members(cls)` receives a frozen `struct` describing one class as its
source file declares it (`REQ-1447`, `REQ-1485`):

| Field               | Shape                                                                                                                                                                                                                                                                           |
| ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `name`              | Simple class name string                                                                                                                                                                                                                                                        |
| `kind`              | `"class"`, `"interface"`, `"enum"`, `"record"`, `"annotation"`, `"object"`, `"companion_object"`, `"value_class"`, `"fun_interface"`, `"type_alias"`, or `"file_facade"`                                                                                                        |
| `access`            | `"public"`, `"protected"`, `"package"`, `"private"`, or `"internal"`                                                                                                                                                                                                            |
| `modality`          | `"final"`, `"open"`, `"abstract"`, or `"sealed"`                                                                                                                                                                                                                                |
| `modifiers`         | List of modifier strings (`static`, `final`, `abstract`, `default`, `sealed`, `non-sealed`, `transient`, `volatile`, `native`, `synchronized`, `strictfp`, `open`, `data`, `inline`, `value`, `inner`, `lateinit`, `const`, `operator`, `infix`, `suspend`, `expect`, `actual`) |
| `annotations`       | List of annotation structs                                                                                                                                                                                                                                                      |
| `type_params`       | List of `struct(name, bounds)`                                                                                                                                                                                                                                                  |
| `fields`            | List of `struct(slot, name, type, access, modifiers, annotations, has_initializer)`                                                                                                                                                                                             |
| `record_components` | List of parameter structs `struct(name, type, annotations)`                                                                                                                                                                                                                     |
| `constructors`      | List of `struct(slot, params, access, annotations, type_params, throws)`                                                                                                                                                                                                        |
| `methods`           | List of `struct(slot, name, params, returns, access, modality, receiver, modifiers, annotations, type_params, throws)`. Kotlin unwritten return types are `None`; Java void remains a primitive type struct. Receiver is a type or `None`.                                      |
| `properties`        | List of `struct(slot, name, type, receiver, access, modality, modifiers, annotations, mutable, has_initializer)`; unwritten type and absent receiver are `None`.                                                                                                                |
| `nested`            | List of `struct(slot, name, kind)`                                                                                                                                                                                                                                              |
| `enclosing`         | Enclosing class simple names, outermost first; empty for a top-level class                                                                                                                                                                                                      |
| `package`           | Dotted package name, or `""`                                                                                                                                                                                                                                                    |
| `imports`           | List of `struct(path, static, star)`                                                                                                                                                                                                                                            |
| `superclass`        | Written superclass type struct, or `None`                                                                                                                                                                                                                                       |
| `interfaces`        | List of written superinterface type structs                                                                                                                                                                                                                                     |
| `config`            | List of `struct(dir, text, imports = [struct(path, text)])`, nearest directory first                                                                                                                                                                                            |

An annotation struct holds `name` (as written), `qualified_name`
(resolved from the file's declarations and imports, or `None`), and
`values` (a dict keyed by element name, `"value"` for positional
arguments). Captured element values map to `bool`, `str` (string literal
or enum constant simple name), class type structs (`Foo.class`), lists
(`{...}`), nested annotation structs (`@Deprecated`), or `None` for
other expressions.

An array type supplied by a plugin can omit `nullable` to use
`"unknown"`. A type struct is tagged by `kind`: `"class"` (`name`,
`args`, `nullable` in `"unknown" | "nullable" | "not_null"`),
`"primitive"` (`name` in Java primitives + `"void"`), `"array"`
(`element`, `nullable` with the same values as for a class),
`"wildcard"` (`bound` in `"extends" | "super" | None`, `type`),
`"intersection"` (`types`), `"function"` (`receiver`, `params`, `ret`,
`suspend`, `function_kind` in `"function" | "reflective"`, `nullable`),
or `"other"`. A source function type with context parameters is
represented as `"other"` because the extension function type has no
context field.

#### Output constructors (members, types, and facts)

The prelude (`crates/vlie-starlark/src/prelude.star`) provides
constructors for members, types, and facts across API versions `1.0`
through `2.0`:

| Constructor                                                                                                                                                                                                 | API     | Purpose and validation                                                                                                                                                                              |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `class_type(name, args = [], nullable = "unknown")`, `type_var(name)`, `primitive_type(name)`, `array_type(element, nullable = "unknown")`, `wildcard_type(bound = None, type = None)`                      | 1.0–1.1 | Type constructors (`wildcard_type` added in 1.1)                                                                                                                                                    |
| `param(name, type, annotations = [])`, `type_param(name, bounds = [])`, `annotation(name, values = {})`                                                                                                     | 1.0–1.2 | Parameter, type-parameter, and annotation constructors                                                                                                                                              |
| `method(name, returns, params = [], access = "public", static = False, type_params = [], cause = None, final = False, abstract = False, annotations = [])`                                                  | 1.0–1.2 | Synthetic bodyless method; fails if `abstract` is combined with `final` or `static` (`REQ-1492`)                                                                                                    |
| `constructor(params = [], access = "public", cause = None, annotations = [], assigns = None, origin = None)`                                                                                                | 1.0–1.3 | Synthetic constructor; API 1.3 `assigns` lists assigned class fields and `origin` names the cause annotation for `J21001`/`J21002` reporting (`REQ-1509`)                                           |
| `field(name, type, access = "private", static = False, final = False, cause = None, annotations = [], constant = None)`                                                                                     | 1.0–1.4 | Synthetic field; API 1.4 `constant` sets a JLS 4.12.4 constant value on a `static final` primitive or `java.lang.String` field (`REQ-5869`)                                                         |
| `nested_class(name, members = [], access = "public", static = True, type_params = [], cause = None, superclass = None, kind = "class", final = False, abstract = False, annotations = [], interfaces = [])` | 1.0–1.2 | Adds a nested `"class"`, `"interface"`, or `"enum"`, or merges non-clashing members into an existing nested class of that name; only `"class"` accepts `superclass`/`abstract`/`final` (`REQ-1492`) |
| `enum_constant(name, cause = None)`                                                                                                                                                                         | 1.2     | Enum constant inside a nested `"enum"`; fails anywhere else (`REQ-1492`)                                                                                                                            |
| `modify(slot = None, access = None, static = None, final = None, type = None, annotations = [], modality = None)`                                                                                           | 1.1–2.0 | Modifies a class or source member at a slot, preserving slot and FileAstId. Type applies to field slots only; modality is an optional 2.0 argument.                                                 |
| `function_type(params, ret, receiver = None, suspend = False, kind = "function", nullable = "unknown")`                                                                                                     | 2.0     | Function type with optional receiver, suspension, family and nullability.                                                                                                                           |
| `property(name, type, access = "public", modality = "final", modifiers = [], annotations = [], mutable = False, receiver = None)`                                                                           | 2.0     | Synthetic Kotlin property. Name is an unquoted Kotlin identifier with Unicode XID characters and no hard keyword; modifiers must be recognized declaration modifier strings.                        |
| `add_supertype(type)`                                                                                                                                                                                       | 2.0     | Adds a non-null class or function supertype.                                                                                                                                                        |
| `synthesize_companion(members = [])`                                                                                                                                                                        | 2.0     | Adds a companion with the supplied members.                                                                                                                                                         |
| `synthesize_object(name, members = [])`                                                                                                                                                                     | 2.0     | Adds a nested object with an unquoted Kotlin identifier and members.                                                                                                                                |
| `synthesize_top_level(declaration)`                                                                                                                                                                         | 2.0     | Adds a file-level declaration; constructors and enum constants are rejected.                                                                                                                        |
| `sneaky_throws(slot, types = [])`                                                                                                                                                                           | 1.1     | Exempts the method/constructor body at `slot` from `J23001` for `types` (or all checked exceptions when empty) (`REQ-1472`)                                                                         |
| `extension_methods(types, suppress_base_methods = True)`                                                                                                                                                    | 1.1–1.2 | Exposes public static methods of `types` as instance methods on their first parameter in the class's bodies, before or after base methods (`REQ-1473`, `REQ-1499`)                                  |
| `delegate(field, types = [], excludes = [])`                                                                                                                                                                | 1.1     | Grants the class public instance methods of `types` (or `field`'s type), excluding `Object` and `excludes`, for both calls and `J13008` (`REQ-1474`, `REQ-1495`)                                    |
| `report(message, cause = None, error = True, slot = None, annotation = None)`                                                                                                                               | 1.1–1.2 | Emits `J33059 ExtensionError` or `J33060 ExtensionWarning` at the cause, member `slot`, class, or matching `annotation` (`REQ-1490`)                                                                |
| `report_uses(name, message, error = True)`                                                                                                                                                                  | 1.2     | Emits `J33059` or `J33060` at each local variable whose written type means `name` and each annotation meaning `name` on locals, local classes, or parameters (`REQ-1490`)                           |

Key invariants and validation rules on plugin outputs:

- **Data, not callbacks**: Plugin facts (`modify`, `sneaky_throws`,
  `extension_methods`, `delegate`, `report`, `local_types`) are pure
  data computed from one file with unresolved written types, never
  Starlark callbacks invoked during inference. `vlie-def` performs no
  name or type resolution on facts; `plugin_outputs` and
  `java_declarations` are Salsa memos unaffected by body-only edits, and
  each downstream Java-only stage resolves written types in the class's
  scope. The fact constructors are a fixed set, and body effects are
  limited to `helpers`, `local_types`, and `report_uses`; no Starlark
  hook runs per body.
- **`cause` attribution and plugin annotations**: `cause` names a field
  of the class (or `None` for the class itself) and sets the synthetic
  member's `FileAstId` to that declaration so go-to-definition lands on
  the cause (`REQ-1449`). Annotations attached by a plugin carry an
  empty `TextRange` (no source tokens) with written names resolved
  lazily by consumers in the class's scope.
- **Constructor `assigns` and `origin` (`constructor_init` in
  `crates/vlie-def/src/extensions.rs`)**: `assigns = None` opts out of
  field-initialization checking. Passing `origin` when `assigns` is
  `None`, naming an unknown field in `assigns`, or naming an `origin`
  annotation not carried by the cause declaration fails the plugin on
  that class (`J33058`). When `origin` is `None` with `assigns` present,
  definite-assignment errors report at the cause declaration itself.
  `PluginConstructorInit` models only a flat list of field assignments
  after instance initializers — not `this(...)` constructor delegation,
  conditional assignments, or pre-assignment field reads.
- **Synthetic constant fields (`field_constant` in
  `crates/vlie-starlark/src/convert.rs`)**: `field(..., constant = ...)`
  requires both `static = True` and `final = True` and must fit the
  field's declared type (`bool` for `boolean`, in-range `i64` for
  `byte`/`short`/`char`/`int`/`long`, `i64` or finite float for
  `float`/`double`, `str` only for qualified `java.lang.String` —
  unqualified `String` is rejected so a shadowing local `String` cannot
  be treated as a constant). Any violation fails the plugin on that
  class (`J33058`). A synthetic field with `constant` sets
  `FieldItem::has_initializer = true` for downstream plugins.

### Kotlin declaration API (2.0)

The shared declaration model supports the kinds `object`,
`companion_object`, `value_class`, `fun_interface`, `type_alias`, and
`file_facade`, alongside Java kinds. Access includes `internal`. Class,
method and property views expose `modality` (`final`, `open`,
`abstract`, `sealed`); methods and properties expose an optional
`receiver` type. The modifier list includes Kotlin `data`, `inline`,
`value`, `inner`, `lateinit`, `const`, `operator`, `infix`, `suspend`,
`expect`, and `actual` keywords. The class's `properties` list contains
structs with source slot, name, optional written type, receiver, access,
modality, modifiers, annotations, mutability and initializer presence.
Modality includes implicit declaration rules: sealed interfaces expose
`sealed`, Java records and Kotlin objects expose `final`, and unsealed
interfaces expose `abstract`. Kotlin interface methods and properties
with implementations expose `open`, declarations without implementations
expose `abstract`, and private members default to `final`.

The prelude exposes
`function_type(params, ret, receiver = None, suspend = False, kind = "function", nullable = "unknown")`,
with function kinds `function` and `reflective`. Its returned struct has
`kind = "function"` and `function_kind` for the family.

The output constructors are
`property(name, type, access = "public", modality = "final", modifiers = [], annotations = [], mutable = False, receiver = None)`,
`add_supertype(type)`, `synthesize_companion(members = [])`,
`synthesize_object(name, members = [])`, and
`synthesize_top_level(declaration)`. The `modify` constructor accepts an
optional `modality` argument, preserving its original positional
arguments. Java declaration augmentation rejects these new synthesis
outputs and Kotlin modality modifications, function types in synthetic
Java declarations, or internal visibility outputs with an extension
failure naming the output (`J33058`), discarding the plugin's entire
result for that class. Kotlin source files bypass extension execution.

The runtime accepts API 1.5 and 2.0 manifest ranges using the shared
additive constructors, so existing Java plugins continue to load with
their original manifests.

### Salsa integration and downstream consumers

`crates/vlie-def/src/extensions.rs` exposes the tracked queries that
feed every downstream Java stage:

- `loaded_extension(db, id)`: reads one extension's structural
  descriptor from `ActiveExtensions`. Its derived equality backdates
  changes to unrelated extension descriptors. `StarlarkHost` compiles
  validated sources at workspace loading time; the database holds the
  compiled host outside Salsa and tracks a BLAKE3 hash of each manifest
  and entry file with the descriptor's options (`SPC-0110`). The host
  also extracts sorted, deduplicated qualified-name candidates from the
  two texts into `ExtensionInfo::referenced_names`, which the usage
  index reads for implicit declaration dependencies (`SPC-0270`).
- `enabled_extensions(db, file)`: per-file ordered active extension ids
  (always empty for non-Java files). The list depends on compilation
  options and activation metadata, and stays equal across a content-only
  reload.
- `plugin_outputs(db, file, id)`: evaluates one enabled extension
  through `Db::extension_host` on the file's raw class declarations and
  matching configuration files. It tracks only that extension's
  descriptor, so changing another extension's content preserves its
  memo. It returns owned outputs or typed per-class `PluginFailure`
  values for an unloaded id, runtime error, exceeded tick or heap
  budget, or invalid output. `java_declarations` formats host failures
  when building `ExtensionFailure::message` and validates successful
  output against the class before applying it. Equal outputs backdate,
  preserving `java_declarations` results for files whose declarations
  are unchanged. Cancellation propagates through the host boundary via
  the cancellation probe, with Salsa unwinding after the evaluator
  returns.
- `java_declarations(db, file)`: clones the file's `ItemTree` (persisted
  at `ItemTreeIndex::FORMAT_VERSION = 20`), applies `modify` facts in
  place, appends synthetic members after source members (preserving
  source slot indices), and records `SyntheticMember` (including
  `PluginConstructorInit` and `Constant` at arbitrary nesting depth),
  `ExtensionFailure`, `ExtensionFact`, and `ExtensionReport`.
  `source_declarations(db, file)` routes Java files through
  `java_declarations` and all other files through `item_tree`. Plugins
  augment `ItemTree` and never mutate the CST (`REQ-1403`), because the
  CST is the lossless record of source bytes — rewriting it breaks
  round-trip fidelity, incremental reparse, and the anchoring of
  diagnostics and edits, and synthetic members have no source bytes of
  their own. The trade-off is that navigation and hover must attribute
  synthetic members to their originating source declaration
  (`cause: FileAstId`).
- `extension_config(db, file)`: computes each Java file's nearest-first
  list of matching configuration files up to the project root,
  flattening `imports` depth-first; compared by value so editing a
  config file invalidates only the Java files whose list changed
  (`REQ-1484`, `REQ-1497`).
- `extension_local_types(db, file)`, `extension_helpers(db, file)`,
  `extension_stripped_elements(db, file)`: per-file slices read by
  `vlie-infer` and `vlie-analysis`.
- `has_default_constructor(db, file, loc)`: reads `source_declarations`,
  ensuring a class whose only constructors come from a plugin has no
  implicit default constructor in `vlie-hir` or `vlie-cfg` (`REQ-1491`).

Downstream stage integration:

- **`vlie-hir` and `vlie-cfg`**: `FieldInit::PluginConstructor` lowers
  plugin constructors that specify `assigns` as bodies running
  field/instance initializers followed by one assignment per named
  field, checked alongside source constructors for `J21001`/`J21002`
  (`REQ-1509`) and honoring `modify(final = True)`. Lowering runs only
  when the class has a blank `final` field or an initializer block,
  avoiding flow work on classes without them.
- **`vlie-resolve`**: `vlie_resolve::constant::source_field_constant`
  reads `SyntheticMember::constant` directly (rather than reading the
  `cause` field's source initializer) as a JLS 4.12.4 constant variable
  for annotation values, switch labels, definite assignment, and
  constant folding (`REQ-5869`).
- **`vlie-infer`**: `walk/processor_facts.rs` and `delegates.rs` consume
  `extension_local_types`, `SneakyThrows`, `ExtensionMethods`
  (`BeforeBase`/`AfterBase`), `Delegate`, and `extension_helpers`.
  `extension_methods` searches extension classes from the innermost
  enclosing class outward in plugin-listed order, with the first
  applicable `public static` method winning. `sneaky_throws` adds its
  types (or `java.lang.Throwable` when empty) to the method or
  constructor body's `J23001` check only while leaving the declared
  `throws` signature unchanged for callers.
- **`vlie-analysis`**: `semantic/java/extensions.rs`
  (`ExtensionFailedCheck`) emits `J33058 ExtensionFailed`,
  `J33059 ExtensionError`, and `J33060 ExtensionWarning` (including
  `ReportUses`). It uses one local `DeclarationNodeTable` (SPC-0710) to
  resolve declaration IDs for failure locations, direct reports, and the
  class ranges that scope use-site reports.

### Extension configuration files and live LSP reload

When any loaded manifest names `plugin.config` files,
`vlie_workspace::extensions::read_extension_config` walks the project
root in deterministic directory order, skipping hidden directories,
`target`, `build`, `out`, `node_modules`, symbolic links, files over
`MAX_CONFIG_BYTES` (64 KiB), non-UTF-8 files, and files past
`MAX_CONFIG_FILES` (1,000), logging each refused file (`REQ-1484`).

If `plugin.config_import` is set, lines starting with that keyword
import additional files relative to the file's directory, absolute
paths, `~/` paths, `<ENV>`-expanded paths, and `archive!/entry` zip/jar
entries, bounded by the same size and total-file caps and deduplicated
to terminate cycles (`REQ-1498`).

In `crates/vlie-lsp/src/watch.rs`, the language server watches both the
declared configuration file names under every workspace folder and any
imported configuration files located outside workspace folders (through
either dynamic `workspace/didChangeWatchedFiles` or the native watcher).
Startup watchers cover bundled manifest configuration names before
indexing installs the host, then use the installed host descriptors. On
any change, `reload_extension_config` re-reads the configuration,
updates `ExtensionConfigFiles` in place only when files or imports
changed, re-registers watchers if the imported path set changed, and
triggers a configuration refresh (`REQ-1497`). A change to any one
configuration file re-reads all of them.

### Checked-exception exemption annotations (interface 1.5.0)

`plugin(...)` accepts an optional `sneaky_throws_annotations` list of
qualified Java annotation names (for example `lombok.SneakyThrows` in
`extensions/lombok/lombok.star`).
`vlie_def::extensions::extension_sneaky_throws_annotations(db, file)`
exposes these names to `vlie-infer`'s `J23001` walk so annotated methods
and constructors of local and anonymous classes are exempted from
checked-exception diagnostics.

## Failure paths

- **Invalid manifest or duplicate project ID**: excluded from the
  installed extension host, logged via `tracing::warn!`, and reported to
  stderr by `vlie check` (`REQ-1459`).
- **Starlark error, unbound name, `load`, budget overrun, or no `PLUGIN`
  value while an entry file loads**: `collect_extensions` refuses the
  extension and returns a `RefusedExtension` that `vlie check` prints as
  a warning and `vlie lsp` logs (`REQ-1459`).
- **Cancellation during `members(cls)`**: the call is no failure; the
  query unwinds and records nothing.
- **Starlark error, budget overrun, or invalid member/fact during
  `members(cls)`**: discards all members and facts from that plugin for
  that class, records `ExtensionFailure`, and reports
  `J33058 ExtensionFailed` at the class's name while analysis of the
  rest of the file continues (`REQ-1448`).
