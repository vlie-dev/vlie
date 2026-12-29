// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How the module graph is built: each `module-info.java` parsed into the
//! node of the module it declares, the packages of its sources, and the JDK's
//! modules beside them (JLS 7.7, REQ-2856).

use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{Language, SyntaxKind};
use vlie_parser::SyntaxNode;
use vlie_parser::queries::diet_cst;
use vlie_salsa::{CompilationId, Db, FileId, SourceFile};

use super::{
    Deprecation, Descriptor, JdkModule, ModuleGraph, ModuleNode, PackageDir, ProvidesDir,
    RequiresDir, compilation_of, directive_has_modifier, directive_operands, module_name,
    owner_in_modules, split_operands,
};

/// The module deprecation a class file's annotations state.
pub(super) fn class_file_deprecation(deprecation: vlie_stubs::Deprecation) -> Option<Deprecation> {
    match deprecation {
        vlie_stubs::Deprecation::None => None,
        vlie_stubs::Deprecation::Deprecated => Some(Deprecation::Deprecated),
        vlie_stubs::Deprecation::ForRemoval => Some(Deprecation::ForRemoval),
    }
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
pub(super) fn graph_with_jdk(
    db: &dyn Db,
    archive: Option<vlie_salsa::JarId<'_>>,
) -> Arc<ModuleGraph> {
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

/// Build the workspace module graph from every compilation unit's `module-info`.
#[salsa::tracked(returns(clone))]
pub fn module_graph(db: &dyn Db) -> Arc<ModuleGraph> {
    let Some(workspace) = db.workspace() else {
        return Arc::new(ModuleGraph::default());
    };
    let files = workspace.files(db);
    let declarations = source_modules(db);
    let modules = if declarations.is_empty() {
        declarations
    } else {
        // Package attribution extends the immutable descriptor catalog.
        let mut modules = declarations.to_vec();
        attribute_packages(db, files, &mut modules);
        Arc::from(modules)
    };
    let has_named_module = !modules.is_empty();
    let jdk_modules =
        jdk_modules_for_resolved_archive(db, vlie_stubs::jdk_module_archive_for_release(db, None));
    Arc::new(ModuleGraph {
        modules,
        has_named_module,
        jdk_modules,
    })
}

/// The workspace's merged source descriptors, without package attribution.
/// Compilation-wide option checks read these facts independently of the
/// package graph.
#[salsa::tracked(returns(clone))]
pub(super) fn source_modules(db: &dyn Db) -> Arc<[ModuleNode]> {
    let Some(workspace) = db.workspace() else {
        return Arc::default();
    };
    let mut modules = Vec::new();
    let mut test_modules = Vec::new();
    for &file_id in workspace.files(db).iter() {
        let Some(sf) = db.lookup_file(file_id) else {
            continue;
        };
        if sf.language(db) != Language::Java {
            continue;
        }
        let path = sf.path(db);
        // Only compiled descriptors participate in the project graph.
        if !vlie_parser::is_java_module_info_path(path)
            || vlie_salsa::is_source_path_file(db, file_id)
            || db.default_build().is_some_and(|b| !b.builds(db, file_id))
        {
            continue;
        }
        for node in descriptor_nodes(db, sf) {
            // Merging mutates the owned node; the per-file memo stays immutable.
            let node = node.clone();
            if node.descriptors.iter().any(|descriptor| descriptor.test) {
                test_modules.push(node);
            } else {
                merge_module(&mut modules, node);
            }
        }
    }
    merge_test_modules(&mut modules, test_modules);
    Arc::from(modules)
}

/// The declaration facts of one compiled descriptor. Comparing these owned
/// values discards CST trivia and ranges before either graph reads them.
#[salsa::tracked(returns(ref))]
fn descriptor_nodes(db: &dyn Db, file: SourceFile) -> Vec<ModuleNode> {
    let file_id = file.file_id(db);
    let path = file.path(db);
    let compilation = compilation_of(db, file);
    let test = crate::is_test_source(db, file);
    diet_cst(db, file)
        .cst()
        .children()
        .filter(|child| child.kind() == SyntaxKind::MODULE_DECL)
        .map(|declaration| parse_module(&declaration, file_id, path, compilation.clone(), test))
        .collect()
}

/// The descriptor catalog and JDK of a compilation, for checks that read
/// no attributed source packages.
pub(super) fn descriptor_graph_with_jdk(
    db: &dyn Db,
    archive: Option<vlie_salsa::JarId<'_>>,
) -> ModuleGraph {
    let modules = source_modules(db);
    ModuleGraph {
        has_named_module: !modules.is_empty(),
        modules,
        jdk_modules: jdk_modules_for_resolved_archive(db, archive),
    }
}

/// Fill each module node's `packages` list by attributing every source file
/// (non-`module-info`) to the module owning its logical path.
fn attribute_packages(db: &dyn Db, files: &[FileId], modules: &mut [ModuleNode]) {
    // Collect (owning module index, package) pairs first to avoid borrowing
    // `modules` mutably while `owner_in_modules` borrows it immutably.
    let mut adds: Vec<Vec<SmolStr>> = vec![Vec::new(); modules.len()];
    let mut seen: FxHashSet<(usize, SmolStr)> = FxHashSet::default();
    let mut add = |index: usize, package: SmolStr| {
        if seen.insert((index, package.clone())) {
            adds[index].push(package);
        }
    };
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
            add(idx, pkg);
        } else if let Some(fc) = db.file_compilations()
            && let Some(comp) = fc.compilation_of(db, file_id)
            && let Some(overlay_mods) = overlays
                .get_or_insert_with(|| overlay_modules(db, fc, modules))
                .get(&comp)
        {
            for &idx in overlay_mods {
                add(idx, pkg.clone());
            }
        }
    }
    for (module, packages) in modules.iter_mut().zip(adds) {
        module.packages = packages;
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
    let mut overlays: FxHashMap<vlie_salsa::CompilationId, Vec<usize>> = FxHashMap::default();
    for (idx, module) in modules.iter().enumerate() {
        let bases = module
            .descriptors
            .iter()
            .filter(|d| !d.test)
            .filter_map(|d| d.compilation.as_ref())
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
/// directives are the union of the descriptors merged here, which other
/// modules read, and each descriptor keeps its own, which the files under its
/// root are checked against (REQ-2856): javac compiles the test root against
/// the test descriptor. [`merge_test_modules`] adds the test descriptors.
fn merge_module(modules: &mut Vec<ModuleNode>, node: ModuleNode) {
    let Some(existing) = modules.iter_mut().find(|m| m.name == node.name) else {
        modules.push(node);
        return;
    };
    add_descriptors(existing, node.descriptors);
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

/// Fold the modules test compilations declare into `modules`, which holds
/// those of every other compilation. javac compiles a test root that declares
/// its own `module-info.java` as a separate compilation, whose descriptor no
/// dependent compilation reads, so it joins its module's descriptors alone
/// and adds nothing to the directives other modules read (REQ-2856). A module
/// only tests declare has nothing else to read, so their descriptors merge as
/// any others do.
fn merge_test_modules(modules: &mut Vec<ModuleNode>, test_modules: Vec<ModuleNode>) {
    let main_modules = modules.len();
    for node in test_modules {
        match modules[..main_modules]
            .iter_mut()
            .find(|m| m.name == node.name)
        {
            Some(main) => add_descriptors(main, node.descriptors),
            None => merge_module(modules, node),
        }
    }
}

/// Add to `module` each descriptor it doesn't hold yet. A descriptor is told
/// apart by its root directory and its compilation, because a source root two
/// compilations share, as a test source set that also compiles the main
/// sources does, gives each of them a descriptor of its own.
fn add_descriptors(module: &mut ModuleNode, descriptors: Vec<Descriptor>) {
    for descriptor in descriptors {
        if !module
            .descriptors
            .iter()
            .any(|d| d.root_dir == descriptor.root_dir && d.compilation == descriptor.compilation)
        {
            module.descriptors.push(descriptor);
        }
    }
}

/// Parse a `MODULE_DECL` into an owned [`ModuleNode`]. `path` is the logical
/// path of the enclosing `module-info.java`, used to derive the module's root
/// directory for source-file attribution, `compilation` the one that compiles
/// it, and `test` whether that one compiles tests.
fn parse_module(
    node: &SyntaxNode,
    file: FileId,
    path: &str,
    compilation: Option<CompilationId>,
    test: bool,
) -> ModuleNode {
    let name = module_name(node);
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
                    if let Some((pkg, targets)) = split_operands(&operands) {
                        exports.push(PackageDir {
                            package: pkg,
                            targets,
                        });
                    }
                }
                Some("provides") => {
                    if let Some((svc, impls)) = split_operands(&operands) {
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
    let descriptors = vec![Descriptor {
        file,
        root_dir: module_root_dir(path),
        compilation,
        test,
        requires: requires.clone(),
        exports: exports.clone(),
    }];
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
/// Empty when `path` holds no directory or is not a `module-info.java` path.
pub(super) fn module_root_dir(path: &str) -> SmolStr {
    if path == "module-info.java" {
        return SmolStr::default();
    }
    match path.strip_suffix("/module-info.java") {
        Some(dir) => SmolStr::new(dir),
        None => SmolStr::default(),
    }
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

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
}
