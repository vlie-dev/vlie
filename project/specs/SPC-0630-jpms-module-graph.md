---
id: SPC-0630
artifact: spec
status: live
revised: 2027-01-02
states:
  [
    REQ-2800,
    REQ-2804,
    REQ-2805,
    REQ-2807,
    REQ-5211,
    REQ-2820,
    REQ-2821,
    REQ-9714,
    REQ-9779,
    REQ-9784,
    REQ-9785,
    REQ-2856,
    REQ-2858,
    REQ-5550,
  ]
---

# JPMS module graph and module diagnostics

## Status

| Aspect                                                                                                          | State                                  | Owning crates / modules                                                                                                                                                                                |
| --------------------------------------------------------------------------------------------------------------- | -------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| Workspace `module_graph` + JDK descriptors + classpath module names                                             | Implemented                            | `crates/frontend/vlie-jpms/src/{build,availability}.rs`, `crates/frontend/vlie-library-index`                                                                                                          |
| Cross-module visibility (named, unnamed JDK/module-path, member sites)                                          | Implemented                            | `crates/frontend/vlie-jpms/src/{class_access,membership,ownership,module_path,projection}.rs`, `crates/analysis/vlie-analysis-modules/src/module_graph/{visibility,member_access,sites}.rs`            |
| `module-info` diagnostics, service checks, placement checks, `exports` leak lint (`J25020`–`J25023`)            | Implemented                            | `crates/analysis/vlie-analysis-modules/src/module_graph/{diagnostics,descriptor_diagnostics,placement_checks,services,warnings,exports_leaks}.rs`, `crates/frontend/vlie-jpms/src/visible_packages.rs` |
| Single-unit `module-info` semantic checks (`J25003`–`J25005`, `J25013`, `J25015`, `J25024`, `J25026`, `J25027`) | Implemented (separate semantic checks) | `crates/analysis/vlie-analysis-modules/src/modules.rs`                                                                                                                                                 |

## Scope

The JPMS module graph models every project `module-info.java` and every
JDK module descriptor in the workspace: module identities, package
attribution, `requires` / `requires transitive` readability, `exports`,
`provides`, deprecation, and module-path / `javac` option placement. It
implements JLS 7.7, JEP 261, and JEP 511, backing cross-unit diagnostics
in Modules / JPMS (`EJ25`) and cross-module visibility in Visibility and
access (`EJ04`).

In scope: the `module_graph`, `classpath_module_names`,
`compilation_module_names`, and `module_diagnostics` Salsa queries,
per-module package attribution, the `reads` / `reads_through` closures,
unnamed-module root resolution, `exports`-leak linting, and cross-module
visibility diagnostics. Single-unit CST-local `module-info` checks live
in `crates/analysis/vlie-analysis-modules/src/modules.rs`; lower-layer
`import module M;` package closure lookup across workspace, classpath
archive, and JDK modules lives in
`vlie-declaration-index::module_imports` and is consumed by
`vlie-name-resolution` (`SPC-0600`); `opens` reflection semantics are
out of scope.

## Boundary

This specification governs the owning workspace crate(s) listed in
`## Status`. Callers interact exclusively through the public traits,
Salsa queries, and data structures documented in `## Behaviour`;
cross-layer dependencies follow the workspace layer hierarchy enforced
by `tests/crates/vlie-testsuite/tests/it/crate_graph.rs`.

## Behaviour

### Queries and invalidation

The graph API in
`crates/analysis/vlie-analysis-modules/src/module_graph.rs` reexports
the graph queries implemented in `vlie-jpms` and the diagnostic query in
`vlie-analysis-modules`. Type attribution reads the same graph directly.
The graph owns module identities, access, and visibility, with no
dependency on inference or semantic diagnostics:

```rust
#[salsa::tracked(returns(clone))]
pub fn module_graph(db: &dyn Db) -> Arc<ModuleGraph>;

#[salsa::tracked(returns(clone))]
fn jdk_modules_for_archive<'db>(db: &'db dyn Db, archive: JarId<'db>) -> Arc<[JdkModule]>;

#[salsa::tracked(returns(ref))]
fn descriptor_nodes(db: &dyn Db, file: SourceFile) -> Vec<ModuleNode>;

#[salsa::tracked(returns(clone))]
fn source_modules(db: &dyn Db) -> Arc<[ModuleNode]>;

#[salsa::tracked(returns(clone))]
fn descriptor_modules(db: &dyn Db) -> Vec<(Option<SmolStr>, Option<CompilationId>, SmolStr)>;

#[salsa::tracked(lru = 128, returns(clone))]
pub fn module_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]>;

#[salsa::tracked(returns(clone))]
pub fn classpath_module_names(db: &dyn Db) -> Arc<FxHashSet<SmolStr>>;

#[salsa::tracked(returns(copy))]
pub fn class_module_access<'db>(db: &'db dyn Db, file: SourceFile, class: TypeId<'db>) -> ClassModuleAccess;

#[salsa::tracked(returns(clone))]
fn compilation_module_names(db: &dyn Db, file: SourceFile) -> Arc<FxHashSet<SmolStr>>;

#[salsa::tracked(returns(clone))]
fn resolved_modules(db: &dyn Db, file: SourceFile) -> Option<Arc<FxHashSet<SmolStr>>>;
```

Defined in the `vlie-jpms` submodules:

```rust
// projection.rs
#[salsa::interned]
struct GraphView<'db> { seeds: Arc<[SmolStr]>, archive: Option<JarId<'db>> }

#[salsa::tracked(returns(clone))]
fn file_graph_seeds(db: &dyn Db, file: SourceFile) -> Arc<[SmolStr]>;

#[salsa::tracked(returns(clone))]
fn projected_graph<'db>(db: &'db dyn Db, view: GraphView<'db>) -> Arc<ModuleGraph>;

// module_path.rs
#[salsa::interned]
struct ModulePathKey<'db> { entries: Arc<[PathBuf]> }

#[salsa::tracked(returns(clone))]
fn module_path_modules<'db>(db: &'db dyn Db, key: ModulePathKey<'db>) -> Arc<ModulePath>;

// membership.rs
#[salsa::tracked(returns(clone))]
fn compilation_patches(db: &dyn Db, placements: ModulePlacements) -> Arc<BTreeMap<CompilationScope, SmolStr>>;
```

- `module_diagnostics` is aggregated into `all_diagnostics` for every
  Java file and has its LRU capacity scaled by `set_memo_capacity`. It
  reads the graph only through `projection::file_graph(db, file)`, never
  `module_graph(db)` directly. `graph_with_jdk(db, archive)` gives the
  graph a compilation sees: the shared `module_graph(db)` with zero
  cloning when `archive`, as `vlie_stubs::jdk_module_archive_for_file`
  selects it, is the workspace's default JDK archive, and otherwise its
  project modules beside the `JdkModule`s of the file's
  `PlatformArchive` or `--release` `ct.sym` view
  (`jdk_modules_for_archive`). `file_graph_seeds` names the modules a
  file's checks start from: its patch target, its owning module, the
  modules its own descriptor requires (which a test descriptor's module
  node leaves out), the keys and targets of its `--add-reads`, its
  `--add-modules`, its `--limit-modules`, all source modules when it has
  an `--add-reads`, as their `requires` decide which targets are
  resolved, each module of its module path and the `requires` of each,
  and, for a `module-info.java`, the module it declares and each module
  its `requires` name. Every module a check reads the directives of is
  in the seeds' `requires` closure: a named module's checks read the
  `exports` of the modules it reads, the unnamed module's those of the
  modules it resolves, and a descriptor's checks the `exports`,
  `provides` and deprecation of the modules it requires. A module
  outside the closure is read only for its name, its file and its
  packages, which say where a type or package belongs. `projected_graph`
  keeps every module's name, file, packages and descriptor roots, and
  clears the `requires`, `exports`, `provides` and deprecation (and each
  descriptor's `requires` and `exports`) of every module outside the
  closure, returning the compilation's graph itself when the closure
  reaches every module. An edit to the `requires`, `exports`, `provides`
  or deprecation of a module outside the closure therefore backdates the
  projection, and the file's `module_diagnostics` stays cached
  (`REQ-9422`). `option_modules` reads `descriptor_graph_with_jdk` with
  the same per-compilation `(platform, release)` selection when
  validating compilation-level module options. It needs no attributed
  source packages. Its `OptionModules` tells the modules a compilation
  finds (`finds`) from those it resolves (`resolves`), as the resolution
  rules below define them. `resolved_modules(db, file)` keeps the
  resolved set of one file's compilation for
  `module_resolved(db, file, name)`, which Javadoc module references
  ask. `descriptor_modules` projects the build module, compilation ID
  and module name of each merged descriptor for compilation option
  grouping.
- `module_path_modules` decodes a compilation's module path once per
  distinct entry list into a `ModulePath`: each archive's `PathModule`
  (name, `requires`, `exports`, packages) by its classpath index, in
  module-path order, where the first module of a name decides it. Every
  reader — readability, unnamed-module roots, visibility,
  `option_modules`, and the `exports` lint — reads this one map,
  borrowing its exports rather than cloning them.
  `jdk_modules_for_archive` is keyed by the archive's `JarId` — its
  path, the 16-byte hash of its `ClasspathInput` pool entry, and the
  release it is read at — as `vlie_stubs::jdk_module_archive_for_file`,
  `jdk_module_archive_for_release`, and
  `jdk_module_archive_for_platform` select it, so a JDK replaced in
  place, which the pool records with a new hash, interns a new key and
  rebuilds the graph's JDK modules.
- Single-unit `module-info` checks in
  `crates/analysis/vlie-analysis-modules/src/modules.rs` MUST NOT depend
  on `module_graph`, so an edit to another module's descriptor cannot
  invalidate one-file checks. Cross-module rules run in per-file
  `module_diagnostics` (re-walking the file's CST against the memoized
  `module_graph`) rather than inside `module_graph` itself, keeping
  `module_graph` a pure workspace-wide model over structural descriptor
  and item-tree package projections without CST ranges or cross-file
  diagnostic routing. Cross-unit rules live in the `module_graph/`
  diagnostic submodules.
- `module_graph` reads the `Workspace` file set and
  `db.file_compilations`. Pass 1 (`source_modules`) reads
  `descriptor_nodes` only for files whose name is `module-info.java`
  (`vlie_parse_queries::is_java_module_info_path`). That tracked
  projection reads `diet_cst`, which parses through the complete module
  entry point. It takes a module's deprecation from the annotations in
  its `MODULE_DECL`'s modifier list. Source-path files and files
  excluded by `default_build` contribute no descriptors. Pass 2
  (`attribute_packages`) reads each non-`module-info` Java file's
  `package` from `vlie_def::queries::file_package`, a tracked projection
  of `item_tree` that carries the package alone, without triggering full
  parses or symbol resolution, so it cannot cycle with name resolution
  (`REQ-2800`). Reading non-`module-info` packages from `item_tree`
  avoids a workspace-wide full parse and keeps method-body edits behind
  the `ItemTree` firewall (`REQ-1060`), and because `file_package` is
  equal whenever the declared package is unchanged, Salsa backdates it
  and `module_graph` stays memoized across non-package declaration and
  import edits too (`REQ-2821`); among source-text edits, only a
  `package` change or a change to the graph-relevant declarations in a
  `module-info.java` recomputes it. Descriptor comments and trivia
  backdate `descriptor_nodes`; ordinary package edits leave
  `source_modules` memoized. Other dependencies are the build and
  classpath inputs the graph reads: the workspace file set,
  `FileCompilations`, `default_build`, the source-path set, and the
  default JDK archive.
  `the_module_graph_reruns_only_for_a_package_or_module_info_edit` and
  `compilation_diagnostics_follow_descriptor_changes_only`
  (`tests/crates/vlie-lsp-tests/tests/it/invalidation.rs`) log query
  execution to enforce these boundaries. Ownership lookups
  (`owning_descriptor`, `owning_module`, `owning_module_index`) also
  read `db.file_compilations`, so changes to `FileCompilations`
  invalidate `module_graph` and downstream module checks that query file
  ownership.
- `classpath_module_names` and `compilation_module_names` memoize module
  names provided by classpath archives (`vlie_stubs::jar_module_name`),
  avoiding repeated JAR manifest scans. `archive_module_named` delegates
  to `vlie_def::archive_module_named`, selecting the first matching
  archive module in the compilation's `ClassViewKey` order.

### Data model

All graph types are owned (`'static`, no `'db` references):

```rust
pub struct ModuleGraph {
 pub modules: Arc<[ModuleNode]>,
 pub has_named_module: bool,
 pub jdk_modules: Arc<[JdkModule]>,
}

pub struct ModuleNode {
 pub name: SmolStr,
 pub file: FileId,
 pub requires: Vec<RequiresDir>,
 pub exports: Vec<PackageDir>,
 pub provides: Vec<ProvidesDir>,
 pub descriptors: Vec<Descriptor>,
 pub packages: Vec<SmolStr>,
 pub deprecation: Option<Deprecation>,
}

pub struct Descriptor {
 pub file: FileId,
 pub root_dir: SmolStr,
 pub compilation: Option<CompilationId>,
 pub test: bool,
 pub requires: Vec<RequiresDir>,
 pub exports: Vec<PackageDir>,
}

pub struct JdkModule {
 pub name: SmolStr,
 pub requires: Vec<RequiresDir>,
 pub exports: Vec<PackageDir>,
 pub packages: Vec<SmolStr>,
 pub deprecation: Option<Deprecation>,
 pub not_resolved_by_default: bool,
}
```

`RequiresDir { name, transitive }`, `PackageDir { package, targets }`
(empty `targets` means unqualified export),
`ProvidesDir { service, impls }`, and
`Deprecation::{Deprecated, ForRemoval}` represent directives and
module-level `@Deprecated` annotations. `jdk_modules` is populated from
`vlie_stubs::jdk_module_descriptors_for_archive(db, archive)` over the
workspace default JDK archive for the workspace graph and over each
compilation's platform or `--release` archive for its view; it reads
through `vlie-library-index`'s single-flight process memo and persistent
LMDB `Table::DeclIndex` cache (`SPC-0740`). The descriptor cache retains
`opens`, `uses`, and `provides` (`SPC-0730`). Only `exports` grants
package access at compile time.

### Build, descriptor merging, and package attribution

1. **Pass 1 (descriptors) and module-name identity**: Reads each
   compiled `module-info.java` declaration projection into a
   `ModuleNode`, recording its `root_dir` (logical `/`-separated path
   from `SourceFile::path` with `/module-info.java` stripped,
   `REQ-2820`, and empty for a descriptor whose path holds no directory)
   and its `CompilationId` (if recorded). Module identity is the module
   name: keeping one `ModuleNode` per module name (rather than one node
   per descriptor) preserves JLS 7.7 single-module identity,
   intra-module visibility between main and `--patch-module` test roots
   (JLS 6.6.1, so accesses between same-name roots emit none of
   `J04002`, `J04003`, or `J04011`), and name-keyed readability and
   duplicate-module checks, while per-root `Descriptor` entries isolate
   each compilation's own `requires` and `exports`. Multiple descriptors
   naming the same module fold into one `ModuleNode`, whose `requires`,
   `exports`, `provides`, `deprecation`, and `file` are what other
   modules read, while each `Descriptor` preserves its own `requires`,
   `exports`, `root_dir`, and `compilation`. A `root_dir` and a
   `compilation` together identify a `Descriptor`, so a source root that
   two compilations share, whose `module-info.java` each reads as a view
   of its own, gives each compilation its `Descriptor`.
   `Descriptor::test` states whether the descriptor's compilation is one
   the project model marks as compiling tests, read through
   `vlie_analysis::is_test_source` (SPC-0160). The definition layer's
   module imports read the same predicate through
   `vlie_salsa::is_test_source`, so a custom source set such as
   `integrationTest` counts by its marking. `merge_module` unions the
   main descriptors, those of every other compilation and those of no
   recorded compilation, such as a multi-release overlay's.
   `merge_test_modules` then adds each test descriptor to its module's
   `descriptors` alone, because javac compiles a test root with its own
   `module-info.java` as a separate compilation whose descriptor no
   dependent compilation reads. A module that only test descriptors
   declare takes their union as what other modules read.

- **Silent-merge trade-off**: Two unrelated compilations that declare
  the same module name fold silently into one `ModuleNode` rather than
  reporting a duplicate-module diagnostic (duplicate descriptors on one
  compilation's `--module-source-path` report
  `DuplicateModuleOnSourcePath`, and duplicate descriptors in one
  single-module compilation report `TooManyModules`).

1. **Pass 2 (package attribution) and file ownership**: `file_module`
   and the visibility checks' module membership
   (`membership::FileModules`) consult `patched_module` before
   descriptor ownership, placing a patched source file in its target
   named module (project, JDK, or module-path) rather than the unnamed
   module. `patched_module` gives a file's own
   `ModulePlacement::Patch { name }`, or, for a file that no placement,
   descriptor, or `--module-source-path` places, the module
   `compilation_patches` records for its compilation —
   `CompilationScope`
   (`crates/frontend/vlie-item-tree/src/compilation_scope.rs`), which
   assigns each file its recorded `CompilationId`, else its build
   module, else the whole workspace, and backs `same_compilation` across
   `module_graph`, `member_access`, redeclaration checks, and
   source-path miss deduplication — because javac's single-module mode
   compiles every source of one run into the module one of them is
   patched into; a compilation whose files are patched into two modules
   records none. Likewise, `Compilation::patches` records each
   `--patch-module <module>=<jar>` archive as a
   `PatchArchive { module, path }`, and `ownership.rs` attributes
   classes and packages loaded from a patch archive to its patched
   module even when that module's own descriptor does not list them. For
   package attribution, each non-`module-info`, non-source-path Java
   file's `file_package` is attributed to its owning module via
   `owning_module_index`, which, like `owning_descriptor` and
   `owning_module`, reads `owner_in_modules`:

- First, if the file's `CompilationId` matches a
  `Descriptor::compilation`, that descriptor owns the file — capturing
  generated source roots that lie outside the descriptor's directory
  (`REQ-2858`). Compilation-first attribution matches single-module
  `javac` (`Modules.setCompilationUnitModules`), which places every
  source of a compilation in the module its `module-info.java` declares
  regardless of directory, avoiding duplicating source roots into the
  graph.
- Otherwise, falls back to the `Descriptor` whose `root_dir` is the
  longest whole-segment path prefix of the file's logical path, and of
  one directory two compilations share the `Descriptor` that isn't a
  test compilation's; an empty `root_dir` is no prefix, so a descriptor
  with one owns its compilation's files alone. The fallback is
  supporting workspaces with no project model (bare directories or
  unsynced LSP sessions) and compilations without a descriptor;
  multi-module `--module-source-path` mode is handled separately via
  `ModulePlacements`.
- A file matching neither rule, with no placement and a logical path,
  belongs to the unnamed module when its compilation is recorded, when
  the workspace declares no named module, or when its options name a
  module path; any other unplaced, unattributed file — in a workspace
  that declares a named module (`graph.has_named_module`) with no
  recorded compilation and no module path — is of an unknown module, a
  missing attribution fact (`REQ-9784`) rather than unnamed-module code,
  as is a file placed on a module source path with no descriptor and a
  file patched into a module with no known descriptor.
- A file patched into a module reads the `requires` of its own
  compilation's `Descriptor` of that module
  (`ModuleGraph::descriptor_in`; for a file with no recorded
  compilation, the `Descriptor` whose `root_dir` holds it), and
  otherwise those of the `ModuleNode`, the JDK module, or the
  module-path module of that name.

1. **Per-descriptor vs. merged directives (`REQ-2856`)**: Checks of a
   file's own compilation read its own `Descriptor`
   (`owning_descriptor`) for `exports`, `requires`, readability
   (`reads_through`), `requires` cycles (`J25002`), `J24010`, `J25019`,
   and `J25020`–`J25023`. Another module reading this module reads the
   `ModuleNode`, which holds the main descriptors' directives, so a test
   descriptor's `requires` closes no cycle in a dependent and its
   `exports` opens no package to one. `ModuleNode::packages` is the
   package set of every descriptor's sources, main and test, which says
   where a package belongs and never that it is exported.

### Readability, unnamed-module roots, and platform modules

- **`ModuleGraph::reads(from, to)`,
  `reads_through(from, direct, to, options)`, and
  `reads_through_with_path(from, direct, to, options, path: &ModulePath)`**:
  Implement JLS 7.7.1 readability across project, JDK, and
  `--module-path` JAR modules — `from == to`, `to == "java.base"`
  (`REQ-2804`), direct `requires`, transitive closure over
  `requires transitive` with an `FxHashSet` visited guard against cycles
  (`REQ-2805`), and the automatic-module rule that reading any automatic
  module reads every automatic module on `--module-path`. Named-module
  visibility checks additionally honor `--add-reads <source>=<target>`
  for resolved targets. A named target contributes a direct read and its
  transitive dependencies. With `ALL-UNNAMED`, javac also follows the
  unnamed module's reads to the modules in the resolved set. The
  compiler resolves dependencies over all `requires` from the source
  modules and `--add-modules` roots, within the modules
  `--limit-modules` leaves observable when given, which never hides a
  compiled module. An `--add-reads` edge alone never adds a root. A
  module the limit hides is read through no edge, and a `requires` that
  names one reports `J25001`. Any module without a descriptor in the
  graph or on `--module-path` is treated as a missing fact for the
  visibility predicate, which answers `"reads"` (`REQ-9784`).
- **Modules a compilation resolves**: The set javac calls `allModules`.
  For the unnamed module it is the set of the root resolution below. For
  named modules (`module_path::named_modules_resolved`) it is the
  closure over all `requires` of the modules the compilation compiles,
  of what their own descriptors require, and of the modules
  `--add-modules` names, within `--limit-modules`. A module in it need
  not be read. A module the compilation finds and doesn't resolve is no
  module to `--add-exports`, `--add-reads` and a Javadoc reference. The
  set is unknown when the JDK's modules, the descriptor of a compiled
  module, or that of a module on the way is missing, and then each
  module the compilation finds counts as resolved (`REQ-9784`).
- **Visible packages:** `visible_packages.rs` collects concrete
  exporters from that same requires walk for J25007 and J25016, and from
  the resolved JDK and module-path set for the unnamed module (J25016
  and J33023). Each resolved automatic module reads the unnamed module,
  whose closure reaches the entire resolved set, including the automatic
  reader itself. Each such reader's visible-package clash reports J25007
  as a compilation finding naming that reader. Incomplete or
  unobservable descriptor branches establish no conflict. The first
  descriptor of a module name on the module path supplies its exports.
  The walk prepends the implicit Java base read when needed and follows
  each direct requires and its transitive closure. It reads outgoing
  additional resolved reads, including `ALL-UNNAMED`. Descriptor exports
  visible to the reader precede applicable `--add-exports`; an automatic
  module exports its known packages. A package from distinct readable
  exporters reports a descriptor clash (or a positionless
  unnamed-compilation clash), and a file declaring a package exported by
  one of these modules reports J25016 at its package declaration.
- **Module-path archives**: Each entry on `--module-path` (`-p`) is a
  named module — explicit when the archive or exploded class directory
  contains `module-info.class` in its selected multi-release view
  (decoded via `vlie-library-index`' `Module` attribute reader,
  preserving `requires` with `transitive`, `exports`, and `packages`),
  and an automatic module otherwise for JARs (an exploded class
  directory without `module-info.class` is not a module, `REQ-6928`).
  Classes loaded from such an archive belong to that named module. Only
  an absent descriptor permits an automatic name. The main manifest's
  `Automatic-Module-Name` must be a Java name without extra whitespace.
  An invalid name or an unreadable archive, manifest or selected
  descriptor leaves the module unidentified. When the attribute is
  absent, filename derivation removes `.jar` and truncates at the first
  hyphen followed by ASCII digits and either a dot or the end. ASCII
  alphanumeric runs join with dots. The result may start with a digit
  but cannot be empty.
- **Platform allowlist**: `PLATFORM_MODULES` lists the standard JDK 21
  module set (~70 `java.*` and `jdk.*` modules) so a `requires` or
  `import module` naming a platform module is never flagged as not found
  when JDK descriptors are unavailable (`REQ-2807`). A readable JDK
  catalog supplies the actual module names of the selected release.
- **Unnamed-module root resolution
  (`module_path::unnamed_module_resolved(graph, options, path, target)`)**:
  Reads `JavacOptions` via `vlie_salsa::javac_options_of` with
  precedence `by_compilation`, then `by_module`, then `default` — so a
  compilation without `--module-path` (such as a Gradle `test` source
  set) does not inherit `main`'s module path and falsely trigger
  `J04009`. Root resolution follows `Modules.setupAllModules` at the
  file's target release: default roots are JDK system modules not marked
  `DO_NOT_RESOLVE_BY_DEFAULT` (incubators), narrowed to the closure of
  `--limit-modules` when given, and of those, at Java 11 and later each
  module that exports at least one package unqualified
  (`Target.allApiModulesAreRoots`); at Java 9 and 10, `java.se` when
  observable together with each module outside `java.*` that exports a
  package unqualified, so a `java.*` module `java.se` doesn't require
  (such as `java.xml.bind` at release 10) is not read, or every
  observable system module when `java.se` is not observable;
  `--add-modules` (expanding `ALL-MODULE-PATH` and `ALL-SYSTEM`) adds
  roots, and the resolved set is the `requires` closure of those roots
  (plus all automatic modules once one is resolved). `--limit-modules`
  bounds that closure and both `ALL-` forms too: a module it hides ends
  its branch, a module `--add-modules` names is observable without what
  it requires, and `java.base` is always resolved. A module's `requires`
  come from the graph — a workspace module's descriptor, then a JDK
  module's — and otherwise from the first module-path module of its
  name, so a workspace module the unnamed module resolves carries its
  own `requires` into the closure. A module-path module is never a
  default root unless `--add-modules` or a `requires` edge from a root
  brings it in. `visibility::emit_visibility` checks Java 9+ files of
  the unnamed module (with or without `--module-path`) against JDK,
  module-path, and resolved workspace modules, honoring `--add-exports`,
  `--add-modules`, `--limit-modules`, and `--patch-module` (`REQ-9785`),
  and skips files of an unknown module (`REQ-9784`). The import-module
  readability check uses known module-path descriptors even when the JDK
  catalog is unavailable.
- **`--module-source-path` placement check (`J25046`)**:
  `outside_module_source_path` triggers directly from
  `JavacOptions::module_source_path.is_some` (the last
  `--module-source-path` in `java_compiler_args`) for files with no
  placement and no owning descriptor; a multi-module compilation
  omitting `--module-source-path` from `java_compiler_args` does not
  trigger `J25046`.

### Diagnostics emitted by `module_diagnostics`

| Category                            | Codes                                                                                                                                                                                                                                                                                                                                                                                               | Summary                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| ----------------------------------- | --------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| Module graph & `requires`           | `J25001` (`ModuleNotFound`), `J25002` (`CyclicRequires`), `J25006` (`ModuleNameMismatch`), `J25007` (`PackageClashFromRequires`)                                                                                                                                                                                                                                                                    | Missing modules (not in the graph, the JDK catalog of the compilation's release or the compilation's class path; `PLATFORM_MODULES` stands in only when no JDK descriptors are available), `requires` cycles from the file's descriptor, exploded-module directory mismatch, and duplicate visible packages across concretely read modules.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| Services (`provides ... with`)      | `J25010` (`InvalidServiceImplementation`), `ProviderMethodReturnNotService`, `ServiceIsEnum`, `ServiceImplementationNotInModule`, `ServiceImplementationWithoutNoArgsConstructor`, `ServiceImplementationConstructorNotPublic`, `ServiceImplementationIsInner`, `ServiceImplementationNotPublic`                                                                                                    | Service type, subtype (`SubtypeChecker`), ownership, accessibility, constructor, and `provider` checks.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                   |
| `import module` (Java 25+, JEP 511) | `J25011` (`ImportModuleNotFound`), `J25012` (`ImportModuleDoesNotRead`), `J25045` (`ImportModuleDoesNotReadUnnamed`)                                                                                                                                                                                                                                                                                | Existence and readability of `import module M;`; unnamed-module files are never flagged with `J25012` (`REQ-5211`) and receive `J25045` when `M` is an unresolved JDK or module-path module.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                              |
| Packages & module layout            | `J25014` (`UnnamedPackageInNamedModule`), `J25016` (`PackageInOtherModule`), `J25044` (`ModuleInfoWithoutModule`), `J25046` (`NotInModuleOnModuleSourcePath`), `J25047` (`FileNotOnSourcePath`), `DuplicateModuleOnSourcePath`, `ModuleInfoNotAtModuleRoot`, `TooManyModules`                                                                                                                       | Split packages across read/exported modules (Java 9+, including patched and unnamed files against JDK and module-path exporters), unnamed packages in named modules, and single-/multi-module source-path placement checks.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                               |
| Cross-module visibility (`EJ04`)    | `J04002` (`TypeNotVisibleAcrossModule`), `J04003` (`PackageNotVisible`), `J04009` (`PackageNotReadFromUnnamed`), `J04010` (`PackageNotExportedToUnnamed`), `J04011` (`MemberOfUnreadModule`), `J04012` (`SignatureClassNotFound`)                                                                                                                                                                   | Single-type, static, and star imports (type and package), package-qualified `CLASS_TYPE`, `ANNOTATION`, and `CLASS_LITERAL_EXPR` nodes and constructor references, qualified `uses`/`provides` service and implementation names in `module-info.java`, expression type qualifiers of method, constructor, and initializer bodies, field initializers, and annotation values (`InferenceResult::type_names`, which covers method-reference qualifiers), and member-access sites in the same bodies (`visibility::emit_visibility` and `member_access.rs`) across project, `--module-path`, `--patch-module` archive, and JDK modules (`REQ-9779`, `REQ-9785`), decided by the file's module membership, honoring `--add-exports`, `--add-reads`, `--add-modules`, `--limit-modules`, and `--patch-module`, and suppressing follow-on member-site diagnostics on receivers whose type already received a visibility diagnostic in the file. |
| Module & `exports` lints            | `J25017` (`ModuleNameTerminalDigits`), `J25018` (`EmptyOrMissingOpenedPackage`), `J25019` (`ProvidedServiceNotExportedOrUsed`), `J25035` (`EmptyOrMissingExportedPackage`), `J24010` (`MissingExplicitConstructor`), `J25020`–`J25023` (`exports_leaks.rs`: `ExportedApiTypeNotAccessible`, `ExportedApiTypeNotExported`, `ExportedApiTypeQualifiedExport`, `ExportedApiTypeNotRequiredTransitive`) | Configurable javac module/exports warnings gated by `vlie_salsa::check_enabled`, checking exported API signatures and `@Documented` annotations.                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                                          |

**Layer placement of cross-module visibility and `import module`
diagnostics (`J04002`, `J04003`, `J04009`, `J04010`, `J25011`, `J25012`,
`J25045`)**: Cross-module visibility and `import module` diagnostics are
emitted by `module_diagnostics` in `vlie-analysis`, never by
`vlie_resolve::import_map::file_import_map`. Package export closures for
`import module M;` across workspace `module-info.java` descriptors,
classpath archives, and JDK modules live below `vlie-name-resolution` in
`vlie_def::module_imports` (reading `item_tree` only, without symbol
resolution, `REQ-2800`). The closure reads another module's main
descriptors, chosen by `FileCompilations::tests` as the graph's are, and
the importing file's own module through the descriptor the file is
compiled against (`REQ-2856`), which for a file a `ModulePlacements`
entry puts into a module is its compilation's descriptor of that module,
so `file_import_map` resolves all `import module` declarations without
inverting the `vlie-analysis -> vlie-name-resolution` crate dependency
or risking Salsa cycles. Cross-module readability and visibility
diagnostics remain in `module_diagnostics`, which re-walks `item_tree`
explicit imports and qualified `CLASS_TYPE` nodes through
`vlie_resolve::resolve_type_ref_to_id` so `file_import_map` and
`resolve_type_ref_to_id` agree on import targets. Revisit this split
only if the full `module_graph` diagnostic pass moves below
`vlie-name-resolution` without creating a Salsa cycle or if the two
paths diverge on target resolution.

`vlie-jpms::class_module_access` shares the module graph, membership,
class ownership, and read/export predicates with the diagnostic pass.
Java inference resolves a written type in its declaring file's imports
and uses an error type when the resolved class's module is proven
unreadable or its package unexported. Name resolution retains the class
identity for visibility diagnostics. Class file signatures and source
signatures read from another module retain their resolved class
identities for the consuming compilation, whose member accesses are then
checked with its own module readability. A source signature written in
the reader's own module is subject to that module's access facts. Thus a
readable module can expose a value of a class the consumer cannot name,
while a declaration in the consumer's own module that names an
inaccessible class has an erroneous type (REQ-5550). An unknown module
fact does not make a type erroneous. The access query reads the file's
projected graph so it follows descriptor edits independently of body
changes.

`module_import_packages` memoizes the exported packages by importing
file and module name (`REQ-9751`). The query reads the file's module
placement, compilation, and module options. The workspace descriptor
query reads item trees only for compiled `module-info.java` files. A
body edit in an ordinary source file leaves the export closure intact.
Changing a descriptor's exports or transitive requirements updates the
closure.

Single-unit `module-info` checks (`J25003`–`J25005`, `J25013`, `J25015`,
`J25024`, `J25026`, `J25027`) run separately in
`crates/analysis/vlie-analysis-modules/src/modules.rs`. The rules over
`uses` and `provides`, `J25008`, `J25009` and `J25025` among them, need
the classes those directives name, so one walk in
`module_graph/services.rs` applies them in javac's order.

Exported API signature checks in `exports_leaks/type_syntax.rs` traverse
class qualifiers and nested type arguments, arrays, and wildcard bounds
with explicit worklists, visiting nested arguments before the enclosing
name. The small-stack generated tests cover both walks and emission
order.

## Failure paths

- Missing facts suppress diagnostics rather than guessing: a file with
  no logical path, an unresolved type/import, or a module without a
  readable descriptor skips the check or treats readability as `"reads"`
  (`REQ-9784`).
- In a workspace that declares at least one named module
  (`graph.has_named_module`), a file with no `ModulePlacement`, no
  recorded compilation, and no module path that lies outside every
  module's `root_dir` is of an unknown module, a missing attribution
  fact (`REQ-9784`) rather than unnamed-module code — because extra
  source roots such as `src/test-jdk21/java` may be build-patched into a
  named module — so `visibility::emit_visibility`,
  `emit_module_import_diagnostics`' readability checks, and
  `emit_package_in_other_module` skip it.
- A file patched into a module whose descriptor neither the graph nor
  the module path holds is of an unknown module too, and reads nothing
  the checks can decide.
- A module absent from the graph and classpath but present in
  `PLATFORM_MODULES` is assumed present when no JDK descriptors are
  available for the compilation (`REQ-2807`).
- A `requires` cycle terminates safely via the visited `HashSet`
  (`REQ-2805`).
- On pre-Java-9 targets, `visibility::emit_visibility` and
  `emit_package_in_other_module` return early (`REQ-9714`);
  `import module` diagnostics gate on Java 25+.
