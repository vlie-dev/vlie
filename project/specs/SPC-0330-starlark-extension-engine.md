---
id: SPC-0330
artifact: spec
status: live
revised: 2026-12-31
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
    REQ-0653,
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
    REQ-6226,
    REQ-6231,
  ]
---

# Starlark extension engine (`vlie-extension-starlark`)

## Status

| Aspect               | Current state                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                     |
| -------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Implementation state | **Implemented**                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| Owning crates        | `crates/ext/vlie-extension-abi` (versioned data model, compatibility rules, host contract), `crates/ext/vlie-extension-starlark` (host implementation, runtime, manifest, argument declarations, rule evaluation, Starlark conversion), `crates/ext/vlie-script` (script host and bindings), `crates/ext/vlie-script-api` (binding declarations and documentation), `crates/ext/vlie-script-execution` (run state, error construction, path projection, limits, staged editing and validation), `crates/frontend/vlie-extension-declarations/src/extensions.rs` (Salsa adapter), `crates/frontend/vlie-extension-declarations/src/api_model.rs` (declarations as API values), `crates/workspace/vlie-workspace-extensions/src/extensions.rs` (discovery and config loading), `crates/workspace/vlie-workspace-extensions/src/rules.rs` (repository rule-file discovery), `crates/workspace/vlie-workspace-extensions/src/scripts.rs` (script discovery), `crates/app/vlied-script-commands/src/script.rs` (scripts over a loaded workspace and its edits), `crates/base/vlie-salsa/src/db.rs` (`ActiveExtensions`, host), `crates/base/vlie-salsa/src/inputs.rs` (`ExtensionConfigFiles`), `crates/analysis/vlie-analysis-compilation/src/extensions.rs` (`J33058`–`J33060`), `crates/app/vlie-lsp-session/src/watch.rs` (live config watching and reload), `extensions/lombok/` (bundled plugin) |

Java processor plugins (API `2.0.0`), the bundled Lombok extension,
manifest validation, and live configuration watching operate across
`vlie check` and `vlie lsp`. On-demand scripts and transforms (script
API `0.1.0`) run from `vlie run`, `vlie eval`, and MCP's `vlie_eval`.
The transform host returns a validated transaction when a script returns
its edit set. A `vlie_eval` run reads the unsaved buffers of an attached
editor in place of the saved files (`SPC-0750`). Daemon-hosted `run` and
`eval` commits also read attached editor buffers; other CLI evaluation
modes read saved files.

## Scope

This specification defines Vlie's Starlark extension engine for Java
processor plugins (API `2.0.0`) and on-demand scripts and transforms
(script API `0.1.0`): its manifest format, discovery and activation
rules, sandboxed evaluation model, Salsa query integration, live
configuration watching, and plugin API, with Lombok as its bundled
extension (`SPC-0331`). Built-in compiler-mirror diagnostics and the
built-in `Lint` catalog stay in Rust (`REQ-1412`) because they need
direct Salsa query access to resolution, inference, and CFG internals
withheld from the untrusted-code sandbox, run on every `vlie check` that
analyzes source, and running built-ins inside Starlark would invert the
trust boundary for no incrementality gain. `.vlie.toml` schema parsing
lives in `SPC-0770`. The commands that run scripts are in `SPC-0750`.
The stability window for the API version is set by `SPC-0785`.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Pipeline overview

```mermaid
flowchart LR
 Disk[".vlie/extensions/ + bundled extensions/"] --> Ws["vlie-workspace-extensions::extensions"]
 Cfg["Extension config files + imports"] --> Ws
 Toml[".vlie.toml [extensions]"] --> Ws
 Ws --> Inputs["Salsa inputs: ActiveExtensions, ExtensionConfigFiles"]
 Inputs --> Def["vlie-extension-declarations::extensions (java_declarations, extension_config)"]
 Ws --> Star["vlie-extension-starlark (StarlarkHost, Manifest, Extension, prelude.star)"]
 Def -->|"Db::extension_host"| ExtHost["ExtensionHost"]
 Star -->|"implements"| ExtHost
 Abi["vlie-extension-abi (ClassDecl, PluginOutput, PluginFailure, API_VERSION)"] -.->|"data model"| Def
 Abi -.->|"data model"| Star
 Disk --> Scripts["vlie-workspace-extensions::scripts"]
 Scripts --> ScriptHost["vlie-script (script host)"]
 ScriptHost --> Star
 ScriptHost --> Svc["IDE owner crates, vlie-declaration-index, vlie-analysis (through the caller)"]
 Def --> HirCfg["vlie-hir-queries / vlie-cfg-queries (field_init, default ctor)"]
 Def --> Res["vlie-name-resolution (field constants, WrittenNames)"]
 Def --> Inf["vlie-inference-bodies (processor_facts, delegates)"]
 Def --> Ana["vlie-analysis (J33058, J33059, J33060)"]
 Lsp["vlie-lsp-session::watch (file watchers)"] --> Inputs
```

`vlie-extension-abi` owns the `ExtensionHost: Send + Sync` interface,
structural `ActiveExtensions` and `ExtensionInfo` descriptors, and the
data model every extension runtime shares: the declaration view a plugin
reads (`ClassDecl` and its member declarations), the member outputs
(`Member` and the `*Out` types), the facts (`Fact`), the plugin output
(`PluginOutput`), typed evaluation failure (`PluginFailure`) and call
outcome (`CallError`), transform file preconditions
(`FilePrecondition`), and the interface versions (`API_VERSION` and
`SCRIPT_API_VERSION`) and their compatibility rules. It depends only on
`vlie-core` among Vlie crates and on no runtime, Salsa, or `rowan`, so
code that reads a plugin's output needs no Starlark. The WebAssembly
binding of the same model is `SPC-0333`.

`vlie-extension-starlark` depends on `vlie-extension-abi` and no other
Vlie crate; it owns the manifest parser (`manifest.rs`), a script's
argument declaration and its checks (`args.rs`), the Starlark prelude
(`prelude.star`), conversion between Starlark values and the data model
(`convert.rs`, `values.rs`), and the metered evaluator (`engine.rs`,
`sandbox`). `vlie-script` runs a script over a Salsa snapshot; it sits
above the IDE owner crates and below the binaries that call it.
`vlie-extension-declarations/src/extensions.rs` adapts `ItemTree`
declarations to and from the `vlie_extension_abi` types inside tracked
Salsa queries, and `vlie-workspace-extensions/src/extensions.rs` loads
extension sources and configuration files and installs the immutable
`StarlarkHost` alongside the Wasmtime host in `ExtensionHosts`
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

`Manifest::parse` (`crates/ext/vlie-extension-starlark/src/manifest.rs`)
validates every manifest as untrusted input with
`#[serde(deny_unknown_fields)]` before any Starlark runs:

- `extension.id`: 1–64 ASCII characters drawn from lowercase letters,
  digits, `-`, and `_`.
- `extension.version`: valid SemVer.
- `extension.api`: valid SemVer range that must match either
  `vlie_extension_abi::API_VERSION` (`2.0.0`) or the supported interface
  version `1.5.0`, or the extension is refused. A minor API version may
  add a `cls` field, a constructor, a kind, or a manifest table; major
  versions may remove or rename them. The version check reads this range
  alone. `vlie_extension_abi::compatible`, the rule for a WebAssembly
  pack's version (`SPC-0333`), decides nothing about which Starlark
  extensions load, and `Manifest::parse` doesn't call it.
- `extension.script_api`: optional SemVer range of the script API; see
  [Scripts](#scripts).
- `extension.kinds`: non-empty list of distinct kinds accepting
  `"plugin"`, `"script"`, and `"transform"` (`REQ-0796`). `[plugin]` and
  `[enable]` are required with `"plugin"`, `[script]` with `"script"`,
  and `[transform]` with `"transform"`. Each is refused without its
  kind.
- `plugin.entry`: relative `.star` path inside the extension directory
  with no `..`, `.`, `\`, `:`, `\0`, or leading `/`, reached through no
  symbolic link, and at most `MAX_SOURCE_BYTES` (1 MiB).
- `plugin.config`: optional list of bare file names (1–64 UTF-8 bytes,
  no separators, `:`, or `\0`), such as `["lombok.config"]`.
- `plugin.config_import`: optional single alphabetic word (1–32 UTF-8
  bytes), such as `"import"`.
- `enable`: must specify either `processor` (a valid dotted binary class
  name) or `always = true` (mutually exclusive). Optional `library`
  (`group:artifact`) and `library_versions` (SemVer range, defaulting to
  `*`, refused without `library`) are parsed and validated by
  `Manifest::parse`, while activation checks `processor` or `always`.

Invalid manifests return a typed `ManifestError` with a human-readable
refusal reason. The `extension_manifest` fuzz target exercises the
parser and checks refusal reasons and rejection of unknown keys on input
seeded by the bundled manifest (see `SPC-0790`).

### Discovery and activation of plugins

`vlie_workspace_extensions::collect_extensions` and `apply_extensions`
load the Starlark host, compose it with the WebAssembly host, and
install the structural `ActiveExtensions` Salsa input for both
`vlie check` (`crates/app/vlied-check/src/load/config.rs`) and
`vlie lsp` (`crates/app/vlie-lsp-session/src/server.rs`):

| Source         | Location                                                   | Loading                                                                                                                 |
| -------------- | ---------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| Bundled        | `extensions/<id>/` compiled into `vlie-extension-starlark` | Listed by `StarlarkHost::bundled_sources` (`extensions/lombok/`)                                                        |
| In the project | `.vlie/extensions/<dir>/vlie-extension.toml`               | Read in trusted workspaces at startup, each daemon workspace call, and config or trust reload; sorted by directory path |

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
manifests, symbolic links along `.vlie/extensions` or extension
subdirectories (reported in both trusted and untrusted workspaces,
except a symlinked `.vlie` with no `extensions` subdirectory behind it),
and duplicate IDs are returned as `RefusedExtension`s, which
`vlie check` prints as warnings on stderr and `vlie lsp` logs
(`REQ-1459`). Extension configuration files and their resolved imports,
archives included, are read through authorized handles. A confined
worker resolves no link in an import's name and refuses one it can't
reach under its grants (`SPC-0150`, `SPC-0755`).

Daemon script calls whose launch permits in-process execution use the
shared scheduler (`SPC-0755`). Script exploration without a semantic
workspace runs in the interactive lane. Evaluation requiring workspace
loading and analysis takes a batch permit; the script's diagnostics
workers use available batch capacity within its configured jobs.

The daemon's session checks per-user trust each call, rebuilds when it
changes, and applies the same validation and skipped-extension reporting
before each warm request. `set_extension_host` replaces the host and its
structural `ActiveExtensions` input only when their identities or
options change. `apply_extensions` keeps the existing
`ExtensionConfigFiles` input when present, setting each field only when
its value changes, so unchanged definitions retain their Salsa memos. A
manifest or entry change updates the loaded host before the request
reads it (`REQ-0664`).

`vlie_extension_declarations::enabled_extensions(db, file)` determines
which loaded plugins run on a `SourceFile` (`REQ-1446`):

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

### Repository rule files

Repository rules are plain `*.star` files stored in the repository and
loaded directly from source with no manifest and no build step
(`REQ-1433`). The discovery and loading APIs below are library functions
in `vlie-workspace` and `vlie-extension-starlark`; neither `vlie check`
nor `vlie lsp` invokes them, so repository rule files currently produce
no diagnostics.

- **Discovery
  (`crates/workspace/vlie-workspace-extensions/src/rules.rs`)**:
  `collect_rule_files` and `collect_rule_files_from_config` emit any
  bundled rule files compiled into
  `vlie_extension_starlark::BUNDLED_RULES` (`RuleOrigin::Bundled`) and
  then walk each relative directory listed in `[starlark].rule_dirs`
  (defaulting to `[".vlie/rules"]`, `REQ-8894`) in configured order.
  Within each directory, `*.star` files are collected recursively and
  sorted by relative path; overlapping directories deduplicate by
  relative path in first-seen order. Each `DiscoveredRuleFile` carries
  its relative `path`, UTF-8 `text`, `vlie_core::ContentHash`
  (`content_hash`), and `origin` (`RuleOrigin::Bundled` or
  `RuleOrigin::User`). Missing directories are ignored. Symbolic links
  along or inside rule directories (files or subdirectories),
  non-directory rule paths, non-UTF-8 files, and files exceeding
  `MAX_SOURCE_BYTES` are refused in `RefusedRuleFile`. In an untrusted
  workspace (`ExtensionTrust::Untrusted`), user rule paths are recorded
  in `skipped` without reading their contents (`REQ-0792`).
- **Evaluation (`crates/ext/vlie-extension-starlark/src/rules.rs`)**:
  `RuleModule::load` (wrapped by
  `vlie_workspace_extensions::load_rule_file`) parses, evaluates, and
  freezes each `.star` file under the same sandboxed globals
  (`Globals::extended_by(&[LibraryExtension::StructType])`),
  `Dialect::Standard` with `enable_load: false`, source bounds
  (`MAX_SOURCE_BYTES`, `MAX_EXPRESSION_DEPTH`), call-stack cap
  (`MAX_CALL_STACK`), and default tick and heap `Budget` as processor
  plugins, exposing no filesystem, network, clock, or random-number
  builtin (`REQ-1399`).

### Sandbox and evaluation limits

The threat model that states what an extension may reach, the actors,
and the test for each limit is `SPC-0332`.

`crates/ext/vlie-extension-starlark/src/engine.rs` evaluates Starlark on
`starlark = "=0.14.3"` (an exact pin, because which calls the bytecode
compiler inlines decides which calls tick) inside an isolated temporary
heap per call:

| Constraint           | Current value / mechanism                                                                                                         |
| -------------------- | --------------------------------------------------------------------------------------------------------------------------------- |
| Dialect              | `Dialect::Standard` with `enable_load: false` (single entry file; no `load`)                                                      |
| Globals              | `sandbox::globals_builder` (standard globals + `LibraryExtension::StructType`) + `prelude.star`                                   |
| Ambient capabilities | No filesystem, network, clock, RNG, or cross-call global mutation (`REQ-1399`)                                                    |
| Tick budget          | `Budget::default.ticks = 82_430`; one tick is one function call or one loop or comprehension iteration (`set_max_tick_count`)     |
| Heap budget          | `Budget::default.heap_bytes = 10 MiB` of peak heap plus frozen heap (`set_max_heap_size`)                                         |
| Cancellation         | `members_within` takes a probe that the evaluator asks (`set_check_cancelled`)                                                    |
| Entry source         | `MAX_SOURCE_BYTES` (1 MiB) and `MAX_EXPRESSION_DEPTH` (500 tokens of nesting); f-strings are refused; checked before parsing      |
| Result size          | `MAX_OUTPUT_ITEMS = 10_000` members and facts per call (including nested members) and `MAX_OUTPUT_NODES = 100_000` visited values |
| Call stack depth     | `MAX_CALL_STACK = 200`                                                                                                            |
| Output nesting depth | `MAX_DEPTH = 32` for types, annotations, and nested classes (`convert.rs`)                                                        |
| Report message cap   | 1,000 bytes for `report` and `report_uses` messages (`convert.rs`)                                                                |

A script uses the same base globals builder and adds print and host
bindings. It runs in the same sandbox under its own budgets, which
[Budgets and cancellation](#budgets-and-cancellation) gives. Every
Starlark evaluation has a tick budget (`REQ-0784`).

Each plugin evaluator runs under `Budget::default` or, for a call, the
budget `members_within` is given: the prelude's and the entry file's
while `Extension::load` loads a plugin, and the one of each
`members(cls)` call. The evaluator checks the tick and heap limits every
1,000 ticks and when an evaluation ends, so a single statement that
allocates past the heap budget fails too. A budget of no ticks or no
bytes fails before anything runs. After a failed evaluation,
`budget_failure` in `engine.rs` compares the evaluator's tick count and
peak heap with the budget to tell a passed budget from the plugin's own
error: a load reports `LoadError::Budget`, and a call
`PluginFailure::StepBudget` or `PluginFailure::HeapBudget`. Vlie meters
ticks and heap bytes rather than wall-clock time, so the same input has
the same outcome across machine speeds and load (`REQ-1402`). The
trade-off is that neither limit bounds wall-clock latency (`REQ-1395`,
`REQ-1396`): a native builtin such as `sorted` on a large list costs one
tick however long it runs, and only the heap limit bounds it.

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
boundary in `Checked::of` in `vlie-extension-declarations` (checking
slot bounds, causes, field names, and annotations) so a plugin's output
applies atomically or not at all (`REQ-1448`).

### Scripts

A script is an extension kind that a caller runs on demand. It reads the
workspace and returns one value (`REQ-0778` to `REQ-0781`). The host is
`crates/ext/vlie-script`; it shares the sandbox, the manifest, and the
declaration data model with plugins (`REQ-0780`). The evaluator never
writes files. `vlie run --apply` applies a returned edit set after host
validation.

#### Declaring a script

A packaged script is an extension whose manifest has a `[script]` table:

```toml
[extension]
id = "deprecated-callers"
version = "0.1.0"
api = ">=2.0, <3.0"
kinds = ["script"]

[script]
entry = "deprecated_callers.star"
name = "deprecated-callers"
description = "Lists the callers of every method and function annotated @Deprecated."

[script.args.limit]
type = "int"
default = 1000
description = "Most files read, callers listed for one declaration and calls listed for one caller."
```

- `extension.api` is a range that holds API version 2.0.0. A range that
  holds only 1.5.0, which a plugin may still give, is refused for an
  extension with a script or transform.

- `script.entry` follows the rules of `plugin.entry`. The file defines
  `main(args)`, and the value it returns is the result.
- `script.name` follows the rules of `extension.id`. The command line
  and MCP call the script by it.
- `script.description` and an argument's `description` are one line.
- `[script.args.<name>]` declares an argument. `type` is `string`,
  `int`, `bool`, `enum` (with `values`), `list` (of strings), `path` (a
  relative path inside the workspace), or `target` (a declaration target
  of `SPC-0220`, which arrives as the declaration it selects). An
  argument without `default` is required.

`vlie_extension_starlark::args::ArgSchema` checks an invocation against
this declaration before the script runs, for `--arg name=value` text and
for MCP's JSON values alike (`REQ-0789`). In a confined MCP session, a
client-supplied absolute `path` argument is first translated to a
validated workspace-relative path. Path-qualified targets and source
lookups similarly resolve under the attached workspace, including
targets passed to staging calls. An unknown name, a missing argument, or
a value of another type ends the run with a message that gives the
declared names or what the value must be. The manifest alone gives the
argument schema, so listing a script evaluates nothing.

Inline text and a single `.star` file need no manifest (`REQ-0791`). The
result is what `main(args)` returns, or the value of the last expression
when the text defines no `main`. Such a script declares its arguments
with one top-level assignment to `ARGS`:

```python
ARGS = {
    "at": arg.target(doc = "The declaration to look at."),
    "limit": arg.int(default = 100, doc = "Most callers listed."),
}
```

The constructors are `arg.string`, `arg.int`, `arg.bool`,
`arg.enum(values)`, `arg.list`, `arg.path`, and `arg.target`.
`vlie_script`'s `top_level` module finds the assignment in the syntax
tree, and the host evaluates that statement alone, with `arg` and the
language's own functions. Nothing else of the script runs until the
arguments have been checked, so a refused invocation has no effect and
prints nothing. A second binding of `ARGS` at the top level, one under a
condition or through a tuple, and a declaration in a text without `main`
end the run with an error. The sandbox dialect refuses module-level
conditional statements, loops and `load` before evaluation. The last
callable bound to `main` determines its calling convention: a script
function with exactly two positional parameters, the first named `ctx`,
receives the workspace and `args`; other callables receive only `args`.
A packaged script that binds `ARGS` is also refused, so a script has one
declaration.

#### Declaring a transform

A packaged transform uses `kinds = ["transform"]` and a `[transform]`
table with the same entry, name, description, and argument declarations
as `[script]`, plus a required `applies_to` list of strings. For
example, `applies_to = ["com.acme.Clock.now", "src/generated/**/*.kt"]`
admits files that may mention `now` or match the glob. An empty list
admits no files. A path separator or glob metacharacter identifies a
glob; other entries are dotted names. Malformed names, malformed globs,
and globs containing a leading `/`, `..`, `\`, or `\0` refuse the
manifest. Globs match workspace-relative paths, with `*` staying inside
a directory and `**` crossing directories. An extension may package a
script and a transform under distinct names. Both use the same script
API range, trust, discovery, and invocation rules.

The host selects candidates before analysis (`REQ-0653`) for
`workspace.files`, `workspace.file`, and `workspace.diagnostics`. A path
match or a positive `vlie_ide_symbol_queries::may_spell` probe of the
word filter admits a file. The probe uses the last segment of the
qualified name, including the filter's implicit Kotlin call mappings
such as `componentN` for destructuring. References through Java `var`,
chained calls, and Kotlin inference are admitted when they use that
name. Java accessors and Kotlin properties may have different source
spellings, such as `getNow` and `now`. A transform targeting those calls
lists both spellings in `applies_to`. The filter reads lexed identifier
words without semantic analysis and may admit unrelated files. The
script confirms matches using resolved declarations. Explicit
declaration searches and semantic dependency resolution retain access to
workspace declarations. Ordinary scripts have no manifest preconditions.
Both kinds read the workspace through the same host.

#### Transform edit sets

A transform may define `main(ctx, args)` with the workspace as its first
argument. The effective callable bound to `main` determines the
convention. When its first positional parameter is `ctx` and its only
other parameter is positional or a variadic collector, the evaluator
passes the workspace and arguments. A keyword collector refuses the
second positional argument. The sandbox dialect refuses a bare `*`
keyword-only separator. The name `ctx` also denotes the workspace in
inline text. Its `edits` attribute is the edit set shared by the
evaluator. Returning that value gives the embedding caller a validated
`RefactoringTransaction` and a request for another pass, if set. In a
transform-runner invocation without a staging mode, returning any other
value produces the ordinary JSON result and discards the staged edits. A
staged transform must return the edit set. A packaged script with no
transform preconditions cannot return the edit set in that invocation.
The evaluator never writes workspace files. `vlie run` consumes the
admitted and semantically validated physical transaction to preview a
unified diff by default or apply it atomically with `--apply`
(`SPC-0750`, `REQ-0644`, `REQ-0667`). The `--diff <FILE>` option
publishes the full preview, and `--allow-dirty` passes the dirty-file
override to the shared writer. `replace-deprecated-call` is a bundled
transform that finds a selected deprecated method or function and
replaces its resolved Java and Kotlin call sites with the supplied
replacement name. Both `target` and `replacement` are required
arguments. The target argument resolves to a declaration. It refuses
truncated caller or site lists.

The experimental edit calls are declared with the rest of the script
API. Each returns `None` and reads the same snapshot as the other host
calls in the pass:

| Call                            | Effect                                                                                                                                                      |
| ------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `rename(declaration, new_name)` | Uses service rename with its eligibility, conflict and cross-language JVM spelling rules.                                                                   |
| `move_package(file, package)`   | Checks the new package against every current compilation view, then uses the file-move service to change the declaration and references, including imports. |
| `add_import(file, name)`        | Adds a dotted type or wildcard import with the file's import layout.                                                                                        |
| `remove_import(file, name)`     | Removes imports of the given dotted path.                                                                                                                   |
| `replace(location, text)`       | Replaces the host-issued source range.                                                                                                                      |
| `insert_before(location, text)` | Inserts before the source text, preserving leading whitespace and its line indentation.                                                                     |
| `insert_after(location, text)`  | Inserts after the source text, preserving trailing whitespace and its line indentation.                                                                     |
| `delete(location)`              | Deletes the source range.                                                                                                                                   |
| `next_pass()`                   | Requests evaluation again on the staged output.                                                                                                             |

A location is an immutable host value of type `Location`, with path and
character coordinates used by the read API and its JSON form. It owns
the workspace file identifier and byte range when it denotes workspace
source. Text edits require such a value issued in the evaluator and
refuse library locations. An edit set owns its primitive transactions.
The host merges them with provenance and validates their union as
specified in SPC-0350. The semantic gate then checks a returned
transform edit set for new error-level diagnostics in touched, created,
and dependent files, in the write turn of the workspace the script read.
It does so for `run` and `eval` in the CLI and for `vlie_eval`, with or
without the daemon, before the transaction is returned, previewed or
written and within the attempt’s wall-clock deadline. In `dry_run` and
`commit` mode the gate applies to a packaged transform. The gate returns
the admitted physical transaction whose trial revision passed, merging
compilation views before preview or write. The host carries a request
for another pass as part of the edit-set result. `vlie run` accepts only
a single transaction and refuses that request. A staged evaluation
refuses it before returning a transaction.

#### Evaluation transactions

Inline and packaged evaluations share a single edit set through `tx` and
`ctx.edits`. The default `read_only` mode refuses `tx` calls and, for
ordinary evaluations, `ctx.edits` calls. The `vlie run` transform runner
admits `ctx.edits` in its default mode through the returned edit-set
contract above. In an evaluation's `read_only` mode, a script whose last
value is `ctx.edits` is refused with the error of a staging call, also
when the set is empty. `dry_run` and `commit` collect the edits even
when the last expression returns an ordinary value. The latter remains
the script result. A failed, cancelled, or outdated evaluation never
hands a batch to the writer. A request for another transform pass
requires the transform runner.

| Call                                                       | Effect                                                                                                                                         |
| ---------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------- |
| `tx.replace(path, start, end, text)`                       | Replace a half-open UTF-8 byte range in the snapshot.                                                                                          |
| `tx.replace_lines(path, start, end, text)`                 | Replace the lines from the one-based start up to but excluding the end.                                                                        |
| `tx.insert(path, offset, text)`                            | Insert at a UTF-8 byte offset.                                                                                                                 |
| `tx.delete(path, start, end)`                              | Delete a half-open byte range.                                                                                                                 |
| `tx.create_file(path, text)`                               | Create a Java or Kotlin source file.                                                                                                           |
| `tx.delete_file(path)`                                     | Delete an existing workspace source file.                                                                                                      |
| `tx.rename_file(path, new_name, update_references = True)` | Rename a source file in its directory, with the same extension. The file-move service updates references by default.                           |
| `tx.rename_symbol(target, new_name)`                       | Resolve a unique declaration target and use the rename service.                                                                                |
| `tx.change_signature(target, **options)`                   | Change a Java method or constructor with its override family and every Java and Kotlin call.                                                   |
| `tx.add_parameter(target, index, parameter)`               | Insert a defaulted parameter in a Kotlin function and update the Java calls that need its value.                                               |
| `tx.apply_code_action(code_action_id)`                     | Resolve the identifier against the current offered `quickfix` code actions. An identifier with no match or multiple distinct edits is refused. |
| `tx.format(paths)`                                         | Format the selected files' staged text using their resolved settings.                                                                          |
| `tx.organize_imports(paths)`                               | Deduplicate and order imports in the selected files' staged text, preserving comments.                                                         |
| `tx.check(paths = [], *, limit = 1000)`                    | Check diagnostics on the staged state in an isolated overlay snapshot (`Page[Diagnostic]`, with fixes included).                               |

`tx.change_signature` and `tx.add_parameter` run the refactorings that
`SPC-0370` describes (`change_signature_with_answers` and
`add_default_parameter`) on the one declaration `target` selects.
`tx.change_signature` takes the options by name: `name`, `return_type`,
`access`, `parameters`, `throws`, `keep_delegating_overload` (`False`),
and `side_effects` (`"keep"`, `"drop"` or `"refuse"`). `parameters` and
`throws` are lists with one entry per item, in the syntax `SPC-0370`
gives, and an option left out keeps what the declaration has. A target
that selects no declaration or several, one outside the workspace, and
another kind of declaration are refused, and a refusal of the
refactoring is the script's error with its reason. Each call computes
its edits from the run's snapshot, so two calls combine in one
transaction when their edits don't overlap, and are refused when they
do. An evaluation that ends in an error writes no file, so a change of a
Java API with its overrides, callers and references in both languages
lands whole or not at all (`REQ-1416`, `REQ-1417`).

Every path resolves within the canonical workspace root, including
symbolic links and existing ancestors of create targets. The host
converts slash-separated logical paths back to native paths for
filesystem resolution, staging, and writing, including Windows verbatim
paths. The host retains only owned transaction data. `quickfix` code
actions offered through several compilation views of a shared source are
compared and staged using the VFS identity of the physical file,
including views from independent compilations. When any analyzed view of
that source is partial or capped, the host neither offers its `quickfix`
code actions in script diagnostics nor resolves them for
`tx.apply_code_action`. Staged overlay diagnostics use the same
reporting mechanism and effective format settings. The host merges
primitive edits on the original snapshot, then organizes imports and
formats selected files on their staged text. Both postprocessing calls
select existing source files from the snapshot. Files created in the
same transaction require a later evaluation after creation. The merge
checks ranges, overlap, staleness and targets, and by default checks for
additional syntax errors (`parse_ok`). `verify = none` omits this final
syntax check. `verify = no_new_errors` also runs the semantic gate
(`SPC-0350`) on the merged staged set before `dry_run` returns or
`commit` writes, returning `diagnostics_delta: {fixed, introduced}` with
each introduced error in the CLI's JSON shape and rolling back with
status `rolled_back` and zero writes when any new error-level diagnostic
appears. Staging evaluations use the selected verification, also for
`ctx.edits` that an inline script returns. A packaged transform's edits
pass it and then the semantic gate described above, which `verify`
doesn't turn off. Origin admission and path confinement apply to all
staging modes.

After any `tx` staging call in `dry_run` or `commit` mode, subsequent
host reads (`workspace`/`ws`, `file`, `declaration`, `rename_preview`)
and `tx.check(paths)` run on a per-call state reflecting the merged
staged edits, creates, renames, and deletes without reloading from disk
(`REQ-0665`, `REQ-0668`). In `vlied` and the language server, each such
call takes the write turn of the workspace the script read (`SPC-0350`):
the turn installs the staged texts as temporary overlays, the call
analyzes them, and the turn removes them. A run on an independent copy
of a workspace, and a run of an application that gives the host no write
turn, rebuilds a private database from the captured revision with
`rebuild_into` instead. Either way unsaved editor buffers remain
visible, base `FileId`s stay aligned, and the answer is the same.
Declaration, location, and syntax-node handles record the handle version
from which they were read (`0` on the base snapshot, surviving
`ctx.edits` until `tx` staging begins, and the edit set's content
revision once `tx` staging has started). Reads through a handle captured
before a later `tx` staging call, or through a staged handle after later
`tx` or `ctx.edits` staging
(`handles_read_after_tx_staging_go_stale_after_ctx_edits`), fail with a
stale-handle error rather than resolving shifted offsets. Transform
`ctx.edits` staging stays bound to the base snapshot and refuses handles
captured after `tx` staging. When `paths` is empty, `tx.check()` checks
the staged files and their dependents in the working set; when `paths`
is given, it checks staged workspace files matching those globs. The
shared VFS never sees staged texts, and staged snapshots are dropped
with the run rather than published or cached as workspace state. Staging
primitives continue to compute coordinates against the original snapshot
so multi-primitive merges preserve snapshot offsets. Each such call is
charged 1,000 ticks, and the first one after further staging another
10,000, against the run's tick budget (`REQ-0784`), so a script that
stages and reads in a loop stops at its budget.

The embedding host prepares an owned write batch and unified diff on
that snapshot before releasing it. Only an explicit `commit` in a
trusted workspace hands the batch to the host transaction writer
(SPC-0350). The daemon routes attached open buffer replacements to
version-capable attached editors and the rest to the atomic disk writer,
which refuses unsupported or independent unsaved buffers (REQ-0650).
`dry_run` returns the diff without writing source files. A conflict with
the snapshot ends a staging evaluation; read-only queries retain their
normal retry behavior.

A transform is invoked by its name like any packaged script, with no
write argument of its own: `mode` decides what happens to its edits. The
manifest's `[transform]` table, not what a run returns, puts it under
this contract. `read_only` refuses every invocation by `vlie_eval`,
including one that would stage nothing. `dry_run` and `commit` require
the returned value to be `ctx.edits`, which may be empty, and refuse any
other value, also when the run staged edits. A packaged script that
isn't a transform can't return `ctx.edits`. Its `dry_run` diff is the
bytes `vlie run` previews for the same workspace text and arguments, and
its `commit` writes what `vlie run --apply` writes. The result value is
`null`.

#### Script API and stability

`vlie_extension_abi::SCRIPT_API_VERSION` (`0.1.0`) versions the host
calls apart from the extension API. Each binding and value type of
`vlie_script` has a declaration in `vlie-script-api` with its names,
parameter, field and return types, descriptions, errors, limits,
stability and an example. The host takes a call's stability from that
declaration (`REQ-0795`), and `api`, the hints of errors, the MCP
resource `vlie://api` and the published reference,
`crates/ext/vlie-script-api/reference.md`, are made from the same
declarations. Tests hold each declaration to the signature of its
binding, run every example and check the reference file.

- A manifest without `script_api` admits the stable calls.
- A `script_api` range that holds the current version also admits the
  experimental ones.
- A range that holds only an earlier minor version admits the stable
  calls, and one that holds no offered version refuses the extension.
  `vlie-extension-abi` owns the offered-version rule: earlier versions
  share the current major, carry patch zero, and start at minor one for
  major zero or minor zero for other majors.
- Inline text and single files may make every call, because they run
  against the binary at hand.

A packaged script that makes an experimental call its range doesn't
admit fails at that call, and the message names `script_api`.

| Object      | Calls                                                                                                                                                                                                         |
| ----------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `tx`        | `replace`, `replace_lines`, `insert`, `delete`, `create_file`, `delete_file`, `rename_file`, `rename_symbol`, `change_signature`, `add_parameter`, `apply_code_action`, `format`, `organize_imports`, `check` |
| `workspace` | `files`, `file`, `find`, `symbols`, `diagnostics`                                                                                                                                                             |
| file        | `declarations`, `outline`, `diagnostics`, `node_at`, `type_at`, `resolve`; experimental: `completions`, `code_actions`                                                                                        |
| declaration | `refs`, `impls`, `callers`, `callees`, `supertypes`, `subtypes`, `hover`                                                                                                                                      |
| global      | `api`, `skills`; experimental: `rename_preview(declaration, new_name)`, which applies nothing                                                                                                                 |

`ws` is a second name of `workspace`. `workspace.diagnostics` accepts an
optional `overlays` list of `{"path": str, "text": str}` dicts or
structs checked in a private snapshot without writing to disk
(`REQ-0668`). Before any `tx` staging, overlays check against saved
files; after `tx` staging in `dry_run` or `commit` mode, explicit
overlays layer on top of the staged snapshot so explicit overlay text
wins for its own paths while staged edits to other files remain visible.
When `paths` is empty, an overlay call checks the proposed files and
their dependents in the working set; when `paths` is given, it checks
workspace files matching those globs while keeping compilation-level
diagnostics scoped to working-set modules (plus workspace-level
configuration advisories `J33061`–`J33062`, `REQ-9907`). Overlay
diagnostics carry their own validated code actions so
`file.code_actions` returns them without re-analyzing disk, and
diagnostic equality compares `(file, code, message, range)` regardless
of `codeActions`. Overlays are refused when combined with `base` or in a
packaged transform with `applies_to` preconditions, and any invalid
overlay stops the run with `ScriptError::InvalidOverlay`.

#### Exploring the API

`api` describes the script API in levels and returns dictionaries and
lists that the script can filter (`REQ-6231`):

| Call                                                  | Returns                                                                                                                              | Most characters |
| ----------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------ | --------------- |
| `api()`                                               | The areas and the value types, one line each                                                                                         | 2,000           |
| `api("workspace")`, `api("ws")`, `api(ws)`            | An area's `fields` with their types and `methods` with signatures and one line                                                       | 6,000           |
| `api("MethodDecl")`, `api(value)`                     | A type's fields and methods; a value answers for its own type                                                                        | 3,000           |
| `api("ws.find")`, `api("MethodDecl.params")`          | One member: parameters with types and defaults, return type, errors, limits, stability, the `vlie_eval` modes that allow it, example | 3,000           |
| `api("scripts")`, `api("scripts.deprecated-callers")` | The packaged scripts, and one script's arguments                                                                                     | 6,000           |
| `api("scripts.<script>.<argument>")`                  | One argument: its `arg` type, the type of its value, default, values and the argument after it                                       | 3,000           |
| `api(search = "callers")`                             | The types, members and scripts ranked by BM25 over names and descriptions                                                            | 6,000           |

A type expression such as `list[MethodDecl]`, `Location | None` or
`Page[Call]` is a name `api` accepts, so every type a declaration writes
leads to its own entry. A string given to `api` is read as a name, so
`api("str")` describes strings. Any other value is described by its
type: `api(None)` gives `None`, and a list or a page says what it holds,
as `list[file]` or `Page[MethodDecl]`. A signature marks the parameters
given by position alone with `/` and those given by name alone with `*`.
A declaration is described by the form of the data model it has:
`ClassDecl`, `MethodDecl`, `ConstructorDecl`, `FieldDecl`,
`PropertyDecl`, `TypeAliasDecl`, `FunctionDecl`, `EnumConstantDecl`,
`ParamDecl`, `TypeParamDecl`, `AnnotationDecl`, `ImportDecl`, or
`LocalDecl` for one inside a body.

The bounds hold for the JSON a result writes. A list that would pass its
bound is continued by name: `scripts` gives `next` as `scripts:<n>`, a
script's entry gives the first argument it leaves out, each argument
gives the one after it, and an argument with many values gives `more`. A
search says how many matches it leaves out. A script or enum value that
exceeds an empty page's item allowance is omitted. Its cursor advances
past that item if later entries remain, including when the page itself
is empty; a cursor never repeats an index.

`api("scripts")` lists the scripts the caller may run, so a workspace's
own appear once the workspace is trusted (`REQ-0792`). The list is made
from the manifests, the first time `api` needs it, and reads no entry
file, so it can name a script whose entry is missing; running it says
why. A script that names whole-word `api`, `skills`, or `tx` first runs
with no workspace loaded. It answers there unless it reads the
workspace, so exploring needs no sync, trust or load, reads no source
file and uses the default budgets. At its first read the run ends, and
the script runs again over the loaded workspace.

`skills` reads and searches the binary's embedded Agent Skills
(`SPC-0750`, `REQ-6226`). Both searches use the same local lexical
ranker. Search prompts use English words, with common words removed and
identifiers split into their parts. BM25 scores are multiplied by the
cube of the fraction of distinct query terms matched, so incidental word
overlap scores lower. No matching terms yield no results.

A misuse of the API names the call that explains it. An unknown name
given to `api` gives the closest one. An unknown attribute gives the
closest member, with each type it could belong to. An argument a call
refuses adds `see api("file.diagnostics")`, naming the call of the
object that refused it.

A class and its members carry the fields of the plugin API's `cls`
(`ClassDecl` and its member declarations), and for a declaration also
`target`, `location`, `language`, `owner`, and `type`. A Kotlin type
alias is a declaration with kind `type_alias`, its written `aliased`
type, package, access, modifiers, annotations and type parameters. A
source alias appears in `file.declarations()`, and `workspace.find` and
`file.resolve` select it at type, expression, import and annotation
names. Its canonical target selects the same alias again. The parts of a
header, which the plugin API gives as structs, are declarations with
those fields too (`REQ-0781`):

| Kind               | Listed in                   | `target`                                    |
| ------------------ | --------------------------- | ------------------------------------------- |
| `parameter`        | `params`                    | its own position, `path:line:column`        |
| `record_component` | `record_components`         | its own position                            |
| `type_parameter`   | `type_params`               | its own position                            |
| `annotation_use`   | `annotations`               | that of the annotation type it names        |
| `import`           | `imports` of a source class | that of the declaration it names, or `None` |

`vlie_ide_symbol_queries::declaration_part` finds where a part is
written, and `part_at` finds the part at a position. A parameter answers
the calls of a declaration about itself, and an annotation or an import
about what it names. A class file writes no header, so a library
declaration's parts have no `location`, and its parameters no `target`.
`node_at` returns a read-only syntax node with `kind`, `text`,
`text_range`, `location`, `is_token`, `parent`, and `children`.

Each answer comes from the function that serves the same question on the
other surfaces: the IDE owner crates for navigation, references,
hierarchies, hover, completion, symbols, and rename, and the caller's
`Analysis` for diagnostics and fixes, which `vlied` implements with the
code behind `vlie check` (`REQ-0782`). The analysis port selects the
requested source files, orders findings by path and position, and
returns empty `codeActions` whenever fixes are omitted. A diagnostic is
the object `SPC-0760` defines, without its `codeActions`; JSON integers
retain their exact signed or unsigned value when read by Starlark.
`file.code_actions(diagnostic)` returns those. A diagnostic is told from
others by its `file`, `code`, `message`, and `range`, and
`file.code_actions` refuses one of another file.

A call that can match many items takes `limit` (default 1,000) and
returns `items`, `total`, and `truncated` (`REQ-0786`).
`workspace.symbols` returns at most 256 items and counts the rest in
`total`. An entry of `callers` or `callees` holds at most `limit`
`sites`, with a `total` and `truncated` of its own. `rename_preview`
returns at most `limit` `edits` and `moves`, with `total_edits`,
`total_moves`, and one `truncated`. The execution run projects moves to
workspace-relative paths, ordered by path and destination name. The
preview uses the workspace rename settings (`SPC-0360`, `SPC-0770`). It
verifies the resolved declaration against its written name and refuses a
synthesized declaration without a name of its own (`SPC-0360`).

Results are in path and position order, library declarations last,
except `workspace.symbols` and `file.completions`, which are best first.
Equally good symbols are in path and position order too. The order
doesn't depend on the order in which files were loaded (`REQ-0787`).

Host values hold owned data and a shared handle to the run. None holds a
Salsa value, an HIR or inference type, or a `rowan` node, and the heap
they live in is dropped when the run ends (`REQ-0783`). A declaration's
`target` is text that a later run can pass back.

#### Result and log

The host renders the result as compact JSON. Structs, declarations,
files, locations, and diagnostics become objects, tuples become lists,
and a value with no JSON form, such as a function, is an error. A result
of more than `MAX_RESULT_CHARS` (60,000) characters fails, and the
message gives its whole size (memoizing shared compound values and
shared large scalar values — strings and big integers — by identity so
shared DAGs and repeated payloads report their exact saturating size
without exponential expansion or repeated scanning) and the bound
(`REQ-0785`). The refusal message includes the count:

```text
script result is 2,000,002 characters, over the 60,000-character bound
```

A caller that shows diagnostics apart from the result asks for them with
`Attached::Diagnostics`, as the MCP server does. The run then also
returns each diagnostic object the result holds, once, in the order the
result has them and with its `codeActions`, so it is the object
`vlie check --format json` prints (`REQ-0746`).

`print` appends to a log apart from the result (`REQ-0790`). The first
line that would take it past 1 MiB is replaced by a note that the rest
is dropped, and nothing is added after that.

#### Budgets and cancellation

| Bound         | Default    | `.vlie.toml` key in `[starlark]` |
| ------------- | ---------- | -------------------------------- |
| Ticks         | 10,000,000 | `script_ticks`                   |
| Starlark heap | 64 MiB     | `script_heap_mb`                 |
| Wall clock    | 60 seconds | `script_deadline_seconds`        |

One native call is one evaluator tick however much it does, so the host
also charges 100 ticks for each call that reads the workspace, one for
each item it returns, 1,000 ticks for each read or `tx.check` of staged
state, and another 10,000 ticks for the first such call after further
staging. The accumulated host charge saturates at the largest
representable count and retains whether it overflowed. The combined
evaluator and host count admits an exact configured limit and refuses an
overflow even at the maximum configurable limit. The host compares the
sum at each host call, before reading staged state, and once more when
the script has ended and its result is rendered, so no run whose sum is
over the budget succeeds. Between two host calls the evaluator compares
its own count alone, which stops a loop that calls nothing at the
budget. Both points are the same on every machine.

The deadline is a backstop for a native call that no tick count bounds.
It covers one attempt of the run, from the reading of its declaration to
the rendered result. Bringing the project model up to date and loading
the run's initial workspace come before it, and aren't the script's
work; a private overlay workspace loaded inside
`workspace.diagnostics(overlays = [...])` runs within the script's
deadline and cancellation scope, and leaves the run's database in its
slot so a waiting editor write cancels the private check and restarts
the attempt promptly (`REQ-0788`).

A walk that reads every declaration and annotation of `javac`'s own
sources (205 files, 149,120 lines, 14,576 declarations) fails with a 4
MiB heap and passes with 8 MiB, so the default leaves room for a
workspace about eight times that size. The database's memory isn't part
of this heap.

One run reads one captured Salsa snapshot revision from start to end
(`REQ-0665`), and after `tx` staging, host reads project the staged
edits onto that captured revision, in a write turn or a private copy,
rather than reloading from disk. Each run has its own evaluator, heap,
budgets, and database handle (`REQ-0666`). A thread watches each run. To
stop one it cancels a `vlie_salsa::CallCancellation`, to which the run's
handle belongs and with it every handle cloned from that one, so the
workers of a parallel analysis unwind too. It repeats the request every
10 ms until the run ends, because Salsa drops one that arrives between
two queries. A run ends early in one of these ways, and each releases
the snapshot (`REQ-0788`):

- **The caller cancels it.** The host catches Salsa's unwind before it
  reaches an evaluator frame, and the run returns
  `the run was cancelled`. The same request ends a model sync and a
  workspace load that come before the run. The load leaves by an unwind,
  from a checkpoint between its units of work or from a query that warms
  the database. `load_until` in `crates/app/vlied` is the boundary that
  catches this unwind and drops the database; any other panic goes on.
- **A write waits for the snapshot.** The host drops the snapshot. A
  read-only script or a transform-runner pass starts once more on the
  new state. A staging evaluation returns a transaction conflict instead
  of replacing its snapshot. Salsa reports a query on another thread
  that the write unwound, and that the run waited for, as a propagated
  panic. While the host still holds the snapshot, it checks whether a
  write waits or a lazy source load marked the revision stale
  (`Db::has_stale_load`), and takes such a report (as well as a local
  cancellation from a stale lazy load) for the workspace change. With no
  write waiting and no stale load it is a panic. A second write during
  that attempt ends the run with
  `the workspace changed twice during the run; rerun when edits settle`.
- **A budget is passed.** The message names it, such as
  `script ran more than 10,000,000 ticks`, and the call at which it
  stopped when a host call passed it.

`vlied_script_commands::script::ScriptWorkspace` follows the workspace's
source files while it is open. A file watcher feeds the change pipeline
of `vlie check --watch`, and a thread applies each batch to the
database. That write is the one a run's snapshot holds up. An edit on
disk restarts a read-only run or ends a staging evaluation with a
conflict. A restarted run's snapshot holds the whole batch with the file
contents its diagnostics read. When the files can't be watched, a
warning says so, and each run answers from the state as loaded. A build
file isn't followed: the next command sees its edit.

A `vlie_eval` run in the daemon follows no files itself. It reads the
analysis the daemon retains for the root, brought up to date before the
run, or the workspace of an attached editor, whose edits restart a
read-only run or conflict with a staging evaluation (`SPC-0755`). Both
share `vlied_script_commands::script::run_on` with `ScriptWorkspace`, so
a script gives one answer on the same files (`REQ-0782`). The semantic
gate of SPC-0350 checks returned transform edit sets on each of them. A
caller whose next snapshot can be missing uses `vlie_script::try_run`,
which returns the caller's error.

#### Discovery and trust of scripts

`vlie_workspace_extensions::collect_scripts` reads the bundled scripts
(`vlie_extension_starlark::BUNDLED_SCRIPTS`) and those under a trusted
workspace's `.vlie/extensions/`. It parses each entry file, which finds
a syntax error or a `load`, and evaluates none. A project extension
replaces a bundled one with the same `id`. Two project scripts with one
name are both refused, and so is a project script that takes the name of
a bundled one.

An untrusted workspace's scripts are neither read nor listed. A call by
a name that isn't bundled is refused there with a message that names
`vlie sync --trust` (`REQ-0792`), and so is a `.star` file inside that
workspace. Bundled scripts, inline text, and files from elsewhere run
without trust. A `.star` file is read as an entry file is: it has to be
a regular file of at most `MAX_SOURCE_BYTES`, and never more than that
is read (`REQ-8813`). Source, configuration and configuration-import
reads use the common filesystem boundary (SPC-0140). Size and type
checks use the opened file, and archive imports read the authorized
archive handle.

The bundled script `deprecated-callers`
(`extensions/deprecated-callers/`) lists the callers of every method and
function annotated `java.lang.Deprecated` or `kotlin.Deprecated`. It
compares the type each annotation names, so another annotation called
`Deprecated` doesn't count.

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

- `annotations`: qualified annotation names (validated as dotted names
  when the plugin loads) making a Java class a candidate.
  `ClassDecl::is_extension_candidate` checks annotations on the class
  itself, its fields, properties, record components, methods, and
  constructors. `vlie_extension_declarations::extensions::WrittenNames`
  resolves plugin candidate annotations, local-class `helpers`
  annotations, and `report_uses` local types and annotations by the
  file's declarations and imports alone, ensuring candidate selection
  and body facts agree.
- `members(cls)`: called once per candidate Java class; returns a list
  of member structs and fact structs. A class is also a candidate when
  `cls.config` is non-empty (`ClassDecl::is_extension_candidate`), so
  any class under a directory with a `plugin.config` file (such as a
  root `lombok.config`) becomes a candidate and parses its config per
  class.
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
| `superclass`        | Written superclass type struct, or `None`; of a Kotlin class, the class among its supertypes wherever it is written                                                                                                                                                             |
| `interfaces`        | List of written superinterface type structs                                                                                                                                                                                                                                     |
| `config`            | List of `struct(dir, text, imports = [struct(path, text)])`, nearest directory first                                                                                                                                                                                            |

Slot indices in the model and in facts are unsigned 32-bit integers. The
runtime accepts their full range and refuses negative, oversized or
non-integer indices; declaration analysis checks whether a slot names a
member of the supplied class.

An annotation struct holds `name` (as written), `qualified_name`
(resolved from the file's declarations and imports, static and module
imports included, or `None`), and `values` (a dict keyed by element
name, `"value"` for positional arguments). Captured element values map
to `bool`, `str` (string literal or enum constant simple name), class
type structs (`Foo.class`), lists (`{...}`), nested annotation structs
(`@Deprecated`), or `None` for other expressions.

An array type supplied by a plugin can omit `nullable` to use
`"unknown"`. A type struct is tagged by `kind`: `"class"` (`name`,
`args`, `nullable` in `"unknown" | "nullable" | "not_null"`),
`"primitive"` (`name` in Java primitives + `"void"`), `"array"`
(`element`, `nullable` with the same values as for a class),
`"wildcard"` (`bound` in `"extends" | "super" | None`, `type`, which
must be `None` when `bound` is `None`), `"intersection"` (`types`),
`"function"` (`receiver`, `params`, `ret`, `suspend`, `function_kind` in
`"function" | "reflective"`, `nullable`), or `"other"`. A source
function type with context parameters is represented as `"other"`
because the extension function type has no context field.

#### Output constructors (members, types, and facts)

The prelude (`crates/ext/vlie-extension-starlark/src/prelude.star`)
provides constructors for members, types, and facts across API versions
`1.0` through `2.0`:

| Constructor                                                                                                                                                                                                 | API     | Purpose and validation                                                                                                                                                                                                                                           |
| ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `class_type(name, args = [], nullable = "unknown")`, `type_var(name)`, `primitive_type(name)`, `array_type(element, nullable = "unknown")`, `wildcard_type(bound = None, type = None)`                      | 1.0–1.1 | Type constructors (`wildcard_type` added in 1.1)                                                                                                                                                                                                                 |
| `param(name, type, annotations = [])`, `type_param(name, bounds = [])`, `annotation(name, values = {})`                                                                                                     | 1.0–1.2 | Parameter, type-parameter, and annotation constructors                                                                                                                                                                                                           |
| `method(name, returns, params = [], access = "public", static = False, type_params = [], cause = None, final = False, abstract = False, annotations = [])`                                                  | 1.0–1.2 | Synthetic bodyless method; fails if `abstract` is combined with `final` or `static` (`REQ-1492`)                                                                                                                                                                 |
| `constructor(params = [], access = "public", cause = None, annotations = [], assigns = None, origin = None)`                                                                                                | 1.0–1.3 | Synthetic constructor; API 1.3 `assigns` lists assigned class fields and `origin` names the cause annotation for `J21001`/`J21002` reporting (`REQ-1509`)                                                                                                        |
| `field(name, type, access = "private", static = False, final = False, cause = None, annotations = [], constant = None)`                                                                                     | 1.0–1.4 | Synthetic field; API 1.4 `constant` sets a JLS 4.12.4 constant value on a `static final` primitive or `java.lang.String` field (`REQ-5869`)                                                                                                                      |
| `nested_class(name, members = [], access = "public", static = True, type_params = [], cause = None, superclass = None, kind = "class", final = False, abstract = False, annotations = [], interfaces = [])` | 1.0–1.2 | Adds a nested `"class"`, `"interface"`, or `"enum"`, or merges into an existing nested class of that name and kind, nested classes recursively, the members whose erased signature it lacks; only `"class"` accepts `superclass`/`abstract`/`final` (`REQ-1492`) |
| `enum_constant(name, cause = None)`                                                                                                                                                                         | 1.2     | Enum constant inside a nested `"enum"`; fails anywhere else (`REQ-1492`)                                                                                                                                                                                         |
| `modify(slot = None, access = None, static = None, final = None, type = None, annotations = [], modality = None)`                                                                                           | 1.1–2.0 | Modifies a class or source member at a slot, preserving slot and FileAstId. Type applies to field slots only; modality is an optional 2.0 argument.                                                                                                              |
| `function_type(params, ret, receiver = None, suspend = False, kind = "function", nullable = "unknown")`                                                                                                     | 2.0     | Function type with optional receiver, suspension, family and nullability.                                                                                                                                                                                        |
| `property(name, type, access = "public", modality = "final", modifiers = [], annotations = [], mutable = False, receiver = None)`                                                                           | 2.0     | Synthetic Kotlin property. Name is an unquoted Kotlin identifier with Unicode XID characters and no hard keyword; modifiers must be recognized declaration modifier strings.                                                                                     |
| `add_supertype(type)`                                                                                                                                                                                       | 2.0     | Adds a non-null class or function supertype.                                                                                                                                                                                                                     |
| `synthesize_companion(members = [])`                                                                                                                                                                        | 2.0     | Adds a companion with the supplied members.                                                                                                                                                                                                                      |
| `synthesize_object(name, members = [])`                                                                                                                                                                     | 2.0     | Adds a nested object with an unquoted Kotlin identifier and members.                                                                                                                                                                                             |
| `synthesize_top_level(declaration)`                                                                                                                                                                         | 2.0     | Adds a file-level declaration; constructors and enum constants are rejected.                                                                                                                                                                                     |
| `sneaky_throws(slot, types = [])`                                                                                                                                                                           | 1.1     | Exempts the method/constructor body at `slot` from `J23001` for `types` (or all checked exceptions when empty) (`REQ-1472`)                                                                                                                                      |
| `extension_methods(types, suppress_base_methods = True)`                                                                                                                                                    | 1.1–1.2 | Exposes public static methods of `types` as instance methods on their first parameter in the class's bodies, before or after base methods (`REQ-1473`, `REQ-1499`)                                                                                               |
| `delegate(field, types = [], excludes = [])`                                                                                                                                                                | 1.1     | Grants the class public instance methods of `types` (or `field`'s type), excluding `Object` and `excludes`, for both calls and `J13008` (`REQ-1474`, `REQ-1495`)                                                                                                 |
| `report(message, cause = None, error = True, slot = None, annotation = None)`                                                                                                                               | 1.1–1.2 | Emits `J33059 ExtensionError` or `J33060 ExtensionWarning` at the cause, member `slot`, class, or matching `annotation` (`REQ-1490`)                                                                                                                             |
| `report_uses(name, message, error = True)`                                                                                                                                                                  | 1.2     | Emits `J33059` or `J33060` at each local variable whose written type means `name` and each annotation meaning `name` on locals, local classes, or parameters (`REQ-1490`)                                                                                        |

Key invariants and validation rules on plugin outputs:

- **Data, not callbacks**: Plugin facts (`modify`, `sneaky_throws`,
  `extension_methods`, `delegate`, `report`, `local_types`) are pure
  data computed from one file with written types and classified Java
  nullability annotations, never Starlark callbacks invoked during
  inference. `vlie-extension-declarations` performs no name or type
  resolution on facts; `plugin_outputs` and `java_declarations` are
  Salsa memos unaffected by body-only edits, and each downstream
  Java-only stage resolves written types in the class's scope. The fact
  constructors are a fixed set, and body effects are limited to
  `helpers`, `local_types`, and `report_uses`; no Starlark hook runs per
  body.
- **`cause` attribution and plugin annotations**: `cause` names a field
  of the class (or `None` for the class itself) and sets the synthetic
  member's `FileAstId` to that declaration so go-to-definition lands on
  the cause (`REQ-1449`). Annotations attached by a plugin carry an
  empty `TextRange` (no source tokens) with written names resolved
  lazily by consumers in the class's scope.
- **Constructor `assigns` and `origin` (`constructor_init` in
  `crates/frontend/vlie-extension-declarations/src/extensions.rs`)**:
  `assigns = None` opts out of field-initialization checking. Passing
  `origin` when `assigns` is `None`, naming an unknown field in
  `assigns`, or naming an `origin` annotation not carried by the cause
  declaration fails the plugin on that class (`J33058`). When `origin`
  is `None` with `assigns` present, definite-assignment errors report at
  the cause declaration itself. `PluginConstructorInit` models only a
  flat list of field assignments after instance initializers — not
  `this(...)` constructor delegation, conditional assignments, or
  pre-assignment field reads.
- **Synthetic constant fields (`field_constant` in
  `crates/ext/vlie-extension-starlark/src/convert.rs`)**:
  `field(..., constant = ...)` requires both `static = True` and
  `final = True` and must fit the field's declared type (`bool` for
  `boolean`, in-range `i64` for `byte`/`short`/`char`/`int`/`long`,
  `i64` or `float` for `float`/`double` with finite `f64`-to-`f32`
  overflow rejected, `str` only for qualified `java.lang.String` —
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

`crates/frontend/vlie-extension-declarations/src/extensions.rs` exposes
the tracked queries that feed every downstream Java stage:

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
- `java_declarations(db, file)`: reads the file's normalized declaration
  view from its `ItemTree` (persisted at
  `ItemTreeIndex::FORMAT_VERSION = 26`), applies `modify` facts in
  place, appends synthetic members after source members (preserving
  source slot indices), and records `SyntheticMember` (including
  `PluginConstructorInit` and `Constant` at arbitrary nesting depth),
  `ExtensionFailure`, `ExtensionFact`, and `ExtensionReport`.
  Constructor assignments and origins are validated recursively before
  application. Nested constructors may assign fields of their merged
  source class or of the nested class in the same output; their
  provenance still names the source declaration that caused the output.
  Nested member clashes use Java's declaration-scoped erasure of method
  and enclosing class parameters. Class parameter bounds read the header
  scope and member classifiers in a nearer body shadow outer parameters.
  The merge reads classifiers from the accumulating output as well as
  the raw hierarchy, including qualified generated classes. Annotation
  imports resolve against the unaugmented declaration view, so static
  imports identify inherited member types by their declaring class
  without reading extension output. `source_declarations(db, file)`
  routes Java files through `java_declarations` and Kotlin files through
  `kotlin_declarations`. Plugins augment `ItemTree` and never mutate the
  CST (`REQ-1403`), because the CST is the lossless record of source
  bytes — rewriting it breaks round-trip fidelity, incremental reparse,
  and the anchoring of diagnostics and edits, and synthetic members have
  no source bytes of their own. The trade-off is that navigation and
  hover must attribute synthetic members to their originating source
  declaration (`cause: FileAstId`).
- `extension_config(db, file)`: computes each Java file's nearest-first
  list of matching configuration files up to the project root,
  flattening `imports` depth-first; compared by value so editing a
  config file invalidates only the Java files whose list changed
  (`REQ-1484`, `REQ-1497`).
- `extension_local_types(db, file)`, `extension_helpers(db, file)`,
  `extension_stripped_elements(db, file)`: per-file slices read by
  `vlie-inference-bodies` and `vlie-analysis`.
- `has_default_constructor(db, file, loc)`: reads `source_declarations`,
  ensuring a class whose only constructors come from a plugin has no
  implicit default constructor in `vlie-hir-queries` or
  `vlie-cfg-queries` (`REQ-1491`).

Downstream stage integration:

- **`vlie-hir-queries` and `vlie-cfg-queries`**:
  `FieldInit::PluginConstructor` lowers plugin constructors that specify
  `assigns` as bodies running field/instance initializers followed by
  one assignment per named field, checked alongside source constructors
  for `J21001`/`J21002` (`REQ-1509`) and honoring
  `modify(final = True)`. Lowering runs only when the class has a blank
  `final` field or an initializer block, avoiding flow work on classes
  without them.
- **`vlie-name-resolution`**:
  `vlie_resolve::constant::source_field_constant` reads
  `SyntheticMember::constant` directly (rather than reading the `cause`
  field's source initializer) as a JLS 4.12.4 constant variable for
  annotation values, switch labels, definite assignment, and constant
  folding (`REQ-5869`).
- **`vlie-inference-bodies`**: `walk/processor_facts.rs` and
  `delegates.rs` consume `extension_local_types`, `SneakyThrows`,
  `ExtensionMethods` (`BeforeBase`/`AfterBase`), `Delegate`, and
  `extension_helpers`. `extension_methods` searches extension classes
  from the innermost enclosing class outward in plugin-listed order,
  with the first applicable `public static` method winning.
  `sneaky_throws` adds its types (or `java.lang.Throwable` when empty)
  to the method or constructor body's `J23001` check only while leaving
  the declared `throws` signature unchanged for callers.
- **`vlie-analysis`**: `semantic/java/extensions.rs`
  (`ExtensionFailedCheck`) emits `J33058 ExtensionFailed`,
  `J33059 ExtensionError`, and `J33060 ExtensionWarning` (including
  `ReportUses`). It uses one local `DeclarationNodeTable` (SPC-0710) to
  resolve declaration IDs for failure locations, direct reports, and the
  class ranges that scope use-site reports.

### Extension configuration files and live LSP reload

When any loaded manifest names `plugin.config` files,
`vlie_workspace_extensions::read_extension_config` walks the project
root in deterministic directory order, skipping hidden directories,
`target`, `build`, `out`, `node_modules`, symbolic links, files over
`MAX_CONFIG_BYTES` (64 KiB), non-UTF-8 files, and files past
`MAX_CONFIG_FILES` (1,000), logging each refused file (`REQ-1484`).

If `plugin.config_import` is set, lines starting with that keyword
import additional files relative to the file's directory, absolute
paths, `~/` paths, `<ENV>`-expanded paths, and `archive!/entry` zip/jar
entries, bounded by the same size and total-file caps and deduplicated
to terminate cycles (`REQ-1498`).

In `crates/app/vlie-lsp-session/src/watch.rs`, the language server
watches both the declared configuration file names under every workspace
folder and any imported configuration files, including files of other
names located inside or outside workspace folders and explicitly named
missing files (through dynamic `workspace/didChangeWatchedFiles` or the
native watcher). Startup watchers cover bundled manifest configuration
names before indexing installs the host, then use the installed host
descriptors. On any change, `reload_extension_config` re-reads the
configuration, updates `ExtensionConfigFiles` in place only when files
or imports changed, re-registers watchers if the imported path set
changed, and triggers a configuration refresh (`REQ-1497`). A change to
any one configuration file re-reads all of them. A named missing import
has no text in the configuration delivered to the plugin, but keeps its
path in the watch set so creation and recreation are observable. For a
missing import, lexical dot components are normalized before resolving
the deepest existing ancestor. The watch set uses native filesystem
paths converted from the logical paths of the input. Full watch coverage
recovery rereads all extension configurations on a disk job and installs
only the current generation and revision (`SPC-0266`).

### Checked-exception exemption annotations (interface 1.5.0)

`plugin(...)` accepts an optional `sneaky_throws_annotations` list of
qualified Java annotation names (for example `lombok.SneakyThrows` in
`extensions/lombok/lombok.star`).
`vlie_extension_declarations::extension_sneaky_throws_annotations(db, file)`
exposes these names to `vlie-inference-bodies`'s `J23001` walk so
annotated methods and constructors of local and anonymous classes are
exempted from checked-exception diagnostics.

## Failure paths

- **Invalid manifest or duplicate project ID**: excluded from the
  installed extension host and returned as a refusal. `vlie lsp` logs it
  via `tracing::warn!` and `vlie check` reports it to stderr
  (`REQ-1459`).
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
- **Invalid script manifest, unreadable or unparsable entry, or a name
  another script has**: `collect_scripts` refuses the extension and the
  other scripts stay available.
- **Error during a script run**: the run returns a `ScriptError` and the
  log up to that point, and no result. Nothing is memoized, so the next
  run starts fresh. A panic in a query the run waited for is raised
  again once the evaluator is gone.
