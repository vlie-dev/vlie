// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! JPMS module graph and cross-module diagnostics (theme `EJ25`).
//!
//! `module_graph` is a workspace-wide salsa query that reads every compilation
//! unit's `module-info` (and each source file's package) into an owned graph.
//! `module_diagnostics` re-walks a single file's CST and consults the graph,
//! as `projection` narrows it to what the file's checks read, to emit the
//! cross-module diagnostics. See `project/specs/SPC-0630-jpms-module-graph.md`.

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{Diagnostic, DiagnosticKind, Language, SyntaxKind};
use vlie_def::DeclKind;
use vlie_parser::SyntaxNode;
use vlie_parser::queries::{diet_cst, full_cst};
use vlie_salsa::{Db, DeclOrigin, FileId, SourceFile};

mod exports_leaks;
mod member_access;
mod membership;
mod module_path;
mod ownership;
mod projection;
mod sites;
mod visibility;

pub(crate) use module_path::option_modules;
use module_path::{ModulePath, PathModule};

/// Platform modules assumed present on the module path, so a `requires` naming
/// one is never flagged as not-found. The complete standard JDK module set
/// (`java --list-modules` against a stock JDK 21), not a hand-picked subset —
/// this list previously carried only 21 of the ~70 real platform modules,
/// missing ones as ordinary as `jdk.attach` (`com.sun.tools.attach`, present
/// in every JDK since 9), which made Mockito's own `module-info.java`
/// (`requires jdk.attach;`, needed for its inline-mock attach-API use) report
/// J25001 "module not found" against a perfectly standard platform module.
/// Names are stable across JDK releases (removals are vanishingly rare and
/// additions don't retroactively break old code), so a missing entry here is
/// always a bug, not a version-skew tradeoff.
const PLATFORM_MODULES: &[&str] = &[
    "java.base",
    "java.compiler",
    "java.datatransfer",
    "java.desktop",
    "java.instrument",
    "java.logging",
    "java.management",
    "java.management.rmi",
    "java.naming",
    "java.net.http",
    "java.prefs",
    "java.rmi",
    "java.scripting",
    "java.se",
    "java.security.jgss",
    "java.security.sasl",
    "java.smartcardio",
    "java.sql",
    "java.sql.rowset",
    "java.transaction.xa",
    "java.xml",
    "java.xml.crypto",
    "jdk.accessibility",
    "jdk.attach",
    "jdk.charsets",
    "jdk.compiler",
    "jdk.crypto.cryptoki",
    "jdk.crypto.ec",
    "jdk.dynalink",
    "jdk.editpad",
    "jdk.hotspot.agent",
    "jdk.httpserver",
    "jdk.incubator.vector",
    "jdk.internal.ed",
    "jdk.internal.jvmstat",
    "jdk.internal.le",
    "jdk.internal.opt",
    "jdk.internal.vm.ci",
    "jdk.internal.vm.compiler",
    "jdk.internal.vm.compiler.management",
    "jdk.jartool",
    "jdk.javadoc",
    "jdk.jcmd",
    "jdk.jconsole",
    "jdk.jdeps",
    "jdk.jdi",
    "jdk.jdwp.agent",
    "jdk.jfr",
    "jdk.jlink",
    "jdk.jpackage",
    "jdk.jshell",
    "jdk.jsobject",
    "jdk.jstatd",
    "jdk.localedata",
    "jdk.management",
    "jdk.management.agent",
    "jdk.management.jfr",
    "jdk.naming.dns",
    "jdk.naming.rmi",
    "jdk.net",
    "jdk.nio.mapmode",
    "jdk.random",
    "jdk.sctp",
    "jdk.security.auth",
    "jdk.security.jgss",
    "jdk.unsupported",
    "jdk.unsupported.desktop",
    "jdk.xml.dom",
    "jdk.zipfs",
];

/// The module names the archives on the class path of `file`'s compilation
/// provide, or the whole classpath's when the project model lists no
/// archives for it (REQ-6964): javac compiling a build module finds only the
/// modules its own path holds, never another build module's output that the
/// workspace's classpath pools, as mockito's pools `mockito-junit-jupiter`'s
/// classes beside mockito-core's.
#[salsa::tracked(returns(clone))]
fn compilation_module_names(db: &dyn Db, file: SourceFile) -> Arc<FxHashSet<SmolStr>> {
    let archives = db.file_compilations().and_then(|c| {
        let id = c.compilation_of(db, file.file_id(db))?;
        c.compilations(db).get(&id)?.archives.clone()
    });
    let (Some(archives), Some(classpath)) = (archives, db.classpath()) else {
        return classpath_module_names(db);
    };
    let names = classpath
        .jars(db)
        .iter()
        .filter(|entry| archives.contains(&entry.path))
        .filter_map(|entry| vlie_stubs::jar_module_name(db, entry.jar_id(db)))
        .collect();
    Arc::new(names)
}

/// Every module name the classpath provides, derived once.
///
/// Each lookup previously walked the whole classpath calling
/// `jar_module_name`, which opens an archive and reads its manifest, and a
/// `requires` naming something absent scanned *all* of it before answering.
/// hikaricp declares 11 `requires` against a 91-jar classpath, so its
/// 23-line `module-info.java` — a file with no function bodies at all — was
/// doing several hundred archive reads and measured as the single most
/// expensive file in the project. Deriving the set once makes each lookup a
/// hash probe.
#[salsa::tracked(returns(clone))]
pub fn classpath_module_names(db: &dyn Db) -> Arc<FxHashSet<SmolStr>> {
    let Some(classpath) = db.classpath() else {
        return Arc::new(FxHashSet::default());
    };
    let names = classpath
        .jars(db)
        .iter()
        .filter_map(|entry| vlie_stubs::jar_module_name(db, entry.jar_id(db)))
        .collect();
    Arc::new(names)
}

/// The module an archive the compilation of `from` reads is, named `name`:
/// the first such archive in the order its class view reads archives
/// (ADR-0571), as javac's `ModuleFinder` takes the first module of a name.
/// The pool can hold several versions of one module: jetty's holds
/// `jakarta.servlet` 5, an automatic module, beside the explicit 6 its ee10
/// modules compile against.
pub(crate) fn archive_module_named(
    db: &dyn Db,
    from: vlie_common::FileId,
    name: &str,
) -> Option<Arc<vlie_stubs::JarModule>> {
    vlie_def::archive_module_named(db, from, name)
}

/// The deprecation of the explicit module `name` the `module-info.class`
/// of the archive the compilation of `from` reads declares.
fn classpath_module_deprecation(
    db: &dyn Db,
    from: vlie_common::FileId,
    name: &str,
) -> Option<Deprecation> {
    let module = archive_module_named(db, from, name)?;
    class_file_deprecation(module.descriptor.as_ref()?.deprecation)
}

// ── graph data (owned — no `'db` types) ──────────────────────────────────

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequiresDir {
    pub name: SmolStr,
    /// `requires transitive`: a module reading this one reads `name` too.
    pub transitive: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PackageDir {
    pub package: SmolStr,
    pub targets: Vec<SmolStr>, // `to` clause; empty = unqualified
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProvidesDir {
    pub service: SmolStr,
    pub impls: Vec<SmolStr>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModuleNode {
    pub name: SmolStr,
    pub file: FileId,
    pub requires: Vec<RequiresDir>,
    pub exports: Vec<PackageDir>,
    pub provides: Vec<ProvidesDir>,
    /// Each `module-info.java` declaring this module, with its own
    /// directives and its root directory. Every source file whose logical
    /// path starts with a root directory is attributed to this module, and
    /// is checked against that descriptor's directives (REQ-2856).
    ///
    /// Usually one entry. A project whose test sources carry their own
    /// `module-info.java` repeating the main artifact's module name has
    /// several descriptors for one module — JLS §7.7 allows a module exactly
    /// one declaration, and a build that compiles both patches the second
    /// source root into the same module (`--patch-module`), so they describe
    /// one module and are merged into one node here. The node's own
    /// `requires` and `exports` are the union, which other modules read; a
    /// file of the module reads its own descriptor's. Descriptors whose file
    /// had no logical path are omitted, so this can be empty.
    pub descriptors: Vec<Descriptor>,
    /// Packages declared by the source files attributed to this module, in
    /// first-seen order and de-duplicated.
    pub packages: Vec<SmolStr>,
    /// Whether a declaration of the module is `@Deprecated`, and for removal.
    pub deprecation: Option<Deprecation>,
}

/// How a module declaration is deprecated (JLS 9.6.4.6).
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Deprecation {
    /// `@Deprecated`.
    Deprecated,
    /// `@Deprecated(forRemoval = true)`.
    ForRemoval,
}

/// One `module-info.java` of a module: the directives it declares itself,
/// which the source files under its root are compiled against.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Descriptor {
    /// The `module-info.java` that declares it.
    pub file: FileId,
    /// The descriptor's logical path with the trailing `/module-info.java`
    /// stripped (e.g. `/p/moduleA`).
    pub root_dir: SmolStr,
    /// The compilation that holds it, whose every source is in its module
    /// (ADR-0577); `None` when the workspace records no compilation for it.
    pub compilation: Option<vlie_salsa::CompilationId>,
    pub requires: Vec<RequiresDir>,
    pub exports: Vec<PackageDir>,
}

/// A JDK module, from the `Module` attribute of its `module-info` class
/// (ADR-0410).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JdkModule {
    pub name: SmolStr,
    pub requires: Vec<RequiresDir>,
    pub exports: Vec<PackageDir>,
    /// Every package the module holds.
    pub packages: Vec<SmolStr>,
    /// Whether its `module-info` class is `@Deprecated`, and for removal.
    pub deprecation: Option<Deprecation>,
    /// Whether its `ModuleResolution` attribute keeps it out of the unnamed
    /// module's default roots, as an incubator module's does in the run-time
    /// image and not in `ct.sym`.
    pub not_resolved_by_default: bool,
}

/// The module deprecation a class file's annotations state.
fn class_file_deprecation(deprecation: vlie_stubs::Deprecation) -> Option<Deprecation> {
    match deprecation {
        vlie_stubs::Deprecation::None => None,
        vlie_stubs::Deprecation::Deprecated => Some(Deprecation::Deprecated),
        vlie_stubs::Deprecation::ForRemoval => Some(Deprecation::ForRemoval),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ModuleGraph {
    pub modules: Arc<[ModuleNode]>,
    /// Whether the workspace declares at least one named module.
    pub has_named_module: bool,
    /// The JDK's modules at the release the compilation serves; empty when the
    /// JDK's descriptors can't be read, which leaves every rule over a JDK
    /// module to the missing-fact rule (REQ-9784).
    pub jdk_modules: Arc<[JdkModule]>,
}

impl ModuleGraph {
    fn by_name(&self, name: &str) -> Option<&ModuleNode> {
        self.modules.iter().find(|m| m.name == name)
    }
    fn contains(&self, name: &str) -> bool {
        self.modules.iter().any(|m| m.name == name) || self.jdk_module(name).is_some()
    }

    /// The JDK module named `name`.
    pub fn jdk_module(&self, name: &str) -> Option<&JdkModule> {
        self.jdk_modules.iter().find(|m| m.name == name)
    }

    /// The JDK module holding `package`.
    pub fn jdk_module_of_package(&self, package: &str) -> Option<&JdkModule> {
        self.jdk_modules
            .iter()
            .find(|m| m.packages.iter().any(|p| p == package))
    }

    /// The `requires` directives of the project or JDK module `name`, or
    /// `None` when the graph holds no descriptor for it.
    fn requires_of(&self, name: &str) -> Option<&[RequiresDir]> {
        self.by_name(name)
            .map(|m| m.requires.as_slice())
            .or_else(|| self.jdk_module(name).map(|m| m.requires.as_slice()))
    }

    /// The named module owning `file` (see [`Self::owning_descriptor`]).
    /// `None` for a file in no module (the unnamed module).
    pub fn owning_module(&self, db: &dyn Db, file: SourceFile) -> Option<&ModuleNode> {
        self.owning_module_index(db, file).map(|i| &self.modules[i])
    }

    /// Index into [`Self::modules`] of the module owning `file` (see
    /// [`Self::owning_descriptor`]).
    pub fn owning_module_index(&self, db: &dyn Db, file: SourceFile) -> Option<usize> {
        self.owner(db, file).map(|(module, _)| module)
    }

    /// The named module owning `file` and the descriptor the file is
    /// compiled against: the descriptor its compilation holds, as javac
    /// compiles every source of a compilation into the module its
    /// `module-info.java` declares (ADR-0577), and for a file of no known
    /// compilation the descriptor whose root directory is the longest prefix
    /// of its path (REQ-2856).
    pub fn owning_descriptor(
        &self,
        db: &dyn Db,
        file: SourceFile,
    ) -> Option<(&ModuleNode, &Descriptor)> {
        self.owner(db, file).map(|(module, descriptor)| {
            let node = &self.modules[module];
            (node, &node.descriptors[descriptor])
        })
    }

    /// The indexes of the module and of the descriptor owning `file`.
    fn owner(&self, db: &dyn Db, file: SourceFile) -> Option<(usize, usize)> {
        owner_in_modules(db, &self.modules, file)
    }

    /// Whether module `from` reads `to`, as JLS 7.7.1 defines it: a module
    /// reads itself, `java.base`, each module it requires, and each module
    /// that a module it reads requires transitively, and no other. The
    /// visited set ends a `requires` cycle (REQ-2805).
    ///
    /// A module the graph holds no descriptor for, `from`, `to` or one met
    /// on the way, is a missing fact, and readability involving it answers
    /// "reads" (REQ-9784), because nothing says what it requires.
    pub fn reads(&self, from: &str, to: &str) -> bool {
        match self.requires_of(from) {
            Some(direct) => self.reads_through(from, direct, to, None),
            None => true,
        }
    }

    /// Whether a file of module `from` compiled against a descriptor whose
    /// `requires` are `direct`, with the compiler options `options`, reads
    /// `to`, as [`Self::reads`] answers past the first edge (REQ-2856).
    ///
    /// Each `--add-reads from=target` in `options` reads as one more plain
    /// `requires target` of `from`, as javac appends it to the module's
    /// directives: `from` reads `target` and what `target` requires
    /// transitively. An `--add-reads` of a module met on the way is no
    /// `requires transitive`, so it gives `from` nothing.
    ///
    /// javac 25 follows an `ALL-UNNAMED` edge to every resolved module.
    /// Neither that edge nor a named `--add-reads` resolves a new module.
    pub fn reads_through(
        &self,
        from: &str,
        direct: &[RequiresDir],
        to: &str,
        options: Option<&vlie_salsa::JavacOptions>,
    ) -> bool {
        self.reads_through_with_path(from, direct, to, options, &ModulePath::default())
    }

    /// Like [`Self::reads_through`], additionally consulting the descriptors
    /// of `path`, the compilation's module path, so its modules participate
    /// in JLS 7.7.1 readability rather than falling back to the missing-fact
    /// rule.
    fn reads_through_with_path(
        &self,
        from: &str,
        direct: &[RequiresDir],
        to: &str,
        options: Option<&vlie_salsa::JavacOptions>,
        path: &ModulePath,
    ) -> bool {
        if from == to || to == "java.base" {
            return true;
        }
        let path_mod = |name: &str| path.named(name);
        let target_is_known = self.requires_of(to).is_some() || path_mod(to).is_some();
        if !target_is_known {
            return true;
        }
        let target_is_automatic =
            self.requires_of(to).is_none() && path_mod(to).is_some_and(PathModule::is_automatic);
        let mut stack: Vec<&str> = direct.iter().map(|r| r.name.as_str()).collect();
        if let Some(opts) = options {
            let mut resolved = None;
            for (module, targets) in &opts.add_reads {
                if module.as_str() != from {
                    continue;
                }
                // Modules.initAddReads accepts only modules already resolved.
                // Its transitive walk through the unnamed module reaches that
                // same set (PackageNotVisible_all_unnamed_unresolved).
                let resolved = resolved.get_or_insert_with(|| {
                    let roots = self
                        .modules
                        .iter()
                        .filter(|m| m.name.as_str() != from)
                        .map(|m| m.name.clone())
                        .chain(direct.iter().map(|r| r.name.clone()))
                        .collect();
                    module_path::resolve_roots(self, opts, path, roots)
                });
                for target in targets {
                    if target == "ALL-UNNAMED" {
                        if resolved.contains(to) {
                            return true;
                        }
                    } else if resolved.contains(target) {
                        stack.push(target.as_str());
                    }
                }
            }
        }
        let mut seen: FxHashSet<&str> = FxHashSet::default();
        while let Some(current) = stack.pop() {
            if current == to {
                return true;
            }
            if !seen.insert(current) {
                continue;
            }
            if let Some(requires) = self.requires_of(current) {
                stack.extend(
                    requires
                        .iter()
                        .filter(|r| r.transitive)
                        .map(|r| r.name.as_str()),
                );
                continue;
            }
            if let Some(module) = path_mod(current) {
                if module.is_automatic() {
                    // JLS 7.7.1: a named module reading any automatic module
                    // reads every automatic module.
                    if target_is_automatic {
                        return true;
                    }
                    continue;
                }
                stack.extend(
                    module
                        .requires
                        .iter()
                        .filter(|r| r.transitive)
                        .map(|r| r.name.as_str()),
                );
                continue;
            }
            // Missing-fact rule (REQ-9784): an intermediate module without a
            // descriptor may transitively require `to`.
            return true;
        }
        false
    }
}

/// The indexes of the module and descriptor owning `file` within `modules`.
fn owner_in_modules(
    db: &dyn Db,
    modules: &[ModuleNode],
    file: SourceFile,
) -> Option<(usize, usize)> {
    let compilation = db
        .file_compilations()
        .and_then(|c| c.compilation_of(db, file.file_id(db)));
    if let Some(compilation) = compilation {
        let held = modules.iter().enumerate().find_map(|(i, m)| {
            m.descriptors
                .iter()
                .position(|d| d.compilation.as_ref() == Some(&compilation))
                .map(|j| (i, j))
        });
        if held.is_some() {
            return held;
        }
    }
    let path = file.path(db);
    if path.is_empty() {
        return None;
    }
    modules
        .iter()
        .enumerate()
        .flat_map(|(i, m)| {
            m.descriptors
                .iter()
                .enumerate()
                .filter(|(_, d)| !d.root_dir.is_empty() && path_under(path, &d.root_dir))
                .map(move |(j, d)| (i, j, d.root_dir.len()))
        })
        .max_by_key(|&(_, _, len)| len)
        .map(|(i, j, _)| (i, j))
}

/// Convert the decoded JDK module descriptors of `archive`, keyed as
/// [`vlie_stubs::jdk_module_descriptors_for_archive`] keys them, into
/// [`JdkModule`] nodes once per archive version and release.
#[salsa::tracked(returns(clone))]
fn jdk_modules_for_archive<'db>(
    db: &'db dyn Db,
    archive: vlie_salsa::JarId<'db>,
) -> Arc<[JdkModule]> {
    vlie_stubs::jdk_module_descriptors_for_archive(db, archive)
        .iter()
        .map(|d| JdkModule {
            name: d.name.clone(),
            requires: d
                .requires
                .iter()
                .map(|r| RequiresDir {
                    name: r.name.clone(),
                    transitive: r.transitive,
                })
                .collect(),
            exports: d
                .exports
                .iter()
                .map(|e| PackageDir {
                    package: e.package.clone(),
                    targets: e.targets.clone(),
                })
                .collect(),
            packages: d.packages.clone(),
            deprecation: class_file_deprecation(d.deprecation),
            not_resolved_by_default: d.not_resolved_by_default,
        })
        .collect()
}

fn jdk_modules_for_resolved_archive<'db>(
    db: &'db dyn Db,
    resolved: Option<vlie_salsa::JarId<'db>>,
) -> Arc<[JdkModule]> {
    resolved.map_or_else(Arc::default, |archive| jdk_modules_for_archive(db, archive))
}

/// The module graph with the JDK's modules of `archive`, the archive a
/// compilation's `--release` or `PlatformArchive` selects: the workspace's
/// graph itself when that is the workspace's default JDK, else its project
/// modules, shared without cloning, beside that archive's modules.
fn graph_with_jdk(db: &dyn Db, archive: Option<vlie_salsa::JarId<'_>>) -> Arc<ModuleGraph> {
    let base = module_graph(db);
    if archive == vlie_stubs::jdk_module_archive_for_release(db, None) {
        return base;
    }
    Arc::new(ModuleGraph {
        modules: Arc::clone(&base.modules),
        has_named_module: base.has_named_module,
        jdk_modules: jdk_modules_for_resolved_archive(db, archive),
    })
}

/// Whether logical `path` lies under directory `dir` (a whole-segment prefix):
/// `path == dir` or `path` starts with `dir` + `/`.
fn path_under(path: &str, dir: &str) -> bool {
    path == dir
        || (path.len() > dir.len() && path.as_bytes()[dir.len()] == b'/' && path.starts_with(dir))
}

/// Build the workspace module graph from every compilation unit's `module-info`.
#[salsa::tracked(returns(clone))]
pub fn module_graph(db: &dyn Db) -> Arc<ModuleGraph> {
    let Some(workspace) = db.workspace() else {
        return Arc::new(ModuleGraph::default());
    };
    let files = workspace.files(db).clone();

    // Pass 1: parse every `module-info` into a module node, recording each
    // module's root directory from its file's logical path.
    let mut modules = Vec::new();
    for &file_id in files.iter() {
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        if sf.language(db) != Language::Java {
            continue;
        }
        let path = sf.path(db).clone();
        // JLS §7.7: a module declaration lives in `module-info.java` and
        // nowhere else. Filtering on the name first means the diet parse below
        // runs for the handful of module descriptors in a project rather than
        // for every Java file in it.
        // A descriptor on a source path names the module javac compiles
        // into, which the graph doesn't hold (ADR-0570). One the build's
        // compiler skips declares no module at all, as guava's excluded
        // `module-info.java` leaves its classes in the unnamed module
        // (REQ-9903).
        if !vlie_parser::is_java_module_info_path(&path)
            || vlie_salsa::is_source_path_file(db, file_id)
            || db.default_build().is_some_and(|b| !b.builds(db, file_id))
        {
            continue;
        }
        let root = diet_cst(db, sf).cst();
        for module_decl in root
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODULE_DECL)
        {
            let mut node = parse_module(&module_decl, file_id, &path);
            let compilation = db
                .file_compilations()
                .and_then(|c| c.compilation_of(db, file_id));
            for descriptor in &mut node.descriptors {
                descriptor.compilation = compilation.clone();
            }
            merge_module(&mut modules, node);
        }
    }
    let has_named_module = !modules.is_empty();

    // Pass 2: attribute each source file's package to its owning module, so
    // split-package and cross-module visibility checks can query which module
    // owns a package.
    if has_named_module {
        attribute_packages(db, &files, &mut modules);
    }
    let jdk_modules =
        jdk_modules_for_resolved_archive(db, vlie_stubs::jdk_module_archive_for_release(db, None));
    Arc::new(ModuleGraph {
        modules: Arc::from(modules),
        has_named_module,
        jdk_modules,
    })
}

/// Fill each module node's `packages` list by attributing every source file
/// (non-`module-info`) to the module owning its logical path.
fn attribute_packages(db: &dyn Db, files: &[FileId], modules: &mut [ModuleNode]) {
    // Collect (owning module index, package) pairs first to avoid borrowing
    // `modules` mutably while `owner_in_modules` borrows it immutably.
    let mut adds: Vec<(usize, SmolStr)> = Vec::new();
    // Built on the first file no module's root holds, once per graph.
    let mut overlays: Option<FxHashMap<vlie_salsa::CompilationId, Vec<usize>>> = None;
    for &file_id in files {
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        if sf.language(db) != Language::Java {
            continue;
        }
        let path = sf.path(db);
        if path.is_empty() {
            continue;
        }
        // Skip `module-info` compilation units — they declare no package
        // type — and source path files, which no compilation compiles.
        if vlie_parser::is_java_module_info_path(path)
            || vlie_salsa::is_source_path_file(db, file_id)
        {
            continue;
        }
        // The package comes from `file_package`, a projection of the
        // `ItemTree`, not a full parse: a body, declaration or import edit
        // leaves the projected package equal, so the graph stays memoized.
        let Some(pkg) = vlie_def::queries::file_package(db, sf)
            .as_ref()
            .map(package_to_smolstr)
        else {
            continue;
        };
        if let Some((idx, _)) = owner_in_modules(db, modules, sf) {
            adds.push((idx, pkg));
        } else if let Some(fc) = db.file_compilations()
            && let Some(comp) = fc.compilation_of(db, file_id)
            && let Some(overlay_mods) = overlays
                .get_or_insert_with(|| overlay_modules(db, fc, modules))
                .get(&comp)
        {
            adds.extend(overlay_mods.iter().map(|&idx| (idx, pkg.clone())));
        }
    }
    for (idx, pkg) in adds {
        let pkgs = &mut modules[idx].packages;
        if !pkgs.contains(&pkg) {
            pkgs.push(pkg);
        }
    }
}

/// The modules whose descriptor lives in an overlay of each compilation, by
/// the compilation the overlay builds on. A multi-release JAR's overlay
/// compilations (`compile-java11` or `compile-java18` depending on `main`)
/// hold `module-info.java` while the base packages live in `main`, so a base
/// package belongs to each module whose descriptor's compilation, other than
/// a test compilation, depends on the base's in the same workspace module.
fn overlay_modules(
    db: &dyn Db,
    fc: vlie_salsa::FileCompilations,
    modules: &[ModuleNode],
) -> FxHashMap<vlie_salsa::CompilationId, Vec<usize>> {
    let table = fc.compilations(db);
    let tests = fc.tests(db);
    let mut overlays: FxHashMap<vlie_salsa::CompilationId, Vec<usize>> = FxHashMap::default();
    for (idx, module) in modules.iter().enumerate() {
        let bases = module
            .descriptors
            .iter()
            .filter_map(|d| d.compilation.as_ref())
            .filter(|overlay| !tests.contains(*overlay))
            .filter_map(|overlay| Some((overlay, table.get(overlay)?)))
            .flat_map(|(overlay, compilation)| {
                compilation
                    .depends_on
                    .iter()
                    .filter(move |base| base.module == overlay.module)
            });
        for base in bases {
            let modules = overlays.entry(base.clone()).or_default();
            if !modules.contains(&idx) {
                modules.push(idx);
            }
        }
    }
    overlays
}

/// Dot-joined form of an `ItemTree` package name.
fn package_to_smolstr(pkg: &vlie_def::PackageName) -> SmolStr {
    let mut out = String::new();
    for (i, seg) in pkg.segments().iter().enumerate() {
        if i > 0 {
            out.push('.');
        }
        out.push_str(seg.as_str());
    }
    SmolStr::new(out)
}

pub(crate) fn file_package(root: &SyntaxNode) -> Option<SmolStr> {
    let pkg_decl = root
        .children()
        .find(|c| c.kind() == SyntaxKind::PACKAGE_DECL)?;
    let mut segs = Vec::new();
    for child in pkg_decl.children() {
        if child.kind() == SyntaxKind::NAME_REF
            && let Some(id) = nameref_ident(&child)
        {
            segs.push(id);
        }
    }
    if segs.is_empty() {
        // Fall back to reading raw IDENT tokens (some grammars flatten the name).
        for tok in pkg_decl
            .children_with_tokens()
            .filter_map(|c| c.into_token())
        {
            if tok.kind() == SyntaxKind::IDENT {
                segs.push(SmolStr::new(tok.text()));
            }
        }
    }
    if segs.is_empty() {
        None
    } else {
        Some(SmolStr::new(segs.join(".")))
    }
}

/// Fold one parsed descriptor into `modules`, keyed by module **name**.
///
/// A module is identified by its name, not by the file that declares it. JLS
/// §7.7 gives a module exactly one declaration, so several `module-info.java`
/// files naming the same module are not several modules: that is the layout of
/// a project whose test sources repeat the main artifact's module name
/// (jackson-databind's `src/main/java` and `src/test/java` both declare
/// `module tools.jackson.databind`), which the build compiles as one patched
/// module. Every root directory attributes to the same node, so a test
/// source's use of a main-source package is intra-module (JLS §6.6.1:
/// `exports`/`requires` govern access *across* modules only). The node's
/// directives are the union, which other modules read, and each descriptor
/// keeps its own, which the files under its root are checked against
/// (REQ-2856): javac compiles the test root against the test descriptor.
fn merge_module(modules: &mut Vec<ModuleNode>, node: ModuleNode) {
    let Some(existing) = modules.iter_mut().find(|m| m.name == node.name) else {
        modules.push(node);
        return;
    };
    for descriptor in node.descriptors {
        if !existing
            .descriptors
            .iter()
            .any(|d| d.root_dir == descriptor.root_dir)
        {
            existing.descriptors.push(descriptor);
        }
    }
    for req in node.requires {
        if !existing.requires.contains(&req) {
            existing.requires.push(req);
        }
    }
    for exp in node.exports {
        if !existing.exports.contains(&exp) {
            existing.exports.push(exp);
        }
    }
    for prov in node.provides {
        if !existing.provides.contains(&prov) {
            existing.provides.push(prov);
        }
    }
    existing.deprecation = existing.deprecation.or(node.deprecation);
}

/// Parse a `MODULE_DECL` into an owned [`ModuleNode`]. `path` is the logical
/// path of the enclosing `module-info.java`, used to derive the module's root
/// directory for source-file attribution.
fn parse_module(node: &SyntaxNode, file: FileId, path: &str) -> ModuleNode {
    let name = module_name(node);
    let root_dir = module_root_dir(path);
    let mut requires = Vec::new();
    let mut exports = Vec::new();
    let mut provides = Vec::new();

    if let Some(body) = node
        .children()
        .find(|c| c.kind() == SyntaxKind::MODULE_BODY)
    {
        for directive in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
        {
            let (kw, operands) = directive_operands(&directive);
            match kw.as_deref() {
                Some("requires") => {
                    if let Some(first) = operands.first() {
                        requires.push(RequiresDir {
                            name: first.clone(),
                            transitive: directive_has_modifier(&directive, "transitive"),
                        });
                    }
                }
                Some("exports") => {
                    if let Some((pkg, targets)) = split_to(&operands, &directive) {
                        exports.push(PackageDir {
                            package: pkg,
                            targets,
                        });
                    }
                }
                Some("provides") => {
                    if let Some((svc, impls)) = split_with(&directive) {
                        provides.push(ProvidesDir {
                            service: svc,
                            impls,
                        });
                    }
                }
                _ => {}
            }
        }
    }
    let descriptors = if root_dir.is_empty() {
        Vec::new()
    } else {
        vec![Descriptor {
            file,
            root_dir,
            compilation: None,
            requires: requires.clone(),
            exports: exports.clone(),
        }]
    };
    ModuleNode {
        name,
        file,
        requires,
        exports,
        provides,
        descriptors,
        packages: Vec::new(),
        deprecation: module_deprecation(node),
    }
}

/// How the annotations of a module declaration deprecate it: those in the
/// declaration's modifier list.
fn module_deprecation(module_decl: &SyntaxNode) -> Option<Deprecation> {
    vlie_parser::ast::java::modifier_annotations(module_decl)
        .map(|annotation| vlie_parser::AstNode::syntax(&annotation).clone())
        .filter_map(|annotation| {
            let tokens: Vec<_> = annotation
                .descendants_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| !t.kind().is_trivia())
                .collect();
            let name = tokens
                .iter()
                .take_while(|t| t.kind() != SyntaxKind::L_PAREN)
                .filter(|t| t.kind() == SyntaxKind::IDENT)
                .last()?;
            if name.text() != "Deprecated" {
                return None;
            }
            let for_removal = tokens.windows(3).any(|w| {
                w[0].text() == "forRemoval" && w[1].text() == "=" && w[2].text() == "true"
            });
            Some(if for_removal {
                Deprecation::ForRemoval
            } else {
                Deprecation::Deprecated
            })
        })
        .max_by_key(|d| *d == Deprecation::ForRemoval)
}

/// The module root directory for a `module-info.java` at logical `path`: `path`
/// with the trailing `/module-info.java` (or bare `module-info.java`) removed.
/// Empty when `path` is empty or is not a `module-info.java` path.
fn module_root_dir(path: &str) -> SmolStr {
    if path == "module-info.java" {
        return SmolStr::default();
    }
    match path.strip_suffix("/module-info.java") {
        Some(dir) => SmolStr::new(dir),
        None => SmolStr::default(),
    }
}

/// The dotted module name of a `MODULE_DECL` (the `NAME_REF`s before the body).
fn module_name(node: &SyntaxNode) -> SmolStr {
    let mut segs = Vec::new();
    for child in node.children() {
        if child.kind() == SyntaxKind::MODULE_BODY {
            break;
        }
        if child.kind() == SyntaxKind::NAME_REF
            && let Some(id) = nameref_ident(&child)
        {
            segs.push(id);
        }
    }
    SmolStr::new(segs.join("."))
}

/// The `IDENT` of a `NAME_REF` node.
fn nameref_ident(nr: &SyntaxNode) -> Option<SmolStr> {
    nr.children_with_tokens()
        .filter_map(|c| c.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| SmolStr::new(t.text()))
}

/// The directive keyword and its dotted-name operands (each `NAME_REF` run
/// joined by `.`), ignoring `to`/`with`/modifier keywords.
///
/// Two things end an operand run: a keyword `IDENT` (`to`, `with`, a modifier)
/// and a `COMMA`. The comma matters because `to` and `with` take *lists* — JLS
/// §7.7.2 `exports PackageName to ModuleName {, ModuleName}`, §7.7.4
/// `provides TypeName with TypeName {, TypeName}`. Splitting on the keyword
/// alone folded every item of such a list into one dotted pseudo-name
/// (`exports p to b, c, d` yielded the single target `b.c.d`), so a qualified
/// export matched none of the modules it actually named and reported each of
/// them as unable to see the package.
fn directive_operands(node: &SyntaxNode) -> (Option<SmolStr>, Vec<SmolStr>) {
    let (keyword, operands) = directive_operand_segments(node);
    let operands = operands
        .into_iter()
        .map(|segments| {
            let names: Vec<&str> = segments.iter().map(|(name, _)| name.as_str()).collect();
            SmolStr::new(names.join("."))
        })
        .collect();
    (keyword, operands)
}

/// The directive keyword and its operands as [`directive_operands`] splits
/// them, each operand as its segments with their ranges.
fn directive_operand_segments(
    node: &SyntaxNode,
) -> (Option<SmolStr>, Vec<Vec<(SmolStr, rowan::TextRange)>>) {
    let mut keyword: Option<SmolStr> = None;
    let mut operands: Vec<Vec<(SmolStr, rowan::TextRange)>> = Vec::new();
    let mut current: Vec<(SmolStr, rowan::TextRange)> = Vec::new();
    for child in node.children_with_tokens() {
        if let Some(t) = child.as_token() {
            if t.kind() == SyntaxKind::IDENT || t.kind() == SyntaxKind::COMMA {
                if keyword.is_none() && t.kind() == SyntaxKind::IDENT {
                    keyword = Some(SmolStr::new(t.text()));
                }
                if !current.is_empty() {
                    operands.push(std::mem::take(&mut current));
                }
            }
        } else if let Some(n) = child.as_node()
            && n.kind() == SyntaxKind::NAME_REF
            && let Some(id) = nameref_ident(n)
        {
            current.push((id, n.text_range()));
        }
    }
    if !current.is_empty() {
        operands.push(current);
    }
    (keyword, operands)
}

/// Whether a directive carries the modifier `word` (`requires transitive m`):
/// a token of the directive itself, since every module name is a `NAME_REF`
/// node, so a module that happens to be named `transitive` isn't mistaken
/// for the modifier.
fn directive_has_modifier(node: &SyntaxNode, word: &str) -> bool {
    node.children_with_tokens()
        .filter_map(|c| c.into_token())
        .any(|t| t.text() == word)
}

/// For `exports P [to M1, M2]`: the package and its target modules.
fn split_to(operands: &[SmolStr], _node: &SyntaxNode) -> Option<(SmolStr, Vec<SmolStr>)> {
    let pkg = operands.first()?.clone();
    let targets = operands[1..].to_vec();
    Some((pkg, targets))
}

/// For `provides S with Impl1, Impl2`: the service and its implementations.
/// Operand order is `S`, then each `with` implementation.
fn split_with(node: &SyntaxNode) -> Option<(SmolStr, Vec<SmolStr>)> {
    let (_, operands) = directive_operands(node);
    let service = operands.first()?.clone();
    let impls = operands[1..].to_vec();
    Some((service, impls))
}

// ── diagnostics ──────────────────────────────────────────────────────────

/// The diagnostics the module graph reports. Each one's check inspects one
/// compilation unit, so it counts once per Java file (REQ-3916).
const MODULE_CODES: &[DiagnosticKind] = &[
    DiagnosticKind::CyclicRequires,
    DiagnosticKind::DuplicateModuleOnSourcePath,
    DiagnosticKind::EmptyOrMissingExportedPackage,
    DiagnosticKind::ModuleInfoNotAtModuleRoot,
    DiagnosticKind::ModuleInfoWithoutModule,
    DiagnosticKind::NotInModuleOnModuleSourcePath,
    DiagnosticKind::FileNotOnSourcePath,
    DiagnosticKind::ProviderMethodReturnNotService,
    DiagnosticKind::TooManyModules,
    DiagnosticKind::ExportedApiTypeNotAccessible,
    DiagnosticKind::ExportedApiTypeNotExported,
    DiagnosticKind::ExportedApiTypeNotRequiredTransitive,
    DiagnosticKind::ExportedApiTypeQualifiedExport,
    DiagnosticKind::ImportModuleDoesNotRead,
    DiagnosticKind::ImportModuleDoesNotReadUnnamed,
    DiagnosticKind::ImportModuleNotFound,
    DiagnosticKind::InvalidServiceImplementation,
    DiagnosticKind::ModuleNameMismatch,
    DiagnosticKind::ModuleNotFound,
    DiagnosticKind::PackageClashFromRequires,
    DiagnosticKind::PackageInOtherModule,
    DiagnosticKind::PackageNotVisible,
    DiagnosticKind::PackageNotReadFromUnnamed,
    DiagnosticKind::PackageNotExportedToUnnamed,
    DiagnosticKind::MemberOfUnreadModule,
    DiagnosticKind::SignatureClassNotFound,
    DiagnosticKind::TypeNotVisibleAcrossModule,
    DiagnosticKind::UnnamedPackageInNamedModule,
    DiagnosticKind::ServiceIsEnum,
    DiagnosticKind::ServiceImplementationNotInModule,
    DiagnosticKind::ServiceImplementationWithoutNoArgsConstructor,
    DiagnosticKind::ServiceImplementationConstructorNotPublic,
    DiagnosticKind::ServiceImplementationIsInner,
    DiagnosticKind::ServiceImplementationNotPublic,
    DiagnosticKind::UnresolvedQualifierSegment,
    DiagnosticKind::UnresolvedTypeRef,
];

/// Cross-module diagnostics for a single compilation unit `file`.
#[salsa::tracked(lru = 128, returns(clone))]
pub fn module_diagnostics(db: &dyn Db, file: SourceFile) -> Arc<[Diagnostic]> {
    Arc::from(module_diagnostics_inner(db, file))
}

/// Sizes the memo of [`module_diagnostics`] to `cap` files.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    module_diagnostics::set_lru_capacity(db, cap);
}

fn module_diagnostics_inner(db: &dyn Db, file: SourceFile) -> Vec<Diagnostic> {
    if file.language(db) != Language::Java {
        return Vec::new();
    }
    let _span =
        vlie_common::phase_spans::enter(vlie_common::counters::AnalysisPhase::SemanticChecks);
    vlie_common::counters::record_stage(MODULE_CODES, 1);
    let graph = projection::file_graph(db, file);
    let modules = membership::FileModules::new(db, file, &graph);
    let root = full_cst(db, file).cst();
    let mut out = Vec::new();

    let module_decls: Vec<SyntaxNode> = root
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DECL)
        .collect();

    // J25047 — javac's single-module mode, given a source path, compiles a
    // named module's files only from it (`Modules.checkSourceLocation`).
    if file_not_on_source_path(db, file, &graph)
        && let Some(first) = root
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| !t.kind().is_trivia())
    {
        out.push(Diagnostic::new(
            DiagnosticKind::FileNotOnSourcePath,
            first.text_range(),
        ));
    }

    // J25011/J25012 — `import module M;` existence and readability. Applies to
    // any Java compilation unit (source file or `module-info`).
    emit_module_import_diagnostics(db, file, &modules, &mut out);

    // J04002, J04003, J04009–J04012 — what the file names and reaches across
    // modules.
    let inaccessible = visibility::emit_visibility(db, file, &root, &modules, &mut out);

    if module_decls.is_empty() && vlie_parser::is_java_module_info_path(file.path(db)) {
        // J25044 — javac enters each descriptor of a module source path as
        // its directory's module, and one that declares none is an error
        // there, reported at its first declaration or, with none, at its end
        // (`Modules.enterModule`). Compiling a single module, javac reads
        // such a file as an ordinary compilation unit.
        if matches!(
            placement(db, file),
            Some(vlie_salsa::ModulePlacement::SourcePath { .. })
        ) {
            let kind = DiagnosticKind::ModuleInfoWithoutModule;
            out.push(match root.children().next() {
                Some(first) => Diagnostic::new(kind, first.text_range()),
                None => Diagnostic::at_point(kind, root.text_range().end()),
            });
        }
        return out;
    }

    if module_decls.is_empty() && outside_module_source_path(db, file, &graph) {
        // J25046 — javac's multi-module mode compiles a file only from a
        // module's directory on the module source path, and reports one
        // outside every such directory at its first token
        // (`Modules.setCompilationUnitModules`); a file of comments alone
        // has no definitions and joins the unnamed module unreported.
        if let Some(first) = root
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| !t.kind().is_trivia() && t.kind() != SyntaxKind::EOF)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::NotInModuleOnModuleSourcePath,
                first.text_range(),
            ));
        }
        return out;
    }

    if module_decls.is_empty() {
        // A source file: J25014 — no package in a named module.
        emit_unnamed_package(db, file, &root, &mut out);
        // J25016 — the file's package is also owned by another module.
        emit_package_in_other_module(&root, &modules, &mut out);
        emit_missing_explicit_ctor(db, file, &root, &graph, &mut out);
        // J25020–J25023 — the exported API names a type clients can't use.
        exports_leaks::emit_exports_leaks(db, file, &root, &graph, &mut out);
        return out;
    }

    for module_decl in &module_decls {
        emit_module_info_diagnostics(db, file, module_decl, &graph, &inaccessible, &mut out);
        emit_module_warnings(db, file, module_decl, &graph, &mut out);
    }
    out
}

/// Whether the configurable module warning `kind` runs, counting one
/// execution when it does (REQ-3915).
fn warning_runs(db: &dyn Db, file: SourceFile, kind: DiagnosticKind) -> bool {
    let enabled = vlie_salsa::check_enabled(db, file.file_id(db), kind);
    if enabled {
        vlie_common::counters::record_check(kind);
    }
    enabled
}

/// `J24010` — a class that clients of its module can see, in a package the
/// file's descriptor exports to every module, declares no constructor, so its default
/// constructor (JLS 8.8.9) becomes API nobody wrote. A class is visible
/// outside when it and every class enclosing it are `public` or
/// `protected`, or are members of an interface; a local class, an enum and
/// a record are never checked, nor is a package exported only `to` named
/// modules.
fn emit_missing_explicit_ctor(
    db: &dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    graph: &ModuleGraph,
    out: &mut Vec<Diagnostic>,
) {
    if !warning_runs(db, file, DiagnosticKind::MissingExplicitConstructor) {
        return;
    }
    // The file's own descriptor decides, because a test root with its own
    // `module-info.java` is compiled against it and not the main one
    // (REQ-2856).
    let Some((module, descriptor)) = graph.owning_descriptor(db, file) else {
        return;
    };
    let Some(package) = file_package(root) else {
        return;
    };
    if !descriptor
        .exports
        .iter()
        .any(|e| e.package == package && e.targets.is_empty())
    {
        return;
    }
    for class in root
        .descendants()
        .filter(|n| n.kind() == SyntaxKind::CLASS_DECL)
    {
        if !visible_outside_package(&class) {
            continue;
        }
        let declares_constructor = class
            .children()
            .filter(|c| c.kind() == SyntaxKind::CLASS_BODY)
            .flat_map(|body| body.children())
            .any(|m| m.kind() == SyntaxKind::CONSTRUCTOR_DECL);
        if declares_constructor {
            continue;
        }
        // javac reports at the `class` keyword.
        let keyword = class
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.kind() == SyntaxKind::CLASS_KW);
        let name = class
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME)
            .and_then(|n| {
                n.children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
            });
        let (Some(keyword), Some(name)) = (keyword, name) else {
            continue;
        };
        out.push(Diagnostic::with_args(
            DiagnosticKind::MissingExplicitConstructor,
            keyword.text_range(),
            [
                SmolStr::new(name.text()),
                package.clone(),
                module.name.clone(),
            ],
        ));
    }
}

/// Whether a type declaration and every type declaration enclosing it are
/// `public`, `protected` or interface members, with no body between them.
fn visible_outside_package(class: &SyntaxNode) -> bool {
    let is_type = |k: SyntaxKind| {
        matches!(
            k,
            SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL
        )
    };
    let mut decl = class.clone();
    loop {
        let parent = decl.parent();
        let enclosing = parent.as_ref().and_then(|p| match p.kind() {
            SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY => {
                p.parent().filter(|g| is_type(g.kind()))
            }
            _ => None,
        });
        let interface_member = enclosing.as_ref().is_some_and(|e| {
            matches!(
                e.kind(),
                SyntaxKind::INTERFACE_DECL | SyntaxKind::ANNOTATION_DECL
            )
        });
        let accessible = interface_member
            || decl
                .children()
                .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
                .flat_map(|m| m.children_with_tokens())
                .any(|t| matches!(t.kind(), SyntaxKind::PUBLIC_KW | SyntaxKind::PROTECTED_KW));
        if !accessible {
            return false;
        }
        match (parent.map(|p| p.kind()), enclosing) {
            (Some(SyntaxKind::SOURCE_FILE), _) => return true,
            (_, Some(e)) => decl = e,
            _ => return false,
        }
    }
}

/// The warnings javac reports over a module declaration (JLS 7.7):
/// `J25017` for each name component ending in a digit, `J25018` for an
/// `opens` of a package the module holds no compilation unit of, and
/// `J25019` for a service of the module's own that it provides but neither
/// exports nor uses.
fn emit_module_warnings(
    db: &dyn Db,
    file: SourceFile,
    module_decl: &SyntaxNode,
    graph: &ModuleGraph,
    out: &mut Vec<Diagnostic>,
) {
    if warning_runs(db, file, DiagnosticKind::ModuleNameTerminalDigits) {
        let components = module_decl
            .children()
            .take_while(|c| c.kind() != SyntaxKind::MODULE_BODY)
            .filter(|c| c.kind() == SyntaxKind::NAME_REF);
        for component in components {
            let Some(ident) = component
                .children_with_tokens()
                .filter_map(|c| c.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
            else {
                continue;
            };
            if ident.text().ends_with(|c: char| c.is_ascii_digit()) {
                // A later component is selected from the name before it, so
                // its range takes in the `.` javac reports it at.
                let dot = std::iter::successors(component.prev_sibling_or_token(), |e| {
                    e.prev_sibling_or_token()
                })
                .find(|e| !e.kind().is_trivia())
                .filter(|e| e.kind() == SyntaxKind::DOT);
                let start = dot.map_or(ident.text_range().start(), |d| d.text_range().start());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ModuleNameTerminalDigits,
                    rowan::TextRange::new(start, ident.text_range().end()),
                    [SmolStr::new(ident.text())],
                ));
            }
        }
    }

    let Some(body) = module_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::MODULE_BODY)
    else {
        return;
    };
    // The packages are known only once the module's sources are attributed
    // to it, so a module with none attributed reports neither rule below,
    // unless its descriptor sits in its directory on a module source path,
    // which holds every source of the module. The packages are the
    // module's, patched roots included; the exports are this descriptor's
    // own (REQ-2856).
    let on_source_path = matches!(
        placement(db, file),
        Some(vlie_salsa::ModulePlacement::SourcePath { .. })
    );
    let Some((node, descriptor)) = graph.owning_descriptor(db, file).filter(|(m, _)| {
        m.name == module_name(module_decl) && (on_source_path || !m.packages.is_empty())
    }) else {
        return;
    };
    let directives: Vec<SyntaxNode> = body
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
        .collect();

    // J25035 for an `exports`, J25018 for an `opens`, of a package no
    // compilation unit of the module declares.
    for directive in &directives {
        let (kw, operands) = directive_operands(directive);
        let kind = match kw.as_deref() {
            Some("exports") => DiagnosticKind::EmptyOrMissingExportedPackage,
            Some("opens") => DiagnosticKind::EmptyOrMissingOpenedPackage,
            _ => continue,
        };
        if let Some(package) = operands.first()
            && !node.packages.contains(package)
            && (kind == DiagnosticKind::EmptyOrMissingExportedPackage
                || warning_runs(db, file, kind))
            && let Some(at) = first_operand_range(directive)
        {
            out.push(Diagnostic::with_args(kind, at, [package.clone()]));
        }
    }

    if warning_runs(db, file, DiagnosticKind::ProvidedServiceNotExportedOrUsed) {
        let used: Vec<SmolStr> = directives
            .iter()
            .filter_map(|d| match directive_operands(d) {
                (Some(kw), operands) if kw == "uses" => operands.first().cloned(),
                _ => None,
            })
            .collect();
        for directive in &directives {
            let (kw, operands) = directive_operands(directive);
            if kw.as_deref() != Some("provides") {
                continue;
            }
            let Some(service) = operands.first() else {
                continue;
            };
            // The service's package is the longest package of this module
            // its qualified name starts with; a service of another module,
            // or one named through an import, is no concern here.
            let Some(package) = node
                .packages
                .iter()
                .filter(|p| {
                    service
                        .strip_prefix(p.as_str())
                        .is_some_and(|rest| rest.starts_with('.'))
                })
                .max_by_key(|p| p.len())
            else {
                continue;
            };
            let simple = service.rsplit('.').next().unwrap_or(service);
            let exported = descriptor.exports.iter().any(|e| &e.package == package);
            let used = used
                .iter()
                .any(|u| u == service || u.rsplit('.').next() == Some(simple));
            if !exported && !used {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ProvidedServiceNotExportedOrUsed,
                    directive.text_range(),
                    [service.clone()],
                ));
            }
        }
    }
}

/// The range of a directive's first operand, from its first name segment to
/// the last one before a `to` or `with`.
fn first_operand_range(directive: &SyntaxNode) -> Option<rowan::TextRange> {
    let mut range: Option<rowan::TextRange> = None;
    let mut seen_keyword = false;
    for child in directive.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT => {
                if seen_keyword && range.is_some() {
                    break;
                }
                seen_keyword = true;
            }
            rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME_REF => {
                let ident = n
                    .children_with_tokens()
                    .filter_map(|c| c.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)?;
                range = Some(match range {
                    Some(r) => r.cover(ident.text_range()),
                    None => ident.text_range(),
                });
            }
            _ => {}
        }
    }
    range
}

/// J25014 — a source file with type declarations but no `package`, in a
/// module's directory on a module source path.
///
/// JLS §7.4.2 forbids the unnamed package only *in a named module*, and
/// javac enforces it only in its multi-module mode: compiled in its
/// single-module mode beside the module's `module-info.java`, a file with no
/// package declaration compiles, as javac 25 confirms. A file in the unnamed
/// module, such as byte-buddy's own `.mvn/wrapper/
/// MavenWrapperDownloader.java`, may omit it too.
fn emit_unnamed_package(
    db: &dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    out: &mut Vec<Diagnostic>,
) {
    if !matches!(
        placement(db, file),
        Some(vlie_salsa::ModulePlacement::SourcePath { .. })
    ) {
        return;
    }
    let has_package = root
        .children()
        .any(|c| c.kind() == SyntaxKind::PACKAGE_DECL);
    if has_package {
        return;
    }
    // Only flag files that actually declare a top-level type.
    let first_type = root.children().find(|c| {
        matches!(
            c.kind(),
            SyntaxKind::CLASS_DECL
                | SyntaxKind::INTERFACE_DECL
                | SyntaxKind::ENUM_DECL
                | SyntaxKind::RECORD_DECL
                | SyntaxKind::ANNOTATION_DECL
        )
    });
    if let Some(ty) = first_type {
        out.push(Diagnostic::new(
            DiagnosticKind::UnnamedPackageInNamedModule,
            ty.text_range(),
        ));
    }
}

/// Each named module of the workspace, with the build module and compilation
/// whose files hold its `module-info.java`, `None` when none owns it.
pub(crate) fn descriptor_modules(
    db: &dyn Db,
) -> Vec<(Option<SmolStr>, Option<vlie_salsa::CompilationId>, SmolStr)> {
    let graph = module_graph(db);
    let assignments = db.module_assignments();
    let compilations = db.file_compilations();
    graph
        .modules
        .iter()
        .flat_map(|m| {
            m.descriptors.iter().map(|d| {
                (
                    assignments.and_then(|a| a.module_of(db, d.file)),
                    compilations.and_then(|fc| fc.compilation_of(db, d.file)),
                    m.name.clone(),
                )
            })
        })
        .collect()
}

/// J25011 / J25012 — `import module M;` (JEP 511) existence and readability.
///
/// Gated to Java 25+. `ImportModuleNotFound` fires when `M` is neither a named
/// module in the graph nor a known platform module. `ImportModuleDoesNotRead`
/// fires when `M` exists but the importing file's own **named** module does not
/// read it (directly or transitively); the unnamed module reads every module, so
/// it is never flagged.
fn emit_module_import_diagnostics(
    db: &dyn Db,
    file: SourceFile,
    modules: &membership::FileModules<'_>,
    out: &mut Vec<Diagnostic>,
) {
    let versions = db
        .language_versions()
        .map(|lv| lv.resolve(db, file.file_id(db)))
        .unwrap_or_default();
    if versions.java < vlie_common::JavaVersion::V25 {
        return;
    }

    let graph = modules.graph;
    let tree = vlie_def::queries::item_tree(db, file);
    // The file reads what its own descriptor or `--patch-module` target
    // requires (REQ-2856) and what its `--add-reads` adds.
    let own_module = match &modules.membership {
        membership::Membership::Named(own) => Some(own),
        _ => None,
    };
    // A file of the unnamed module reads the modules javac resolves for it
    // (`TypeEnter.doModuleImport` asks `readModules`); `None` where the file
    // isn't known to be in the unnamed module or the JDK's modules are
    // unread, both missing facts.
    let unnamed_reads = (matches!(modules.membership, membership::Membership::Unnamed)
        && !graph.jdk_modules.is_empty())
    .then(|| {
        let observable: FxHashSet<SmolStr> = graph
            .jdk_modules
            .iter()
            .map(|m| m.name.clone())
            .chain(modules.path.in_order().map(|m| m.name.clone()))
            .collect();
        (modules.unnamed_resolved(), observable)
    });

    // Read from the parse only when an import reports.
    let spans = vlie_def::LazyImportSpans::new(db, file);
    for (position, import) in tree.imports.iter().enumerate() {
        let vlie_def::ImportItem::Module { name } = import else {
            continue;
        };
        let span = || spans.get(position).span;
        let mod_name = SmolStr::new(
            name.iter()
                .map(|n| n.as_str())
                .collect::<Vec<_>>()
                .join("."),
        );
        if mod_name.is_empty() {
            continue;
        }
        if !module_exists(db, graph, file, &mod_name) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ImportModuleNotFound,
                span(),
                [mod_name],
            ));
            continue;
        }
        // The module exists; check that the importing module reads it. The
        // unnamed module reads the modules javac resolves from its root set
        // and the module options: a JDK module or a module-path module
        // outside that set is J25045. A module only the class path holds is
        // no module to javac there, and is left alone.
        if let Some((resolved, observable)) = &unnamed_reads {
            if observable.contains(&mod_name) && !resolved.contains(&mod_name) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ImportModuleDoesNotReadUnnamed,
                    span(),
                    [mod_name],
                ));
            }
            continue;
        }
        if let Some(own) = own_module
            && !modules.reads(own, &mod_name)
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ImportModuleDoesNotRead,
                span(),
                [mod_name],
            ));
        }
    }
}

/// J25016 — a source file declares a package that a module its own module
/// reads also exports to it (JLS 7.4.3): two modules may hold one package
/// as long as no module reads both through it, so a package two modules
/// keep to themselves is no error. A file of a named module reads what its
/// descriptor's `requires` reach, and a file patched into a module what
/// that module requires; a file of the unnamed module reads the JDK modules
/// javac resolves for it (ADR-0535).
fn emit_package_in_other_module(
    root: &SyntaxNode,
    modules: &membership::FileModules<'_>,
    out: &mut Vec<Diagnostic>,
) {
    // JPMS modules were introduced in Java 9 (JLS §7.4.3); pre-9 targets have
    // no module system and cannot conflict with a JDK module's exports.
    if !modules.has_module_system() {
        return;
    }
    let graph = modules.graph;
    let Some(pkg) = file_package(root) else {
        return;
    };
    let exports_to = |exports: &[PackageDir], reader: Option<&str>| {
        exports.iter().any(|e| {
            e.package == pkg
                && (e.targets.is_empty()
                    || reader.is_some_and(|r| e.targets.iter().any(|t| t == r)))
        })
    };
    // Another module that `own`, reading through its `requires` and the
    // file's `--add-reads`, reads and that exports the package to it.
    let read_exporter = |own: &membership::NamedOwner| {
        let reads = |name: &str| {
            name != own.name && graph.requires_of(name).is_some() && modules.reads(own, name)
        };
        graph
            .modules
            .iter()
            .filter(|m| exports_to(&m.exports, Some(&own.name)) && reads(&m.name))
            .map(|m| m.name.clone())
            .chain(
                graph
                    .jdk_modules
                    .iter()
                    .filter(|m| exports_to(&m.exports, Some(&own.name)) && reads(&m.name))
                    .map(|m| m.name.clone()),
            )
            .next()
    };
    let other: Option<SmolStr> = match &modules.membership {
        // A file of a named module, its own or the one `--patch-module`
        // compiles it into, reads what that module requires.
        membership::Membership::Named(own) => read_exporter(own),
        membership::Membership::Unnamed => {
            let resolved = modules.unnamed_resolved();
            graph
                .jdk_modules
                .iter()
                .filter(|m| resolved.contains(&m.name))
                .find(|m| exports_to(&m.exports, None))
                .map(|m| m.name.clone())
        }
        // What a file of an unknown module reads isn't known (REQ-9784).
        membership::Membership::Unknown => None,
    };
    let Some(other) = other else {
        return;
    };
    let Some(pkg_decl) = root
        .children()
        .find(|c| c.kind() == SyntaxKind::PACKAGE_DECL)
    else {
        return;
    };
    out.push(Diagnostic::with_args(
        DiagnosticKind::PackageInOtherModule,
        pkg_decl.text_range(),
        [pkg, other],
    ));
}

fn emit_module_info_diagnostics<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    module_decl: &SyntaxNode,
    graph: &ModuleGraph,
    inaccessible: &visibility::ReportedVisibility<'db>,
    out: &mut Vec<Diagnostic>,
) {
    let this_name = module_name(module_decl);
    // The whole qualified name, which holds the last `.` javac reports a
    // mismatch at.
    let mut components = module_decl
        .children()
        .take_while(|c| c.kind() != SyntaxKind::MODULE_BODY)
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .map(|n| n.text_range());
    let name_range = components
        .next()
        .map(|first| components.fold(first, |range, next| range.cover(next)))
        .unwrap_or_else(|| module_decl.text_range());
    let keyword_range = module_keyword_range(module_decl);

    // A descriptor in a module's directory on a module source path declares
    // the module that directory names (J25006), from the directory itself
    // (J25037), and once in the module source path (J25036).
    if let Some(vlie_salsa::ModulePlacement::SourcePath { name, root }) = placement(db, file) {
        if module_root_dir(file.path(db)) != root {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ModuleInfoNotAtModuleRoot,
                keyword_range,
                [name],
            ));
        } else if this_name != name {
            out.push(Diagnostic::with_args(
                DiagnosticKind::ModuleNameMismatch,
                name_range,
                [this_name.clone(), name],
            ));
        }
        if declared_earlier_on_source_path(db, graph, &this_name, file) {
            out.push(Diagnostic::with_args(
                DiagnosticKind::DuplicateModuleOnSourcePath,
                keyword_range,
                [this_name.clone()],
            ));
        }
    } else if second_module_of_compilation(db, graph, file) {
        // J25038 — without a module source path javac compiles one module,
        // so a second descriptor in one compilation is too many.
        out.push(Diagnostic::new(
            DiagnosticKind::TooManyModules,
            keyword_range,
        ));
    }

    let Some(body) = module_decl
        .children()
        .find(|c| c.kind() == SyntaxKind::MODULE_BODY)
    else {
        return;
    };

    // J25001 ModuleNotFound + collect required module names for later rules.
    let mut required: Vec<SmolStr> = Vec::new();
    for directive in body
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
    {
        let (kw, operands) = directive_operands(&directive);
        if kw.as_deref() == Some("requires")
            && let Some(name) = operands.first()
        {
            required.push(name.clone());
            if !module_exists(db, graph, file, name) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ModuleNotFound,
                    directive.text_range(),
                    [name.clone()],
                ));
            }
        }
    }

    // J25002 CyclicRequires — a `requires` of this descriptor names a module
    // whose own `requires` lead back to this one, reported at that name.
    // Past the first edge the walk reads each module's merged node, as
    // readability does (REQ-2856).
    for directive in body
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
    {
        let (kw, operands) = directive_operands(&directive);
        if kw.as_deref() == Some("requires")
            && let Some(target) = operands.first()
            && reaches(graph, target, &this_name)
            && let Some(at) = first_operand_range(&directive)
        {
            out.push(Diagnostic::with_args(
                DiagnosticKind::CyclicRequires,
                at,
                [target.clone()],
            ));
        }
    }

    // J25007 PackageClashFromRequires — a package exported to this module by
    // two distinct required modules, reported at the declaration's `module`.
    let mut pkg_source: FxHashMap<SmolStr, SmolStr> = FxHashMap::default();
    for req in &required {
        let Some(reqmod) = graph.by_name(req) else {
            continue;
        };
        for exp in &reqmod.exports {
            // Unqualified export, or one targeting this module.
            let visible = exp.targets.is_empty() || exp.targets.contains(&this_name);
            if !visible {
                continue;
            }
            if let Some(other) = pkg_source.get(&exp.package) {
                if other != req {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::PackageClashFromRequires,
                        keyword_range,
                        [exp.package.clone(), other.clone(), req.clone()],
                    ));
                }
            } else {
                pkg_source.insert(exp.package.clone(), req.clone());
            }
        }
    }

    // J25034 — a qualified `exports` or `opens` names a target module that
    // neither the compilation nor the module path holds.
    if warning_runs(db, file, DiagnosticKind::QualifiedTargetModuleNotFound) {
        for directive in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
        {
            let (kw, _) = directive_operands(&directive);
            if !matches!(kw.as_deref(), Some("exports" | "opens")) {
                continue;
            }
            for (target, at) in qualified_targets(&directive) {
                if !module_exists(db, graph, file, &target) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::QualifiedTargetModuleNotFound,
                        at,
                        [target],
                    ));
                }
            }
        }
    }

    // J25042, J25043 — a `requires` names an automatic module; J25040,
    // J25041 — it names a deprecated source module.
    for directive in body
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
    {
        let (kw, operands) = directive_operands(&directive);
        if kw.as_deref() != Some("requires") {
            continue;
        }
        let Some(target) = operands.first() else {
            continue;
        };
        let Some(at) = first_operand_range(&directive) else {
            continue;
        };
        let automatic_kind = if directive_has_modifier(&directive, "transitive") {
            DiagnosticKind::RequiresTransitiveAutomaticModule
        } else {
            DiagnosticKind::RequiresAutomaticModule
        };
        if warning_runs(db, file, automatic_kind)
            && !graph.contains(target)
            && !PLATFORM_MODULES.contains(&target.as_str())
            && archive_module_named(db, file.file_id(db), target)
                .is_some_and(|module| module.descriptor.is_none())
        {
            out.push(Diagnostic::with_args(automatic_kind, at, [target.clone()]));
        }
        // A source module's own declaration, else the `module-info` class of
        // a JDK module or of an explicit module on the class path, whose
        // annotations javac's `ClassReader` reads.
        let deprecation = match graph.by_name(target) {
            Some(module) => module.deprecation,
            None => graph
                .jdk_module(target)
                .and_then(|m| m.deprecation)
                .or_else(|| classpath_module_deprecation(db, file.file_id(db), target)),
        };
        for (kind, rule) in [
            (
                DiagnosticKind::RequiresDeprecatedModule,
                Deprecation::Deprecated,
            ),
            (
                DiagnosticKind::RequiresModuleDeprecatedForRemoval,
                Deprecation::ForRemoval,
            ),
        ] {
            if warning_runs(db, file, kind) && deprecation == Some(rule) {
                out.push(Diagnostic::with_args(kind, at, [target.clone()]));
            }
        }
    }

    // J06001, J06007 — a service or implementation name that names no type.
    emit_unresolved_service_types(db, file, &body, out);

    // J25010 InvalidServiceImplementation.
    emit_invalid_service(db, file, &body, graph, inaccessible, out);
}

/// `J06001` and `J06007` for each type a `uses` or `provides ... with`
/// directive names that resolves to no type, as javac attributes those names
/// (JLS 7.7.3, 7.7.4, 6.5.5): a simple name, a member type of a type that
/// exists, and a type of a package that exists are `J06007`, at the name
/// javac reports `cant.resolve` or `cant.resolve.location` for, and a
/// qualifier that is neither a type nor an existing package is `J06001`, at
/// the qualifier javac reports `doesnt.exist` for.
fn emit_unresolved_service_types(
    db: &dyn Db,
    file: SourceFile,
    body: &SyntaxNode,
    out: &mut Vec<Diagnostic>,
) {
    let fim = vlie_resolve::import_map::file_import_map(db, file);
    let resolves = |segments: &[(SmolStr, rowan::TextRange)]| {
        let names: Vec<&str> = segments.iter().map(|(name, _)| name.as_str()).collect();
        vlie_resolve::resolve_type_ref_to_id(db, &fim, &named_ref(&names.join("."))).is_some()
    };
    for directive in body
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
    {
        let (kw, operands) = directive_operand_segments(&directive);
        if !matches!(kw.as_deref(), Some("uses" | "provides")) {
            continue;
        }
        for segments in operands {
            let Some((last, qualifier)) = segments.split_last() else {
                continue;
            };
            if resolves(&segments) {
                continue;
            }
            let qualifier_is_type = (1..=qualifier.len()).any(|end| resolves(&qualifier[..end]));
            let package: Vec<&str> = qualifier.iter().map(|(name, _)| name.as_str()).collect();
            let package = package.join(".");
            // javac reports a qualified name at the `.` before its last
            // segment, the position of its field-access tree.
            let dot = directive
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| t.kind() == SyntaxKind::DOT && t.text_range().end() <= last.1.start())
                .last()
                .filter(|_| !qualifier.is_empty())
                .map(|t| t.text_range().start());
            // javac names a missing package only when no type of it has been
            // read, and never a package whose simple name is `java`
            // (`Resolve.SymbolNotFoundError.getDiagnostic`); attributing a
            // directive reads no subpackage first, so a package exists when
            // it declares a type itself.
            let package_exists = qualifier.last().is_some_and(|(simple, _)| simple == "java")
                || vlie_def::package_declares_types(db, &package);
            let diagnostic = if qualifier.is_empty() || qualifier_is_type || package_exists {
                Diagnostic::with_args(DiagnosticKind::UnresolvedTypeRef, last.1, [last.0.clone()])
            } else {
                let range = qualifier
                    .iter()
                    .map(|(_, range)| *range)
                    .reduce(|a, b| a.cover(b))
                    .unwrap_or(last.1);
                Diagnostic::with_args(
                    DiagnosticKind::UnresolvedQualifierSegment,
                    range,
                    [SmolStr::new(package)],
                )
            };
            out.push(match dot {
                Some(dot) => diagnostic.with_reported_at(dot),
                None => diagnostic,
            });
        }
    }
}

/// Whether module `from` is `name` or reaches it through `requires`, each
/// module read as its merged node.
fn reaches(graph: &ModuleGraph, from: &str, name: &str) -> bool {
    let mut stack: Vec<&str> = vec![from];
    let mut seen: FxHashSet<&str> = FxHashSet::default();
    while let Some(current) = stack.pop() {
        if current == name {
            return true;
        }
        if !seen.insert(current) {
            continue;
        }
        if let Some(node) = graph.by_name(current) {
            stack.extend(node.requires.iter().map(|r| r.name.as_str()));
        }
    }
    false
}

/// Whether module `name` is observable from the compilation of `file`: a
/// module of the JDK or of that compilation's class path archives, or a workspace module its
/// build module declares or depends on, directly or through another, as
/// javac finds only the modules it compiles and those on its module path,
/// where a build puts its dependencies' modules and never its dependents'
/// (REQ-6964). mockito-core's `exports .. to org.mockito.junit.jupiter`
/// names a module of a build module that depends on mockito-core. A build
/// module whose edges the model doesn't state sees every workspace module.
fn module_exists(db: &dyn Db, graph: &ModuleGraph, file: SourceFile, name: &str) -> bool {
    if graph.jdk_module(name).is_some()
        || PLATFORM_MODULES.contains(&name)
        || compilation_module_names(db, file).contains(name)
    {
        return true;
    }
    let node = graph.by_name(name);
    let Some(assignments) = db.module_assignments() else {
        return node.is_some();
    };
    let declared = assignments.declared_modules(db);
    let target_by_graph = match node {
        Some(node) => match assignments.module_of(db, node.file) {
            Some(target) => Some(target),
            None => return true,
        },
        None => None,
    };
    if target_by_graph.is_none() && !declared.values().any(|m| m.as_str() == name) {
        return false;
    }
    let Some(own) = assignments.module_of(db, file.file_id(db)) else {
        return true;
    };
    let edges = assignments.dependencies(db);
    if !edges.contains_key(&own) {
        return true;
    }
    let mut seen = vec![own.clone()];
    let mut next = vec![own];
    while let Some(module) = next.pop() {
        if target_by_graph.as_ref() == Some(&module)
            || declared.get(&module).is_some_and(|m| m.as_str() == name)
        {
            return true;
        }
        for dependency in edges.get(&module).into_iter().flatten() {
            if !seen.contains(dependency) {
                seen.push(dependency.clone());
                next.push(dependency.clone());
            }
        }
    }
    false
}

/// The target modules of an `exports ... to` or `opens ... to`, each with
/// its range.
fn qualified_targets(directive: &SyntaxNode) -> Vec<(SmolStr, rowan::TextRange)> {
    let mut targets: Vec<(Vec<SmolStr>, rowan::TextRange)> = Vec::new();
    let mut listing = false;
    let mut open = false;
    for child in directive.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT && t.text() == "to" => {
                listing = true;
            }
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COMMA => open = false,
            rowan::NodeOrToken::Node(n) if listing && n.kind() == SyntaxKind::NAME_REF => {
                let Some(ident) = nameref_ident(&n) else {
                    continue;
                };
                match targets.last_mut() {
                    Some((segments, range)) if open => {
                        segments.push(ident);
                        *range = range.cover(n.text_range());
                    }
                    _ => {
                        targets.push((vec![ident], n.text_range()));
                        open = true;
                    }
                }
            }
            _ => {}
        }
    }
    targets
        .into_iter()
        .map(|(segments, range)| (SmolStr::new(segments.join(".")), range))
        .collect()
}

/// The range of a module declaration's `module` keyword, where javac
/// reports what it finds wrong with the declaration as a whole.
fn module_keyword_range(module_decl: &SyntaxNode) -> rowan::TextRange {
    module_decl
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT && t.text() == "module")
        .map_or_else(|| module_decl.text_range(), |t| t.text_range())
}

/// Whether `file`, which no placement and no module owns, compiles with a
/// `--module-source-path`, so javac's multi-module mode finds it in no
/// module's directory (ADR-0547).
fn outside_module_source_path(db: &dyn Db, file: SourceFile, graph: &ModuleGraph) -> bool {
    placement(db, file).is_none()
        && graph.owner(db, file).is_none()
        && vlie_salsa::javac_options_of(db, file.file_id(db))
            .module_source_path
            .is_some()
}

/// The named module `file` belongs to: the one `--patch-module` compiles it
/// into, its own or its compilation's, or the one whose descriptor owns it.
/// `None` for the unnamed module and for a file the graph can't place.
pub(crate) fn file_module(db: &dyn Db, file: SourceFile) -> Option<SmolStr> {
    let graph = module_graph(db);
    membership::patched_module(db, file.file_id(db), &graph)
        .or_else(|| graph.owning_module(db, file).map(|m| m.name.clone()))
}

/// Whether `file` is compiled into a named module in javac's single-module
/// mode with a source path given, and lies on no entry of it (ADR-0570). The
/// module is named when the compilation compiles a descriptor no placement
/// moves, or, with none, when the source path holds one at an entry's root,
/// as `ModuleFinder.findSingleModule` reads it. A file the build patches
/// into a module lies in the patch location, which javac accepts.
fn file_not_on_source_path(db: &dyn Db, file: SourceFile, graph: &ModuleGraph) -> bool {
    let own = file.file_id(db);
    if placement(db, file).is_some()
        || db
            .source_paths()
            .and_then(|p| p.entries_of(db, own))
            .is_none()
        || vlie_resolve::source_path::on_source_path(db, own, file.path(db))
    {
        return false;
    }
    let compiles_descriptor = graph
        .modules
        .iter()
        .flat_map(|m| m.descriptors.iter())
        .any(|d| {
            crate::same_compilation(db, own, d.file)
                && db
                    .lookup_file(d.file)
                    .is_some_and(|descriptor| placement(db, descriptor).is_none())
        });
    compiles_descriptor || vlie_resolve::source_path::module_on_source_path(db, own)
}

/// Where the project model places `file` in the module system.
fn placement(db: &dyn Db, file: SourceFile) -> Option<vlie_salsa::ModulePlacement> {
    db.module_placements()?.placement_of(db, file.file_id(db))
}

/// Whether a descriptor `file` on a module source path declares module
/// `name` that another directory of the module source path, one javac reads
/// first, declares too.
fn declared_earlier_on_source_path(
    db: &dyn Db,
    graph: &ModuleGraph,
    name: &str,
    file: SourceFile,
) -> bool {
    let Some(node) = graph.by_name(name) else {
        return false;
    };
    node.descriptors
        .iter()
        .filter(|d| d.file != file.file_id(db))
        .filter_map(|d| db.lookup_file(d.file))
        .any(|other| {
            matches!(
                placement(db, other),
                Some(vlie_salsa::ModulePlacement::SourcePath { .. })
            ) && other.path(db) < file.path(db)
        })
}

/// Whether a descriptor `file` placed on no module source path shares its
/// compilation with another descriptor javac reads first, which makes the
/// compilation hold two modules where it can hold one.
fn second_module_of_compilation(db: &dyn Db, graph: &ModuleGraph, file: SourceFile) -> bool {
    let Some(compilations) = db.file_compilations() else {
        return false;
    };
    let Some(own) = compilations.compilation_of(db, file.file_id(db)) else {
        return false;
    };
    graph
        .modules
        .iter()
        .flat_map(|m| m.descriptors.iter())
        .filter(|d| d.file != file.file_id(db))
        .filter(|d| compilations.compilation_of(db, d.file).as_ref() == Some(&own))
        .filter_map(|d| db.lookup_file(d.file))
        .any(|other| placement(db, other).is_none() && other.path(db) < file.path(db))
}

/// The service rules of JLS 7.7.3 and 7.7.4: a `uses` service is no enum
/// (J25028), and each `provides S with Impl` names a type of this module
/// (J25029) that, unless it declares a public static `provider()` method, is
/// a concrete subtype of `S` (J25010) and a public top-level or static
/// member class (J25032, J04008) with a public no-argument constructor
/// (J25030, J25031). An unresolved service or implementation is skipped,
/// and so is one the module can't see: javac reports the inaccessible
/// package where the name stands and checks no rule over the erroneous type.
fn emit_invalid_service<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    body: &SyntaxNode,
    graph: &ModuleGraph,
    inaccessible: &visibility::ReportedVisibility<'db>,
    out: &mut Vec<Diagnostic>,
) {
    use vlie_infer::SubtypeChecker;
    let fim = vlie_resolve::import_map::file_import_map(db, file);
    let mut checker =
        SubtypeChecker::new(db, vlie_def::ClassViewKey::of_file(db, file.file_id(db)));

    let own_module = graph.owning_module_index(db, file);
    for directive in body
        .children()
        .filter(|c| c.kind() == SyntaxKind::MODULE_DIRECTIVE)
    {
        let (kw, operands) = directive_operands(&directive);
        if kw.as_deref() == Some("uses") {
            // J25028 — a service is an interface or a class, never an enum.
            if let Some(service) = operands.first()
                && let Some(tid) =
                    vlie_resolve::resolve_type_ref_to_id(db, &fim, &named_ref(service))
                && !inaccessible.types.contains(&tid)
                && vlie_def::type_decl_from(db, file.file_id(db), tid).kind(db) == DeclKind::Enum
            {
                let at = first_operand_range(&directive).unwrap_or_else(|| directive.text_range());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ServiceIsEnum,
                    at,
                    [service.clone()],
                ));
            }
            continue;
        }
        if kw.as_deref() != Some("provides") {
            continue;
        }
        let Some((service, impls)) = split_with(&directive) else {
            continue;
        };
        let Some(svc_tid) = vlie_resolve::resolve_type_ref_to_id(db, &fim, &named_ref(&service))
        else {
            continue; // unresolved service → skip (conservative)
        };
        if inaccessible.types.contains(&svc_tid) {
            continue;
        }
        let impl_ranges = provided_implementation_ranges(&directive);
        for (index, impl_name) in impls.iter().enumerate() {
            let Some(impl_tid) =
                vlie_resolve::resolve_type_ref_to_id(db, &fim, &named_ref(impl_name))
            else {
                continue; // unresolved impl → skip
            };
            if inaccessible.types.contains(&impl_tid) {
                continue;
            }
            let at = impl_ranges
                .get(index)
                .copied()
                .unwrap_or_else(|| directive.text_range());
            // J25029 — a provider is a type of the module that provides it.
            // A source file in no module is a layout the compilation rejects
            // on its own, so only a class file or another named module's
            // file is reported.
            let in_module = match impl_tid.origin(db) {
                DeclOrigin::Source(impl_file) => db
                    .lookup_file(impl_file)
                    .and_then(|sf| graph.owning_module_index(db, sf))
                    .is_none_or(|owner| Some(owner) == own_module),
                _ => false,
            };
            if !in_module {
                let keyword = directive
                    .children_with_tokens()
                    .filter_map(|e| e.into_token())
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                    .map_or_else(|| directive.text_range(), |t| t.text_range());
                out.push(Diagnostic::with_args(
                    DiagnosticKind::ServiceImplementationNotInModule,
                    keyword,
                    [impl_name.clone()],
                ));
            }
            let class = source_class_item(db, impl_tid);
            // A provider with a public static `provider()` method is created
            // through it, which waives the constructor and subtype rules for
            // the class, and asks instead that the method return a subtype of
            // the service (J25039).
            let provider_method = class.as_ref().and_then(|c| {
                c.members.iter().find_map(|m| match m {
                    vlie_def::MemberItem::Method(f)
                        if f.name.as_str() == "provider"
                            && f.params.is_empty()
                            && f.modifiers.contains(vlie_def::Modifiers::STATIC)
                            && f.visibility == vlie_def::Visibility::Public =>
                    {
                        Some(f)
                    }
                    _ => None,
                })
            });
            if let Some(method) = provider_method {
                let returned = method.return_type.as_ref().and_then(|ret| {
                    let DeclOrigin::Source(impl_file) = impl_tid.origin(db) else {
                        return None;
                    };
                    let impl_sf = db.lookup_file(impl_file)?;
                    let impl_fim = vlie_resolve::import_map::file_import_map(db, impl_sf);
                    vlie_resolve::resolve_type_ref_to_id(db, &impl_fim, ret)
                });
                if let Some(returned) = returned
                    && returned != svc_tid
                    && !is_subtype_id(db, &mut checker, returned, svc_tid)
                {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::ProviderMethodReturnNotService,
                        at,
                        [impl_name.clone(), service.clone()],
                    ));
                }
                continue;
            }
            let decl = vlie_def::type_decl_from(db, file.file_id(db), impl_tid);
            let is_abstract_kind = matches!(
                decl.kind(db),
                DeclKind::Interface | DeclKind::FunInterface | DeclKind::AnnotationDecl
            ) || decl.modifiers(db).contains(vlie_def::Modifiers::ABSTRACT);
            let is_subtype =
                impl_tid == svc_tid || is_subtype_id(db, &mut checker, impl_tid, svc_tid);
            if is_abstract_kind || !is_subtype {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::InvalidServiceImplementation,
                    at,
                    [impl_name.clone(), service.clone()],
                ));
            }
            let Some(class) = class else {
                continue;
            };
            if is_abstract_kind || !in_module {
                continue;
            }
            // J25032, J04008, J25030, J25031 — the service loader creates a
            // provider through its public no-argument constructor, so the
            // provider is a public top-level or static member class that has
            // one, javac reporting the first rule broken.
            let fault = if decl.is_inner_class(db) {
                Some(DiagnosticKind::ServiceImplementationIsInner)
            } else if class.visibility != vlie_def::Visibility::Public {
                Some(DiagnosticKind::ServiceImplementationNotPublic)
            } else {
                let constructors: Vec<&vlie_def::ConstructorItem> = class
                    .members
                    .iter()
                    .filter_map(|m| match m {
                        vlie_def::MemberItem::Constructor(c) => Some(c),
                        _ => None,
                    })
                    .collect();
                match constructors.iter().find(|c| c.params.is_empty()) {
                    _ if constructors.is_empty() => None,
                    None => Some(DiagnosticKind::ServiceImplementationWithoutNoArgsConstructor),
                    Some(c) if c.visibility != vlie_def::Visibility::Public => {
                        Some(DiagnosticKind::ServiceImplementationConstructorNotPublic)
                    }
                    Some(_) => None,
                }
            };
            if let Some(kind) = fault {
                out.push(Diagnostic::with_args(kind, at, [impl_name.clone()]));
            }
        }
    }
}

/// The range of each implementation a `provides ... with` lists, in order.
fn provided_implementation_ranges(directive: &SyntaxNode) -> Vec<rowan::TextRange> {
    let mut ranges: Vec<rowan::TextRange> = Vec::new();
    let mut listing = false;
    let mut open = false;
    for child in directive.children_with_tokens() {
        match child {
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::IDENT && t.text() == "with" => {
                listing = true;
            }
            rowan::NodeOrToken::Token(t) if t.kind() == SyntaxKind::COMMA => open = false,
            rowan::NodeOrToken::Node(n) if listing && n.kind() == SyntaxKind::NAME_REF => {
                match ranges.last_mut() {
                    Some(last) if open => *last = last.cover(n.text_range()),
                    _ => {
                        ranges.push(n.text_range());
                        open = true;
                    }
                }
            }
            _ => {}
        }
    }
    ranges
}

/// The item-tree class of `tid` when a source file declares it.
fn source_class_item(db: &dyn Db, tid: vlie_salsa::TypeId<'_>) -> Option<vlie_def::ClassItem> {
    let DeclOrigin::Source(file) = tid.origin(db) else {
        return None;
    };
    let sf = db.lookup_file(file)?;
    let tree = vlie_def::queries::item_tree(db, sf);
    let loc = vlie_def::locate_class_path(tree, &tid.fqn(db).class_path)?;
    vlie_def::navigate_class_item(tree, &loc).cloned()
}

/// A bare `TypeRef::Named` for resolution.
fn named_ref(name: &str) -> vlie_def::TypeRef {
    // A directive names a type by its qualified name, `p.q.Impl`, so the
    // qualifier and the simple name go apart, as source lookup reads them.
    let mut segments: Vec<&str> = name.split('.').collect();
    let simple = segments.pop().unwrap_or(name);
    vlie_def::TypeRef::named(
        segments
            .into_iter()
            .map(vlie_def::Name::new)
            .collect::<Vec<_>>(),
        vlie_def::Name::new(simple),
    )
}

/// Whether `sub` is a subtype of `sup`, comparing bare nominal types by id.
fn is_subtype_id<'db>(
    db: &'db dyn Db,
    checker: &mut vlie_infer::SubtypeChecker<'db>,
    sub: vlie_salsa::TypeId<'db>,
    sup: vlie_salsa::TypeId<'db>,
) -> bool {
    let mk = |t: vlie_salsa::TypeId<'db>| {
        vlie_types::Type::new(
            db,
            vlie_types::TypeKind::Applied {
                base: t,
                args: Box::new([]),
                outer: None,
            },
            vlie_types::Nullability::NotNull,
        )
    };
    checker.is_subtype(mk(sub), mk(sup))
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::PathBuf;

    use super::module_path::{path_modules, unnamed_module_resolved};
    use super::*;

    fn node(name: &str, requires: &[(&str, bool)]) -> ModuleNode {
        ModuleNode {
            name: SmolStr::new(name),
            file: FileId::new(0),
            requires: requires
                .iter()
                .map(|(n, transitive)| RequiresDir {
                    name: SmolStr::new(n),
                    transitive: *transitive,
                })
                .collect(),
            exports: Vec::new(),
            provides: Vec::new(),
            descriptors: Vec::new(),
            packages: Vec::new(),
            deprecation: None,
        }
    }

    /// REQ-6964: a qualified export names a module of a build module that
    /// depends on the exporting one, which javac compiling the exporter
    /// doesn't see, so J25034 reports it; with no edges stated, it is seen.
    #[test]
    fn a_dependent_build_modules_module_is_not_observable() {
        let not_found = |edges: bool| {
            let mut db = vlie_salsa::TestDb::new();
            let (core, core_id) = db.add_file_at(
                "core/module-info.java",
                "module core {\n    exports p to ext;\n}\n",
                Language::Java,
            );
            db.add_file_at(
                "core/p/A.java",
                "package p;\npublic class A {}\n",
                Language::Java,
            );
            let (_, ext_id) = db.add_file_at(
                "ext/module-info.java",
                "module ext {\n    requires core;\n}\n",
                Language::Java,
            );
            db.seal_workspace();
            let dependencies = if edges {
                std::collections::BTreeMap::from([
                    (SmolStr::new(":core"), Vec::new()),
                    (SmolStr::new(":ext"), vec![SmolStr::new(":core")]),
                ])
            } else {
                std::collections::BTreeMap::new()
            };
            let assignments = vlie_salsa::ModuleAssignments::new(
                db.db(),
                std::collections::BTreeMap::from([
                    (core_id, SmolStr::new(":core")),
                    (ext_id, SmolStr::new(":ext")),
                ]),
                dependencies,
            );
            db.db_mut().set_module_assignments(assignments);
            module_diagnostics(db.db(), core)
                .iter()
                .filter(|d| d.kind == DiagnosticKind::QualifiedTargetModuleNotFound)
                .count()
        };
        assert_eq!(not_found(true), 1);
        assert_eq!(not_found(false), 0);
    }

    /// BUG-1019, REQ-6964: a sibling workspace module whose JPMS name comes
    /// from a Maven plugin (`declared_modules`) rather than a compiled
    /// `module-info.java` is observable along build dependency edges and
    /// invisible to unrelated sibling modules.
    #[test]
    fn a_plugin_declared_sibling_module_is_observable_only_along_build_edges() {
        use salsa::Setter;

        let mut db = vlie_salsa::TestDb::new();
        let (consumer, consumer_id) = db.add_file_at(
            "consumer/module-info.java",
            "module consumer {\n    requires io.netty.buffer;\n}\n",
            Language::Java,
        );
        let (unrelated, unrelated_id) = db.add_file_at(
            "unrelated/module-info.java",
            "module unrelated {\n    requires io.netty.buffer;\n}\n",
            Language::Java,
        );
        let (_, buffer_id) = db.add_file_at(
            "buffer/io/netty/buffer/Buf.java",
            "package io.netty.buffer;\npublic class Buf {}\n",
            Language::Java,
        );
        db.seal_workspace();

        let assignments = vlie_salsa::ModuleAssignments::new(
            db.db(),
            std::collections::BTreeMap::from([
                (consumer_id, SmolStr::new(":consumer")),
                (unrelated_id, SmolStr::new(":unrelated")),
                (buffer_id, SmolStr::new(":buffer")),
            ]),
            std::collections::BTreeMap::from([
                (SmolStr::new(":consumer"), vec![SmolStr::new(":buffer")]),
                (SmolStr::new(":unrelated"), Vec::new()),
                (SmolStr::new(":buffer"), Vec::new()),
            ]),
        );
        assignments
            .set_declared_modules(db.db_mut())
            .to(std::collections::BTreeMap::from([(
                SmolStr::new(":buffer"),
                SmolStr::new("io.netty.buffer"),
            )]));
        db.db_mut().set_module_assignments(assignments);

        let missing = |sf| {
            module_diagnostics(db.db(), sf)
                .iter()
                .filter(|d| d.kind == DiagnosticKind::ModuleNotFound)
                .count()
        };
        assert_eq!(missing(consumer), 0);
        assert_eq!(missing(unrelated), 1);
    }

    /// A file patched into `java.base` belongs to `java.base`, which reads
    /// no other module, so its `package java.lang;` is no J25016, which the
    /// same file in the unnamed module is.
    #[test]
    fn a_file_patched_into_a_module_belongs_to_it() {
        let Some(jdk) = vlie_gold::jdk_jar_entry() else {
            return;
        };
        let split_packages = |patched: bool| {
            let mut db = vlie_salsa::TestDb::new();
            let (sf, file_id) = db.add_file_at(
                "patch/java/lang/Object.java",
                "package java.lang;\nclass Object {}\n",
                Language::Java,
            );
            let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![jdk.clone()]);
            let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
            db.db_mut().set_classpath(classpath);
            db.seal_workspace();
            if patched {
                let placement = vlie_salsa::ModulePlacement::Patch {
                    name: SmolStr::new("java.base"),
                };
                let placements = vlie_salsa::ModulePlacements::new(
                    db.db(),
                    std::collections::BTreeMap::from([(file_id, placement)]),
                );
                vlie_salsa::Db::set_module_placements(db.db_mut(), placements);
            }
            module_diagnostics(db.db(), sf)
                .iter()
                .filter(|d| d.kind == DiagnosticKind::PackageInOtherModule)
                .count()
        };
        assert_eq!(split_packages(false), 1);
        assert_eq!(split_packages(true), 0);
    }

    /// REQ-7913: of two archives that are both module `auto`, a compilation
    /// reads the one its class view reads first, so `requires transitive
    /// auto` names the explicit module its classpath lists and gives no
    /// J25043, though the pool holds an automatic `auto` before it, as
    /// jetty's holds `jakarta.servlet` 5 beside the 6 its ee10 modules read.
    #[test]
    fn a_required_archive_module_is_the_one_the_compilation_reads() {
        if vlie_gold::jdk_jar_entry().is_none() {
            return;
        }
        let fixture = "// ===== file: modulepath/auto/pa/A.java =====\n\
                       package pa;\npublic class A {}\n\
                       // ===== file: modulepath/explicit/module-info.java =====\n\
                       module auto { exports pa; }\n\
                       // ===== file: modulepath/explicit/pa/A.java =====\n\
                       package pa;\npublic class A {}\n";
        let files = vlie_common::split_multi_file_fixture(fixture, Language::Java);
        let jars = vlie_gold::module_path::build_jars(&files).unwrap();
        let explicit = jars
            .iter()
            .find(|jar| jar.path.ends_with("explicit.jar"))
            .unwrap()
            .path
            .clone();
        let transitive_automatic = |archives: Option<Vec<PathBuf>>| {
            let mut db = vlie_salsa::TestDb::new();
            let (sf, file_id) = db.add_file_at(
                "m/module-info.java",
                "module m { requires transitive auto; }\n",
                Language::Java,
            );
            let pool: Arc<[vlie_salsa::JarEntry]> = Arc::from(jars.clone());
            let classpath = vlie_salsa::ClasspathInput::new(db.db(), pool);
            db.db_mut().set_classpath(classpath);
            db.seal_workspace();
            if let Some(archives) = archives {
                let id = vlie_salsa::CompilationId {
                    module: SmolStr::new(":m"),
                    name: SmolStr::new("main"),
                };
                let compilation = vlie_salsa::Compilation {
                    archives: Some(Arc::from(archives)),
                    depends_on: Vec::new(),
                    platform: None,
                    patches: Default::default(),
                    ..Default::default()
                };
                let compilations = vlie_salsa::FileCompilations::new(
                    db.db(),
                    std::collections::BTreeMap::from([(file_id, id.clone())]),
                    std::collections::BTreeMap::from([(id, compilation)]),
                );
                vlie_salsa::Db::set_file_compilations(db.db_mut(), compilations);
            }
            module_diagnostics(db.db(), sf)
                .iter()
                .filter(|d| d.kind == DiagnosticKind::RequiresTransitiveAutomaticModule)
                .count()
        };
        assert_eq!(
            transitive_automatic(None),
            1,
            "the pool's first is automatic"
        );
        assert_eq!(
            transitive_automatic(Some(vec![explicit])),
            0,
            "the compilation reads the explicit module first"
        );
    }

    /// REQ-9903: a `module-info.java` the build's compiler skips declares no
    /// module, so the files beside it stay in the unnamed module.
    #[test]
    fn a_descriptor_outside_the_default_build_declares_no_module() {
        let named = |built: bool| {
            let mut db = vlie_salsa::TestDb::new();
            let (_, file_id) = db.add_file_at(
                "src/module-info.java",
                "module m { exports p; }\n",
                Language::Java,
            );
            db.add_file_at(
                "src/p/A.java",
                "package p;\npublic class A {}\n",
                Language::Java,
            );
            db.seal_workspace();
            if !built {
                let inner = db.db_mut();
                let default_build = vlie_salsa::DefaultBuild::new(
                    inner,
                    std::collections::BTreeSet::from([file_id]),
                );
                inner.set_default_build(default_build);
            }
            module_graph(db.db()).has_named_module
        };
        assert!(named(true));
        assert!(!named(false));
    }

    /// Of two module-path archives that are both module `dup`, the unnamed
    /// module follows the `requires` of the one first on the module path,
    /// as javac's module finder takes the first module of each name, though
    /// the classpath pool lists the other first.
    #[test]
    fn the_first_module_path_module_of_a_name_decides_its_requires() {
        if vlie_gold::jdk_jar_entry().is_none() {
            return;
        }
        let fixture = "// ===== file: modulepath/adep/module-info.java =====\n\
                       module adep {}\n\
                       // ===== file: modulepath/bdep/module-info.java =====\n\
                       module bdep {}\n\
                       // ===== file: modulepath/dupa/module-info.java =====\n\
                       module dup { requires adep; }\n\
                       // ===== file: modulepath/dupb/module-info.java =====\n\
                       module dup { requires bdep; }\n";
        let files = vlie_common::split_multi_file_fixture(fixture, Language::Java);
        let jars = vlie_gold::module_path::build_jars(&files).unwrap();
        let jar = |name: &str| {
            jars.iter()
                .find(|jar| jar.path.ends_with(format!("{name}.jar")))
                .unwrap_or_else(|| panic!("the archive {name}.jar"))
                .path
                .clone()
        };
        let mut db = vlie_salsa::TestDb::new();
        db.add_file_at("src/A.java", "class A {}\n", Language::Java);
        let pool: Arc<[vlie_salsa::JarEntry]> = Arc::from(jars.clone());
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), pool);
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
        let module_path = [jar("adep"), jar("bdep"), jar("dupb"), jar("dupa")];
        let path = path_modules(db.db(), &module_path);
        let graph = ModuleGraph {
            modules: Arc::default(),
            has_named_module: false,
            jdk_modules: Arc::default(),
        };
        let options = vlie_salsa::JavacOptions {
            add_modules: vec![SmolStr::new("dup")],
            ..Default::default()
        };
        let resolved =
            unnamed_module_resolved(&graph, &options, &path, vlie_common::JavaVersion::LATEST);
        assert!(resolved.contains("bdep"), "resolved: {resolved:?}");
        assert!(!resolved.contains("adep"), "resolved: {resolved:?}");
    }

    /// `--add-reads a=b` reads as one more plain `requires b` of `a`, as
    /// javac appends it to `a`'s directives: `a` reads `b` and what `b`
    /// requires transitively, and an `--add-reads` of a module `a` reads
    /// gives `a` nothing.
    #[test]
    fn add_reads_reads_as_a_plain_requires_of_its_module() {
        let graph = ModuleGraph {
            modules: Arc::from([
                node("a", &[("m", false)]),
                node("b", &[("t", true), ("p", false)]),
                node("m", &[]),
                node("t", &[]),
                node("p", &[]),
                node("x", &[]),
            ]),
            has_named_module: true,
            jdk_modules: Arc::default(),
        };
        let options = vlie_salsa::JavacOptions {
            add_reads: vec![
                (SmolStr::new("a"), vec![SmolStr::new("b")]),
                (SmolStr::new("m"), vec![SmolStr::new("x")]),
            ],
            ..Default::default()
        };
        let direct = &graph.modules[0].requires;
        let reads = |to: &str| graph.reads_through("a", direct, to, Some(&options));
        assert!(!graph.reads_through("a", direct, "b", None));
        assert!(reads("b"));
        assert!(reads("t"), "b requires t transitively");
        assert!(!reads("p"), "b's plain requires gives a nothing");
        assert!(!reads("x"), "m's --add-reads gives a nothing");
    }

    /// `--add-reads a=ALL-UNNAMED` lets `a` read every resolved module, as javac 25
    /// accepts `a` using an exported type of a module it doesn't require;
    /// another module's `--add-reads` of it gives `a` nothing.
    #[test]
    fn add_reads_of_all_unnamed_reads_only_resolved_modules() {
        let graph = ModuleGraph {
            modules: Arc::from([node("a", &[]), node("b", &[]), node("c", &[])]),
            has_named_module: true,
            jdk_modules: Arc::from([JdkModule {
                name: "java.sql".into(),
                requires: Vec::new(),
                exports: Vec::new(),
                packages: vec!["java.sql".into()],
                deprecation: None,
                not_resolved_by_default: false,
            }]),
        };
        let direct = &graph.modules[0].requires;
        let mut all_unnamed = vlie_salsa::JavacOptions {
            add_reads: vec![(SmolStr::new("a"), vec![SmolStr::new("ALL-UNNAMED")])],
            ..Default::default()
        };
        assert!(graph.reads_through("a", direct, "b", Some(&all_unnamed)));
        assert!(graph.reads_through("a", direct, "c", Some(&all_unnamed)));
        assert!(!graph.reads_through("a", direct, "java.sql", Some(&all_unnamed)));
        all_unnamed.add_modules.push("java.sql".into());
        assert!(graph.reads_through("a", direct, "java.sql", Some(&all_unnamed)));
        let other = vlie_salsa::JavacOptions {
            add_reads: vec![(SmolStr::new("c"), vec![SmolStr::new("ALL-UNNAMED")])],
            ..Default::default()
        };
        assert!(!graph.reads_through("a", direct, "b", Some(&other)));
    }

    /// ADR-0410 outcome 1: JLS 7.7.1 readability over a cycle, a transitive
    /// chain and a plain two-step chain.
    #[test]
    fn reads_follows_only_requires_transitive_past_the_first_edge() {
        let graph = ModuleGraph {
            modules: Arc::from([
                node("a", &[("b", false), ("t", false)]),
                node("b", &[("c", false)]),
                node("c", &[]),
                node("t", &[("u", true)]),
                node("u", &[("v", true)]),
                node("v", &[]),
                node("x", &[("y", false)]),
                node("y", &[("x", true)]),
            ]),
            has_named_module: true,
            jdk_modules: Arc::default(),
        };
        assert!(graph.reads("a", "a"));
        assert!(graph.reads("a", "java.base"));
        assert!(graph.reads("a", "b"));
        assert!(
            !graph.reads("a", "c"),
            "a plain requires doesn't carry b's reads"
        );
        assert!(graph.reads("a", "u"));
        assert!(graph.reads("a", "v"), "requires transitive chains");
        assert!(graph.reads("x", "x"));
        assert!(graph.reads("x", "y"));
        assert!(
            graph.reads("a", "unknown"),
            "a module with no descriptor is a missing fact"
        );
    }

    /// REQ-2805: a cycle of `requires transitive` edges past the first edge
    /// ends the walk, which still finds every module the cycle carries and
    /// none it doesn't reach.
    #[test]
    fn reads_terminates_on_a_transitive_cycle() {
        let graph = ModuleGraph {
            modules: Arc::from([
                node("a", &[("b", false)]),
                node("b", &[("c", true)]),
                node("c", &[("b", true)]),
                node("d", &[]),
            ]),
            has_named_module: true,
            jdk_modules: Arc::default(),
        };
        assert!(graph.reads("a", "b"));
        assert!(graph.reads("a", "c"), "b's transitive c is read through b");
        assert!(
            !graph.reads("a", "d"),
            "a module no edge reaches stays unread"
        );
        assert!(graph.reads("c", "b") && graph.reads("b", "c"));
    }

    /// REQ-2820: a file the change pipeline creates after the workspace
    /// bootstrap belongs to the module a file of its logical path does when
    /// the bootstrap interns it.
    #[test]
    fn a_file_created_later_belongs_to_the_module_a_bootstrap_file_does() {
        const DESCRIPTOR: &str = "m/module-info.java";
        const PATH: &str = "m/p/A.java";
        const TEXT: &str = "package p;\npublic class A {}\n";
        let owner_name = |db: &vlie_salsa::TestDb, file: SourceFile| {
            let graph = module_graph(db.db());
            graph
                .owner(db.db(), file)
                .map(|(module, _)| graph.modules[module].name.clone())
        };

        let mut bootstrap = vlie_salsa::TestDb::new();
        bootstrap.add_file_at(DESCRIPTOR, "module m {}\n", Language::Java);
        let (at_bootstrap, _) = bootstrap.add_file_at(PATH, TEXT, Language::Java);
        bootstrap.seal_workspace();

        let mut later = vlie_salsa::TestDb::new();
        later.add_file_at(DESCRIPTOR, "module m {}\n", Language::Java);
        later.seal_workspace();
        let file_id = FileId::new(1);
        later.apply_vfs_changes(&[vlie_salsa::VfsChange::Create {
            file_id,
            content: Arc::from(TEXT),
            language: Language::Java,
            path: SmolStr::new(PATH),
            durability: salsa::Durability::LOW,
            undecodable: None,
        }]);
        let created = later.db().lookup_file(file_id).unwrap();

        assert_eq!(
            owner_name(&bootstrap, at_bootstrap),
            Some(SmolStr::new("m"))
        );
        assert_eq!(
            owner_name(&later, created),
            owner_name(&bootstrap, at_bootstrap)
        );
    }

    /// REQ-9714: Java 8 compilations have no JPMS module encapsulation, so
    /// unnamed-module references to `sun.nio.ch.DirectBuffer` emit zero
    /// J04009/J04010/J04002/J04003/J04011 errors under `-source 8` while the
    /// same file under Java 25 reports `J04010`.
    #[test]
    fn java_8_compilation_suppresses_unnamed_and_named_module_visibility() {
        let Some(jdk) = vlie_gold::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let run = |java_version: u8| {
            let mut db = vlie_salsa::TestDb::new();
            let (sf, file_id) = db.add_file_at(
                "src/Use.java",
                "import sun.nio.ch.DirectBuffer;\n\
                 import sun.nio.ch.*;\n\
                 class Use {\n\
                     DirectBuffer b;\n\
                     Class<?> c = sun.nio.ch.DirectBuffer.class;\n\
                 }\n",
                Language::Java,
            );
            let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
            db.db_mut().set_classpath(classpath);
            let versions = vlie_salsa::LanguageVersions::new(
                db.db(),
                BTreeMap::from([(
                    file_id,
                    vlie_common::TargetVersions {
                        java: vlie_common::JavaVersion(java_version),
                        ..Default::default()
                    },
                )]),
                vlie_common::TargetVersions::default(),
            );
            db.db_mut().set_language_versions(versions);
            db.seal_workspace();
            module_diagnostics(db.db(), sf)
                .iter()
                .filter(|d| {
                    matches!(
                        d.kind,
                        DiagnosticKind::TypeNotVisibleAcrossModule
                            | DiagnosticKind::PackageNotVisible
                            | DiagnosticKind::PackageNotReadFromUnnamed
                            | DiagnosticKind::PackageNotExportedToUnnamed
                            | DiagnosticKind::MemberOfUnreadModule
                    )
                })
                .map(|d| d.kind)
                .collect::<Vec<_>>()
        };

        assert!(
            run(8).is_empty(),
            "Java 8 must suppress JPMS visibility diagnostics"
        );
        let at_25 = run(25);
        assert_eq!(
            at_25.len(),
            3,
            "expected 3 J04010 sites at Java 25: {at_25:?}"
        );
        assert!(
            at_25
                .iter()
                .all(|&k| k == DiagnosticKind::PackageNotExportedToUnnamed)
        );
    }

    /// REQ-9784: in a workspace that declares named project modules with no
    /// `--module-path`, an unattributed sibling file (outside every module's
    /// root and with no `ModulePlacement`) is treated as a missing attribution
    /// fact and reports no module visibility diagnostics.
    #[test]
    fn unattributed_file_in_named_module_workspace_preserves_missing_fact_rule() {
        let Some(jdk) = vlie_gold::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let mut db = vlie_salsa::TestDb::new();
        db.add_file_at("mod_a/module-info.java", "module a {}\n", Language::Java);
        db.add_file_at(
            "mod_a/pa/A.java",
            "package pa;\npublic class A {}\n",
            Language::Java,
        );
        let (extra, _) = db.add_file_at(
            "extra/Use.java",
            "import sun.nio.ch.DirectBuffer;\n\
             import java.sql.Connection;\n\
             class Use { DirectBuffer b; Connection c; }\n",
            Language::Java,
        );
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();

        let vis: Vec<_> = module_diagnostics(db.db(), extra)
            .iter()
            .filter(|d| {
                matches!(
                    d.kind,
                    DiagnosticKind::TypeNotVisibleAcrossModule
                        | DiagnosticKind::PackageNotVisible
                        | DiagnosticKind::PackageNotReadFromUnnamed
                        | DiagnosticKind::PackageNotExportedToUnnamed
                        | DiagnosticKind::MemberOfUnreadModule
                )
            })
            .cloned()
            .collect();
        assert!(
            vis.is_empty(),
            "unattributed sibling file must report no module visibility errors: {vis:?}"
        );
    }

    /// REQ-9784, REQ-9785: a file's own compilation and path decide its
    /// module, not what the rest of the workspace declares. A file of a
    /// recorded compilation that compiles no module is in the unnamed module
    /// beside another compilation's named module, so its import of
    /// `sun.nio.ch.DirectBuffer` is `J04010`; a file with no logical path is
    /// of an unknown module even in a workspace that declares no module,
    /// where the same file at a path is checked.
    #[test]
    fn a_files_own_compilation_and_path_decide_its_module() {
        let Some(jdk) = vlie_gold::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        const USE: &str = "import sun.nio.ch.DirectBuffer;\nclass Use { DirectBuffer b; }\n";
        let not_exported = |db: &vlie_salsa::TestDb, file: SourceFile| {
            module_diagnostics(db.db(), file)
                .iter()
                .filter(|d| d.kind == DiagnosticKind::PackageNotExportedToUnnamed)
                .count()
        };
        let with_jdk = |db: &mut vlie_salsa::TestDb| {
            let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
            db.db_mut().set_classpath(classpath);
            db.seal_workspace();
        };

        let mut db = vlie_salsa::TestDb::new();
        let (_, descriptor_id) =
            db.add_file_at("lib/module-info.java", "module lib {}\n", Language::Java);
        let (app, app_id) = db.add_file_at("app/Use.java", USE, Language::Java);
        with_jdk(&mut db);
        let compilation = |module: &str| {
            (
                vlie_salsa::CompilationId {
                    module: SmolStr::new(module),
                    name: SmolStr::new("main"),
                },
                vlie_salsa::Compilation {
                    archives: None,
                    depends_on: Vec::new(),
                    platform: None,
                    patches: Default::default(),
                    ..vlie_salsa::Compilation::default()
                },
            )
        };
        let (lib_compilation, app_compilation) = (compilation(":lib"), compilation(":app"));
        let compilations = vlie_salsa::FileCompilations::new(
            db.db(),
            BTreeMap::from([
                (descriptor_id, lib_compilation.0.clone()),
                (app_id, app_compilation.0.clone()),
            ]),
            BTreeMap::from([lib_compilation, app_compilation]),
        );
        vlie_salsa::Db::set_file_compilations(db.db_mut(), compilations);
        assert_eq!(
            not_exported(&db, app),
            1,
            "a class-path compilation beside a named module is the unnamed module's"
        );

        let at_path = |path: &str| {
            let mut db = vlie_salsa::TestDb::new();
            let (file, _) = db.add_file_at(path, USE, Language::Java);
            with_jdk(&mut db);
            not_exported(&db, file)
        };
        assert_eq!(at_path("src/Use.java"), 1, "a file at a path is checked");
        assert_eq!(at_path(""), 0, "a file with no logical path is unknown");
    }

    /// Files placed via `ModulePlacement::Patch { name }` belong to named
    /// module `name`, not the unnamed module: a file patched into `java.base`
    /// may access `sun.nio.ch.DirectBuffer` (same module) and reports `J04003`
    /// (not `J04009`) when importing unread `java.sql.Connection`.
    #[test]
    fn patched_file_belongs_to_target_named_module_not_unnamed() {
        let Some(jdk) = vlie_gold::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let mut db = vlie_salsa::TestDb::new();
        let (sf, file_id) = db.add_file_at(
            "patch/sun/nio/ch/Extra.java",
            "package sun.nio.ch;\n\
             import module java.sql;\n\
             import sun.nio.ch.DirectBuffer;\n\
             import java.sql.Connection;\n\
             class Extra { DirectBuffer b; Connection c; }\n",
            Language::Java,
        );
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
        db.db_mut().set_classpath(classpath);
        let placements = vlie_salsa::ModulePlacements::new(
            db.db(),
            BTreeMap::from([(
                file_id,
                vlie_salsa::ModulePlacement::Patch {
                    name: SmolStr::new("java.base"),
                },
            )]),
        );
        vlie_salsa::Db::set_module_placements(db.db_mut(), placements);
        let versions = vlie_salsa::LanguageVersions::new(
            db.db(),
            BTreeMap::from([(
                file_id,
                vlie_common::TargetVersions {
                    java: vlie_common::JavaVersion::V25,
                    ..Default::default()
                },
            )]),
            vlie_common::TargetVersions::default(),
        );
        db.db_mut().set_language_versions(versions);
        db.seal_workspace();

        let kinds: Vec<_> = module_diagnostics(db.db(), sf)
            .iter()
            .map(|d| d.kind)
            .collect();
        assert_eq!(
            kinds,
            vec![
                DiagnosticKind::ImportModuleDoesNotRead,
                DiagnosticKind::PackageNotVisible,
            ],
            "patched java.base file must see sun.nio.ch and reject unread java.sql with J25012/J04003"
        );
    }

    /// javac's default roots for the unnamed module depend on the target
    /// (`Modules.setupAllModules`, `Target.allApiModulesAreRoots`): from
    /// Java 11 every system module exporting an API is a root; below it only
    /// `java.se` and the API modules outside `java.*`, or every observable
    /// system module when `java.se` isn't observable.
    #[test]
    fn unnamed_module_roots_follow_the_compilations_target() {
        let jdk = |name: &str, requires: &[&str], exports_api: bool| JdkModule {
            name: SmolStr::new(name),
            requires: requires
                .iter()
                .map(|r| RequiresDir {
                    name: SmolStr::new(r),
                    transitive: true,
                })
                .collect(),
            exports: exports_api
                .then(|| PackageDir {
                    package: SmolStr::new(name),
                    targets: Vec::new(),
                })
                .into_iter()
                .collect(),
            packages: vec![SmolStr::new(name)],
            deprecation: None,
            not_resolved_by_default: false,
        };
        let graph = |with_java_se: bool| ModuleGraph {
            modules: Arc::default(),
            has_named_module: false,
            jdk_modules: [
                jdk("java.base", &[], true),
                jdk("java.sql", &["java.base"], true),
                jdk("java.se", &["java.sql"], false),
                jdk("java.xml.bind", &[], true),
                jdk("jdk.httpserver", &[], true),
                jdk("jdk.internal.le", &[], false),
            ]
            .into_iter()
            .filter(|m| with_java_se || m.name != "java.se")
            .collect(),
        };
        let resolved = |with_java_se: bool, target: u8| {
            let mut names: Vec<SmolStr> = unnamed_module_resolved(
                &graph(with_java_se),
                &vlie_salsa::JavacOptions::default(),
                &ModulePath::default(),
                vlie_common::JavaVersion(target),
            )
            .into_iter()
            .collect();
            names.sort();
            names
        };

        assert_eq!(
            resolved(true, 10),
            ["java.base", "java.se", "java.sql", "jdk.httpserver"],
            "below 11, java.se and the non-java.* API modules are roots"
        );
        assert_eq!(
            resolved(true, 11),
            ["java.base", "java.sql", "java.xml.bind", "jdk.httpserver"],
            "from 11, every API module is a root, and java.se exports no API"
        );
        assert_eq!(
            resolved(false, 10),
            [
                "java.base",
                "java.sql",
                "java.xml.bind",
                "jdk.httpserver",
                "jdk.internal.le"
            ],
            "below 11 without java.se, every observable system module is a root"
        );
    }

    /// A JDK replaced in place keeps its path, and the classpath pool records
    /// it with a new hash, so the graph's JDK modules are converted again
    /// from freshly read descriptors; an unchanged pool reuses both memos.
    #[test]
    fn a_jdk_replaced_in_place_rebuilds_the_graphs_jdk_modules() {
        use parking_lot::Mutex;
        use salsa::Setter;
        use vlie_salsa::{ClasspathInput, JarEntry};

        let logs: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
        let mut db = vlie_salsa::TestDb::with_logs(Arc::clone(&logs));
        db.add_file_at("A.java", "class A {}\n", Language::Java);
        let image = PathBuf::from("/replaced-jdk/lib/modules");
        let classpath =
            ClasspathInput::new(db.db(), Arc::from([JarEntry::new(image.clone(), [1; 16])]));
        vlie_salsa::Db::set_classpath(db.db_mut(), classpath);
        db.seal_workspace();
        let executed = |logs: &Mutex<Option<Vec<String>>>| {
            let events = logs.lock().replace(Vec::new()).unwrap_or_default();
            [
                "jdk_modules_for_archive",
                "jdk_module_descriptors_for_archive",
            ]
            .map(|query| events.iter().filter(|e| e.contains(query)).count())
        };

        *logs.lock() = Some(Vec::new());
        module_graph(db.db());
        assert_eq!(executed(&logs), [1, 1], "the first graph reads the JDK");
        module_graph(db.db());
        assert_eq!(executed(&logs), [0, 0], "an unchanged pool reuses both");

        classpath
            .set_jars(db.db_mut())
            .to(Arc::from([JarEntry::new(image, [2; 16])]));
        module_graph(db.db());
        assert_eq!(
            executed(&logs),
            [1, 1],
            "a new archive hash must read and convert the descriptors again"
        );
    }

    /// REQ-9422: a file's module diagnostics read the graph only as far as
    /// its module's `requires` reach, so a descriptor edit outside that
    /// closure leaves them cached, and one inside it computes them again.
    #[test]
    fn a_descriptor_edit_recomputes_only_the_files_that_read_it() {
        use parking_lot::Mutex;

        let logs: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
        let mut db = vlie_salsa::TestDb::with_logs(Arc::clone(&logs));
        db.add_file_at(
            "d/module-info.java",
            "module d { requires z; }\n",
            Language::Java,
        );
        let (reader, _) = db.add_file_at(
            "d/pd/D.java",
            "package pd;\nimport pz.Z;\npublic class D { Z z; }\n",
            Language::Java,
        );
        let (descriptor, _) = db.add_file_at(
            "z/module-info.java",
            "module z { exports pz; }\n",
            Language::Java,
        );
        db.add_file_at(
            "z/pz/Z.java",
            "package pz;\npublic class Z {}\n",
            Language::Java,
        );
        db.add_file_at("u/module-info.java", "module u {}\n", Language::Java);
        let (bystander, _) = db.add_file_at(
            "u/pu/U.java",
            "package pu;\npublic class U {}\n",
            Language::Java,
        );
        db.seal_workspace();
        let executed = |logs: &Mutex<Option<Vec<String>>>| {
            let events = logs.lock().replace(Vec::new()).unwrap_or_default();
            events
                .iter()
                .filter(|e| e.contains("module_diagnostics"))
                .count()
        };

        module_diagnostics(db.db(), reader);
        module_diagnostics(db.db(), bystander);
        *logs.lock() = Some(Vec::new());
        db.set_file_text(descriptor, "module z { requires u; exports pz; }\n");

        module_diagnostics(db.db(), bystander);
        assert_eq!(
            executed(&logs),
            0,
            "u reads nothing z requires, so its diagnostics stay cached"
        );
        module_diagnostics(db.db(), reader);
        assert_eq!(
            executed(&logs),
            1,
            "d requires z, so its diagnostics are computed again"
        );

        // An edit of z's exports, services and deprecation is no fact u's
        // checks read either: u reaches z by no edge, so the projection it
        // reads keeps only z's name and packages.
        db.set_file_text(
            descriptor,
            "@Deprecated module z { requires u; exports pz to d; provides pz.Z with pz.Z; }\n",
        );
        module_diagnostics(db.db(), bystander);
        assert_eq!(
            executed(&logs),
            0,
            "z's exports, provides and deprecation are no fact of u's checks"
        );
        module_diagnostics(db.db(), reader);
        assert_eq!(
            executed(&logs),
            1,
            "d reads z's exports, so its diagnostics are computed again"
        );
    }

    /// REQ-5461, REQ-9422: `--limit-modules` names modules whose `requires`
    /// bound what the compilation observes, so a file's projection keeps
    /// them: the unnamed module of a compilation limited to `lib`, which
    /// requires `java.sql`, resolves `java.sql` through the file's
    /// projection as through the whole graph.
    #[test]
    fn a_files_projection_keeps_the_requires_of_its_limit_modules() {
        let Some(jdk) = vlie_gold::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let mut db = vlie_salsa::TestDb::new();
        db.add_file_at(
            "lib/module-info.java",
            "module lib { requires java.sql; }\n",
            Language::Java,
        );
        let (use_sf, use_id) = db.add_file_at(
            "app/Use.java",
            "class Use { java.sql.Connection c; }\n",
            Language::Java,
        );
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
        db.db_mut().set_classpath(classpath);
        let javac = Arc::new(vlie_salsa::JavacOptions {
            limit_modules: Some(vec![SmolStr::new("lib")]),
            ..Default::default()
        });
        let opts = vlie_salsa::CompilerOptions::new(
            db.db(),
            BTreeMap::new(),
            BTreeMap::new(),
            javac.clone(),
            BTreeMap::new(),
            Arc::default(),
        );
        vlie_salsa::Db::set_compiler_options(db.db_mut(), opts);
        db.seal_workspace();

        let target = vlie_common::JavaVersion::LATEST;
        let path = ModulePath::default();
        let projected = projection::file_graph(db.db(), use_sf);
        let whole = graph_with_jdk(
            db.db(),
            vlie_stubs::jdk_module_archive_for_file(db.db(), use_id),
        );
        let from_file = unnamed_module_resolved(&projected, &javac, &path, target);
        let from_compilation = unnamed_module_resolved(&whole, &javac, &path, target);
        assert!(
            from_compilation.contains("java.sql"),
            "lib requires java.sql, so the limit observes it: {from_compilation:?}"
        );
        assert_eq!(from_file, from_compilation);
        assert_eq!(projected.requires_of("lib"), whole.requires_of("lib"));
    }

    /// REQ-9422: the module path's modules are read once per distinct module
    /// path, and an edit of the options naming it reads them again and
    /// changes what the unnamed module sees, while another file of the same
    /// module path shares the read.
    #[test]
    fn a_module_path_edit_reads_its_modules_again_and_changes_visibility() {
        use parking_lot::Mutex;
        use salsa::Setter;

        let Some(jdk) = vlie_gold::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let fixture = "// ===== file: modulepath/api/module-info.java =====\n\
                       module api {}\n\
                       // ===== file: modulepath/api/api/Api.java =====\n\
                       package api;\npublic class Api {}\n";
        let files = vlie_common::split_multi_file_fixture(fixture, Language::Java);
        let jars = vlie_gold::module_path::build_jars(&files).unwrap();
        let module_path: Vec<PathBuf> = jars.iter().map(|j| j.path.clone()).collect();

        let logs: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
        let mut db = vlie_salsa::TestDb::with_logs(Arc::clone(&logs));
        let (first, _) = db.add_file_at(
            "app/First.java",
            "import api.Api;\nclass First { Api a; }\n",
            Language::Java,
        );
        let (second, _) = db.add_file_at(
            "app/Second.java",
            "import api.Api;\nclass Second { Api a; }\n",
            Language::Java,
        );
        let mut pool = vec![jdk.clone()];
        pool.extend(jars);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from(pool));
        db.db_mut().set_classpath(classpath);
        let options = |module_path: Vec<PathBuf>| {
            Arc::new(vlie_salsa::JavacOptions {
                module_path,
                add_modules: vec![SmolStr::new("api")],
                ..Default::default()
            })
        };
        let opts = vlie_salsa::CompilerOptions::new(
            db.db(),
            BTreeMap::new(),
            BTreeMap::new(),
            options(Vec::new()),
            BTreeMap::new(),
            Arc::default(),
        );
        vlie_salsa::Db::set_compiler_options(db.db_mut(), opts);
        db.seal_workspace();
        let kinds = |db: &vlie_salsa::TestDb, file| {
            module_diagnostics(db.db(), file)
                .iter()
                .map(|d| d.kind)
                .collect::<Vec<_>>()
        };
        let executed = |logs: &Mutex<Option<Vec<String>>>| {
            let events = logs.lock().replace(Vec::new()).unwrap_or_default();
            events
                .iter()
                .filter(|e| e.contains("module_path_modules"))
                .count()
        };

        // On the class path, the archive is the unnamed module's own.
        assert_eq!(kinds(&db, first), Vec::new());
        *logs.lock() = Some(Vec::new());
        opts.set_default(db.db_mut()).to(options(module_path));
        assert_eq!(
            kinds(&db, first),
            vec![DiagnosticKind::PackageNotExportedToUnnamed],
            "on the module path, api exports nothing to the unnamed module"
        );
        assert_eq!(executed(&logs), 1, "the new module path is read once");
        assert_eq!(
            kinds(&db, second),
            vec![DiagnosticKind::PackageNotExportedToUnnamed]
        );
        assert_eq!(
            executed(&logs),
            0,
            "a file of the same module path shares it"
        );
    }

    /// REQ-9422: the module `--patch-module` compiles a compilation's other
    /// sources into follows the placements: removing the one patch placement
    /// recomputes the compilation's patches, and the source beside it leaves
    /// `java.base` for the unnamed module, which can't see `sun.nio.ch`.
    #[test]
    fn a_patch_placement_edit_recomputes_the_compilations_module() {
        use parking_lot::Mutex;
        use salsa::Setter;

        let Some(jdk) = vlie_gold::jdk_jar_entry() else {
            vlie_common::testing::lacks("a JDK (JAVA_HOME)", false);
            return;
        };
        let logs: Arc<Mutex<Option<Vec<String>>>> = Arc::new(Mutex::new(None));
        let mut db = vlie_salsa::TestDb::with_logs(Arc::clone(&logs));
        let (_, patched) = db.add_file_at(
            "patch/java/lang/Extra.java",
            "package java.lang;\nclass Extra {}\n",
            Language::Java,
        );
        let (beside, _) = db.add_file_at(
            "patch/p/Beside.java",
            "package p;\nimport sun.nio.ch.DirectBuffer;\nclass Beside { DirectBuffer b; }\n",
            Language::Java,
        );
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), Arc::from([jdk.clone()]));
        db.db_mut().set_classpath(classpath);
        let placed = BTreeMap::from([(
            patched,
            vlie_salsa::ModulePlacement::Patch {
                name: SmolStr::new("java.base"),
            },
        )]);
        let placements = vlie_salsa::ModulePlacements::new(db.db(), placed);
        vlie_salsa::Db::set_module_placements(db.db_mut(), placements);
        db.seal_workspace();
        let kinds = |db: &vlie_salsa::TestDb| {
            module_diagnostics(db.db(), beside)
                .iter()
                .map(|d| d.kind)
                .collect::<Vec<_>>()
        };
        let executed = |logs: &Mutex<Option<Vec<String>>>| {
            let events = logs.lock().replace(Vec::new()).unwrap_or_default();
            events
                .iter()
                .filter(|e| e.contains("compilation_patches"))
                .count()
        };

        assert_eq!(
            kinds(&db),
            Vec::new(),
            "compiled into java.base, the source sees its own sun.nio.ch"
        );
        *logs.lock() = Some(Vec::new());
        placements.set_by_file(db.db_mut()).to(BTreeMap::new());
        assert_eq!(
            kinds(&db),
            vec![DiagnosticKind::PackageNotExportedToUnnamed],
            "in the unnamed module, java.base doesn't export sun.nio.ch to it"
        );
        assert_eq!(executed(&logs), 1, "the placements are read once again");
    }

    /// The annotations in a module declaration's modifier list deprecate it, whether
    /// or not `open` follows them, and no others.
    #[test]
    fn a_module_declaration_is_deprecated_by_its_own_annotations() {
        use vlie_parser::AstNode as _;
        let deprecation = |text: &str| {
            let parse = vlie_parser::parse_java_module(text);
            let root = parse.tree().syntax().clone();
            let decl = root
                .children()
                .find(|c| c.kind() == SyntaxKind::MODULE_DECL)
                .expect("a module declaration");
            module_deprecation(&decl)
        };
        assert_eq!(deprecation("module m {}"), None);
        assert_eq!(
            deprecation("@Deprecated module m {}"),
            Some(Deprecation::Deprecated)
        );
        assert_eq!(
            deprecation("@Deprecated(forRemoval = true) open module m {}"),
            Some(Deprecation::ForRemoval)
        );
        assert_eq!(
            deprecation("@A @Deprecated(forRemoval = true) @B(1) module m {}"),
            Some(Deprecation::ForRemoval)
        );
        assert_eq!(deprecation("@A module m { requires java.base; }"), None);
    }

    /// J25047 (`FileNotOnSourcePath`) matches a compiled `module-info.java`
    /// only when it shares the file's `CompilationScope`: an unrecorded file
    /// never treats a recorded descriptor as part of its compilation, even
    /// with the same build module assignment.
    #[test]
    fn file_not_on_source_path_requires_same_compilation_scope() {
        use vlie_salsa::{Compilation, CompilationId, FileCompilations, ModuleAssignments};

        let main = CompilationId {
            module: ":app".into(),
            name: "main".into(),
        };
        let count_j25047 = |db: &vlie_salsa::TestDb, file: SourceFile| {
            module_diagnostics(db.db(), file)
                .iter()
                .filter(|d| d.kind == DiagnosticKind::FileNotOnSourcePath)
                .count()
        };

        for with_same_module in [false, true] {
            let mut db = vlie_salsa::TestDb::new();
            let (_, sp_unused) = db.add_file_at(
                "sourcepath/r/Unused.java",
                "package r; class Unused {}",
                Language::Java,
            );
            let (_, descriptor_id) =
                db.add_file_at("m/module-info.java", "module m {}", Language::Java);
            let (unrecorded, unrecorded_id) = db.add_file_at(
                "m/q/Unrecorded.java",
                "package q; class Unrecorded {}",
                Language::Java,
            );
            let (recorded, recorded_id) = db.add_file_at(
                "m/q/Recorded.java",
                "package q; class Recorded {}",
                Language::Java,
            );
            db.seal_workspace();

            let entries = vec![SmolStr::new("sourcepath")];
            let paths = vlie_salsa::SourcePaths::new(
                db.db(),
                BTreeMap::from([(SmolStr::new(":app"), entries.clone())]),
                Some(entries),
                [sp_unused].into_iter().collect(),
            );
            vlie_salsa::Db::set_source_paths(db.db_mut(), paths);

            let compilations = FileCompilations::new(
                db.db(),
                BTreeMap::from([(descriptor_id, main.clone()), (recorded_id, main.clone())]),
                BTreeMap::from([(main.clone(), Compilation::default())]),
            );
            vlie_salsa::Db::set_file_compilations(db.db_mut(), compilations);

            if with_same_module {
                let modules = ModuleAssignments::new(
                    db.db(),
                    BTreeMap::from([
                        (descriptor_id, ":app".into()),
                        (unrecorded_id, ":app".into()),
                        (recorded_id, ":app".into()),
                    ]),
                    BTreeMap::new(),
                );
                db.db_mut().set_module_assignments(modules);
            }

            assert_eq!(
                count_j25047(&db, unrecorded),
                0,
                "with_same_module={with_same_module}"
            );
            assert_eq!(
                count_j25047(&db, recorded),
                1,
                "with_same_module={with_same_module}"
            );
        }
    }
}
