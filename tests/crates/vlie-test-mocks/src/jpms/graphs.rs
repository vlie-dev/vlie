// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Module graphs written as short directives, the build model that compiles
//! a workspace's files, and a log of the queries a database executes.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use parking_lot::Mutex;
use salsa::Setter;
use smol_str::SmolStr;
use vlie_jpms::{JdkModule, ModuleGraph, ModuleNode, PackageDir, RequiresDir};
use vlie_salsa::{
    Compilation, CompilationId, FileCompilations, FileId, JavacOptions, ModuleAssignments, TestDb,
};

use super::Project;

/// The modules `text` names after `requires`, each after `+` when transitive.
fn requires(text: &str) -> Vec<RequiresDir> {
    text.split_whitespace()
        .map(|word| RequiresDir {
            name: SmolStr::new(word.trim_start_matches('+')),
            transitive: word.starts_with('+'),
        })
        .collect()
}

/// A workspace module that `requires` the modules named, `"b +c"` for a plain
/// `b` and a transitive `c`.
pub fn node(name: &str, requires_text: &str) -> ModuleNode {
    ModuleNode {
        name: SmolStr::new(name),
        file: FileId::new(0),
        requires: requires(requires_text),
        exports: Vec::new(),
        provides: Vec::new(),
        descriptors: Vec::new(),
        packages: Vec::new(),
        deprecation: None,
    }
}

/// A JDK module that exports the package of its own name to `targets`, to
/// every module when there are none and not at all for `None`.
pub fn platform(name: &str, requires_text: &str, targets: Option<&[&str]>) -> JdkModule {
    JdkModule {
        name: SmolStr::new(name),
        requires: requires(requires_text),
        exports: targets
            .map(|targets| PackageDir {
                package: SmolStr::new(name),
                targets: targets.iter().map(SmolStr::new).collect(),
            })
            .into_iter()
            .collect(),
        packages: vec![SmolStr::new(name)],
        deprecation: None,
        not_resolved_by_default: false,
    }
}

/// A complete graph containing the given workspace and platform modules.
pub fn graph(modules: Vec<ModuleNode>, jdk_modules: Vec<JdkModule>) -> ModuleGraph {
    ModuleGraph {
        has_named_module: !modules.is_empty(),
        modules: Arc::from(modules),
        jdk_modules: Arc::from(jdk_modules),
    }
}

/// The javac options `args` give.
pub fn options(args: &[&str]) -> JavacOptions {
    let args: Vec<String> = args.iter().map(ToString::to_string).collect();
    JavacOptions::parse(&args)
}

/// The compilation `text` names, `:app/main`.
pub fn compilation_id(text: &str) -> CompilationId {
    let (module, name) = text
        .split_once('/')
        .unwrap_or_else(|| panic!("invalid compilation id: {text}"));
    CompilationId {
        module: SmolStr::new(module),
        name: SmolStr::new(name),
    }
}

/// Records which compilation compiles each of `files` and what each
/// compilation compiles against; `tests` names those that compile tests.
pub fn compile(
    project: &mut Project,
    files: &[(&str, &str)],
    compilations: &[(&str, Compilation)],
    tests: &[&str],
) -> FileCompilations {
    let by_file = files
        .iter()
        .map(|(path, id)| (file_id(project, path), compilation_id(id)))
        .collect();
    let compilations = compilations
        .iter()
        .map(|(id, compilation)| (compilation_id(id), compilation.clone()))
        .collect();
    let tests: BTreeSet<_> = tests.iter().map(|id| compilation_id(id)).collect();
    let table = FileCompilations::builder(by_file, compilations)
        .tests(tests)
        .new(project.db.db());
    project.db.db_mut().set_file_compilations(table);
    table
}

/// A compilation that sees the declarations of `on`.
pub fn depends(on: &[&str]) -> Compilation {
    Compilation {
        depends_on: on.iter().map(|id| compilation_id(id)).collect(),
        ..Compilation::default()
    }
}

/// The workspace file ID of the fixture path.
pub fn file_id(project: &Project, path: &str) -> FileId {
    project.file(path).file_id(project.db.db())
}

/// Assigns each of `files` to a build module, and to each build module with
/// stated dependencies those `dependencies` list.
pub fn assign(
    project: &mut Project,
    files: &[(&str, &str)],
    dependencies: &[(&str, &[&str])],
) -> ModuleAssignments {
    let by_file = files
        .iter()
        .map(|(path, module)| (file_id(project, path), SmolStr::new(module)))
        .collect();
    let dependencies: BTreeMap<_, _> = dependencies
        .iter()
        .map(|(module, on)| (SmolStr::new(module), on.iter().map(SmolStr::new).collect()))
        .collect();
    let assignments = ModuleAssignments::new(project.db.db(), by_file, dependencies);
    project.db.db_mut().set_module_assignments(assignments);
    assignments
}

/// The queries a database executed since the last read.
pub struct QueryLog(Arc<Mutex<Option<Vec<String>>>>);

impl QueryLog {
    /// An empty database and the log of its queries.
    pub fn database() -> (TestDb, Self) {
        let events = Arc::new(Mutex::new(Some(Vec::new())));
        (TestDb::with_logs(Arc::clone(&events)), Self(events))
    }

    /// How often each of `queries` ran since the last call, which this one
    /// forgets.
    pub fn runs<const N: usize>(&self, queries: [&str; N]) -> [usize; N] {
        let events = self.0.lock().replace(Vec::new()).unwrap_or_default();
        queries.map(|query| {
            let call = format!(" {query}(");
            events.iter().filter(|event| event.contains(&call)).count()
        })
    }
}

/// A sequence of numbers `seed` decides, for graphs a test generates.
pub struct Numbers(u64);

impl Numbers {
    /// Starts a deterministic sequence at `seed`.
    pub fn new(seed: u64) -> Self {
        Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// The next number below `bound`.
    pub fn below(&mut self, bound: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 >> 16) as usize % bound
    }
}

/// A patch-module placement.
pub fn patch(module: &str) -> vlie_salsa::ModulePlacement {
    vlie_salsa::ModulePlacement::Patch {
        name: SmolStr::new(module),
    }
}

/// A source-path module placement.
pub fn on_source_path(module: &str, root: &str) -> vlie_salsa::ModulePlacement {
    vlie_salsa::ModulePlacement::SourcePath {
        name: SmolStr::new(module),
        root: SmolStr::new(root),
    }
}

/// The modules owning the logical workspace paths.
pub fn modules<const N: usize>(project: &Project, paths: [&str; N]) -> [Option<String>; N] {
    paths.map(|path| {
        vlie_jpms::file_module(project.db.db(), project.file(path)).map(|name| name.to_string())
    })
}

/// Owned module names for an assertion.
pub fn named(names: &[Option<&str>]) -> Vec<Option<String>> {
    names.iter().map(|name| name.map(str::to_string)).collect()
}

use super::archives::{Archives, ClassFile, ModuleInfo};
/// An explicit module descriptor with no extra directives.
pub fn module(name: &str) -> ModuleInfo<'_> {
    ModuleInfo {
        name,
        ..ModuleInfo::default()
    }
}

/// A JDK and module path of explicit and automatic modules for readability tests.
/// The JDK and a module path of `lib`, which requires `dep` transitively,
/// `other`, which exports `dep`'s package too, and the automatic `auto`.
pub fn path_archives() -> Archives {
    let api: &[(&str, &[&str])] = &[("dep.api", &[])];
    let lib = ModuleInfo {
        requires: &[("dep", true)],
        ..module("lib")
    };
    let class = [ClassFile::class("dep/api/D")];
    Archives::new()
        .standard_jdk()
        .jar("lib.jar", Some(lib), &[])
        .jar(
            "dep.jar",
            Some(ModuleInfo {
                exports: api,
                ..module("dep")
            }),
            &class,
        )
        .jar(
            "other.jar",
            Some(ModuleInfo {
                exports: api,
                ..module("other")
            }),
            &class,
        )
        .jar("auto.jar", None, &[])
}

/// Module-path arguments for `path_archives`.
pub const MODULE_PATH: &str = "{lib}/lib.jar:{lib}/dep.jar:{lib}/other.jar:{lib}/auto.jar";

/// A project and the log of its database queries.
pub fn logged(files: &[(&str, &str)]) -> (Project, QueryLog) {
    let (db, log) = QueryLog::database();
    (Project::in_database(db, files), log)
}

/// Replaces a fixture file text.
/// Replaces the text of the file at `path`.
pub fn edit(project: &mut Project, path: &str, text: &str) {
    let file = project.file(path);
    project.db.set_file_text(file, text);
}

/// Replaces a fixture classpath pool.
/// Puts `pool` on the class path of a project that has one.
pub fn repool(project: &mut Project, pool: Vec<vlie_salsa::JarEntry>) {
    let classpath = project
        .db
        .db()
        .classpath()
        .unwrap_or_else(|| panic!("fixture has no classpath"));
    classpath.set_jars(project.db.db_mut()).to(Arc::from(pool));
}

/// A chain of module requirements with one unrelated branch.
pub const CHAIN: [(&str, &str); 9] = [
    ("a/module-info.java", "module a { requires b; }\n"),
    (
        "a/pa/A.java",
        "package pa;\nimport pb.B;\nclass A { B b; }\n",
    ),
    (
        "b/module-info.java",
        "module b { requires transitive c; exports pb; }\n",
    ),
    ("b/pb/B.java", "package pb;\npublic class B {}\n"),
    ("c/module-info.java", "module c { exports pc; }\n"),
    ("c/pc/C.java", "package pc;\npublic class C {}\n"),
    ("u/module-info.java", "module u { requires v; }\n"),
    ("u/pu/U.java", "package pu;\nclass U {}\n"),
    ("v/module-info.java", "module v {}\n"),
];
