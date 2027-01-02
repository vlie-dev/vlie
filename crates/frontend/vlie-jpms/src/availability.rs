// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Compilation-scoped module availability and archive descriptors.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_salsa::{Db, SourceFile};

use super::build::class_file_deprecation;
use super::membership::{FileModules, Membership};
use super::module_path::{compiled_with, named_modules_resolved};
use super::{Deprecation, ModuleGraph, graph_with_jdk};

/// Standard JDK platform modules used when no release-specific module
/// descriptors are available.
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
        c.compilations(db).get(&id)?.archives.as_ref()
    });
    let (Some(archives), Some(classpath)) = (archives, db.classpath()) else {
        return classpath_module_names(db);
    };
    let names = classpath
        .jars(db)
        .iter()
        .filter(|entry| archives.contains(&entry.path))
        .filter_map(|entry| vlie_library_index::jar_module_name(db, entry.jar_id(db)))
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
        .filter_map(|entry| vlie_library_index::jar_module_name(db, entry.jar_id(db)))
        .collect();
    Arc::new(names)
}

/// The module an archive the compilation of `from` reads is, named `name`:
/// the first such archive in the order its class view reads archives
/// (ADR-0571), as javac's `ModuleFinder` takes the first module of a name.
/// The pool can hold several versions of one module: jetty's holds
/// `jakarta.servlet` 5, an automatic module, beside the explicit 6 its ee10
/// modules compile against.
pub fn archive_module_named(
    db: &dyn Db,
    from: vlie_core::FileId,
    name: &str,
) -> Option<Arc<vlie_binary_archives::JarModule>> {
    vlie_declaration_index::archive_module_named(db, from, name)
}

/// The deprecation of the explicit module `name` the `module-info.class`
/// of the archive the compilation of `from` reads declares.
pub fn classpath_module_deprecation(
    db: &dyn Db,
    from: vlie_core::FileId,
    name: &str,
) -> Option<Deprecation> {
    let module = archive_module_named(db, from, name)?;
    class_file_deprecation(module.descriptor.as_ref()?.deprecation)
}

/// Whether module `name` is observable from the compilation of `file`: a
/// module of the JDK or of that compilation's class path archives, or a workspace module its
/// build module declares or depends on, directly or through another, as
/// javac finds only the modules it compiles and those on its module path,
/// where a build puts its dependencies' modules and never its dependents'
/// (REQ-6964). mockito-core's `exports .. to org.mockito.junit.jupiter`
/// names a module of a build module that depends on mockito-core. A build
/// module whose edges the model doesn't state sees every workspace module.
/// Several build modules can declare one module name, as two examples that
/// each hold an `app` do, and the file finds the one its own edges reach.
pub fn module_exists(db: &dyn Db, graph: &ModuleGraph, file: SourceFile, name: &str) -> bool {
    if graph.jdk_module(name).is_some()
        || assumed_platform_module(graph, name)
        || compilation_module_names(db, file).contains(name)
    {
        return true;
    }
    let node = graph.by_name(name);
    let Some(assignments) = db.module_assignments() else {
        return node.is_some();
    };
    let declared = assignments.declared_modules(db);
    let mut targets: FxHashSet<SmolStr> = FxHashSet::default();
    if let Some(node) = node {
        // A test descriptor tells other modules nothing unless only tests
        // declare the module.
        let only_tests = node.descriptors.iter().all(|d| d.test);
        for descriptor in node.descriptors.iter().filter(|d| only_tests || !d.test) {
            match assignments.module_of(db, descriptor.file) {
                Some(target) => targets.insert(target),
                None => return true,
            };
        }
    }
    if targets.is_empty() && !declared.values().any(|m| m.as_str() == name) {
        return false;
    }
    let Some(own) = assignments.module_of(db, file.file_id(db)) else {
        return true;
    };
    let edges = assignments.dependencies(db);
    if !edges.contains_key(&own) {
        return true;
    }
    let mut seen = FxHashSet::from_iter([own.clone()]);
    let mut next = vec![own];
    while let Some(module) = next.pop() {
        if targets.contains(&module) || declared.get(&module).is_some_and(|m| m.as_str() == name) {
            return true;
        }
        for dependency in edges.get(&module).into_iter().flatten() {
            if seen.insert(dependency.clone()) {
                next.push(dependency.clone());
            }
        }
    }
    false
}

/// Whether the compilation of `file` resolves module `name`, as javac's
/// `Modules.getObservableModule` asks for the module a Javadoc reference
/// names: a module it finds and nothing requires or adds is none. Where what
/// the compilation resolves isn't known, each module it finds counts.
pub fn module_resolved(db: &dyn Db, file: SourceFile, name: &str) -> bool {
    let archive = vlie_library_index::jdk_module_archive_for_file(db, file.file_id(db));
    module_exists(db, &graph_with_jdk(db, archive), file, name)
        && resolved_modules(db, file).is_none_or(|resolved| resolved.contains(name))
}

/// The modules the compilation of `file` resolves, its `allModules`. `None`
/// before Java 9, without the JDK's modules, for a file of an unknown module,
/// and where a module on the way has no descriptor to follow (REQ-9784).
#[salsa::tracked(returns(clone))]
fn resolved_modules(db: &dyn Db, file: SourceFile) -> Option<Arc<FxHashSet<SmolStr>>> {
    let archive = vlie_library_index::jdk_module_archive_for_file(db, file.file_id(db));
    let graph = graph_with_jdk(db, archive);
    let modules = FileModules::new(db, file, &graph);
    if graph.jdk_modules.is_empty() || !modules.has_module_system() {
        return None;
    }
    let resolved = match &modules.membership {
        Membership::Unnamed => modules.unnamed_resolved(),
        Membership::Named(own) => {
            let compiled = graph
                .modules
                .iter()
                .filter(|module| compiled_with(&graph, &own.name, module))
                .map(|module| module.name.clone())
                .chain([own.name.clone()]);
            let requires = own.requires.iter().map(|r| r.name.clone());
            named_modules_resolved(&graph, &modules.options, &modules.path, compiled, requires)
        }
        Membership::Unknown => return None,
    };
    // An archive the module path doesn't name is found and not read.
    let unread = compilation_module_names(db, file);
    let has_descriptor = |name: &str| graph.contains(name) || modules.path.named(name).is_some();
    resolved
        .iter()
        .all(|name| has_descriptor(name) || !unread.contains(name))
        .then(|| Arc::new(resolved))
}

/// Whether the fallback platform catalog supplies a module name for a
/// compilation whose actual JDK descriptors are unavailable.
pub fn assumed_platform_module(graph: &ModuleGraph, name: &str) -> bool {
    graph.jdk_modules.is_empty() && PLATFORM_MODULES.contains(&name)
}
