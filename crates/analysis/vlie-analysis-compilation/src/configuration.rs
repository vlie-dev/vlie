// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Positionless advisories about the workspace's installed classpath.

use std::collections::{BTreeMap, BTreeSet};

use smol_str::SmolStr;
use vlie_core::Language;
use vlie_diagnostics::{Diagnostic, DiagnosticKind, Severity};
use vlie_salsa::{CheckedFiles, CompilationId, Db};

use crate::CompilationDiagnostic;

/// Configuration advisories derived from workspace membership and installed archives.
#[salsa::tracked(returns(clone))]
pub fn configuration_diagnostics(db: &dyn Db) -> Vec<CompilationDiagnostic> {
    let mut out = Vec::new();
    incomplete_classpath(db, &mut out);
    let kind = DiagnosticKind::MissingPlatformLibrary;
    if let Some(severity) =
        vlie_salsa::compilation_level_by(db, CheckedFiles::Workspace, kind, || true)
    {
        missing_platform(db, severity, &mut out);
    }
    out
}

fn incomplete_classpath(db: &dyn Db, out: &mut Vec<CompilationDiagnostic>) {
    let (Some(workspace), Some(completeness), Some(_)) =
        (db.workspace(), db.classpath_completeness(), db.classpath())
    else {
        return;
    };
    let kind = DiagnosticKind::IncompleteClasspath;
    let mut checked = false;
    // The incomplete files of each root, and the most severe level one of
    // them gives the finding.
    let mut roots = BTreeMap::<SmolStr, (Severity, BTreeSet<SmolStr>)>::new();
    for &id in workspace.files(db).iter() {
        let Some(file) = db.lookup_file(id) else {
            continue;
        };
        let path = file.path(db);
        let root = db
            .module_assignments()
            .and_then(|ma| {
                ma.workspace_roots(db)
                    .iter()
                    .filter(|root| vlie_core::below_logical_root(path, root).is_some())
                    .max_by_key(|root| root.len())
                    .cloned()
            })
            .unwrap_or_else(|| SmolStr::new("."));
        let files = CheckedFiles::Files(std::slice::from_ref(&id));
        let Some(level) = vlie_salsa::compilation_level_by(db, files, kind, || true) else {
            continue;
        };
        checked = true;
        if completeness.is_incomplete(db, id) {
            let (severity, files) = roots.entry(root).or_insert((level, BTreeSet::new()));
            *severity = level.min(*severity);
            files.insert(path.clone());
        }
    }
    if checked {
        vlie_runtime::counters::record_check(kind);
    }
    for (root, (severity, files)) in roots {
        out.push(CompilationDiagnostic::new(
            descriptor_module(db, &root),
            Diagnostic::of_compilation(
                DiagnosticKind::IncompleteClasspath,
                [root, smol_str::format_smolstr!("{}", files.len())],
            ),
            severity,
        ));
    }
}

fn missing_platform(db: &dyn Db, severity: Severity, out: &mut Vec<CompilationDiagnostic>) {
    // Bootstrap installs both inputs, including an empty archive pool if no
    // platform is found. Synthetic databases without a workspace classpath
    // configuration have no installation to diagnose.
    let (Some(workspace), Some(_), Some(classpath)) =
        (db.workspace(), db.classpath_completeness(), db.classpath())
    else {
        return;
    };
    vlie_runtime::counters::record_check(DiagnosticKind::MissingPlatformLibrary);
    let mut compilations = BTreeMap::<Option<CompilationId>, bool>::new();
    for &id in workspace.files(db).iter() {
        let Some(file) = db.lookup_file(id) else {
            continue;
        };
        let kotlin = matches!(file.language(db), Language::Kotlin | Language::KotlinScript);
        let compilation = db
            .file_compilations()
            .and_then(|fc| fc.compilation_of(db, id));
        *compilations.entry(compilation).or_default() |= kotlin;
    }
    let mut missing_jdk = false;
    let mut missing_stdlib = false;
    for (id, kotlin) in compilations {
        let compilation = id
            .as_ref()
            .and_then(|id| db.file_compilations()?.compilations(db).get(id));
        let view = id.map_or(vlie_declaration_index::ClassViewKey::POOL, |id| {
            if kotlin {
                vlie_declaration_index::ClassViewKey::of_kotlin_compilation(db, id)
            } else {
                vlie_declaration_index::ClassViewKey::of_compilation(db, id)
            }
        });
        if !missing_jdk && compilation.is_none_or(|c| c.target_platform.uses_jvm()) {
            missing_jdk = !vlie_declaration_index::archives_in(db, view)
                .into_iter()
                .filter_map(|index| classpath.jars(db).get(index as usize))
                .any(|entry| entry.jdk_platform);
        }
        // Unit identifies the stdlib independently of the archive's file name.
        if kotlin && !missing_stdlib {
            missing_stdlib = vlie_declaration_index::class_copy_named(db, view, "kotlin.Unit").is_none();
        }
    }
    let missing = match (missing_jdk, missing_stdlib) {
        (true, true) => "JDK and Kotlin stdlib",
        (true, false) => "JDK",
        (false, true) => "Kotlin stdlib",
        (false, false) => return,
    };
    // One workspace configuration cause can affect every compilation. Use
    // the root descriptor when the workspace has one root; a multi-root
    // workspace has no single descriptor owning the shared fault.
    let root = db.module_assignments().and_then(|ma| {
        let roots = ma.workspace_roots(db);
        (roots.len() == 1).then(|| roots.first()).flatten()
    });
    let label = root.cloned().unwrap_or_else(|| SmolStr::new("default"));
    out.push(CompilationDiagnostic::new(
        root.and_then(|root| descriptor_module(db, root)),
        Diagnostic::of_compilation(
            DiagnosticKind::MissingPlatformLibrary,
            [label, SmolStr::new(missing)],
        ),
        severity,
    ));
}

fn descriptor_module(db: &dyn Db, root: &SmolStr) -> Option<SmolStr> {
    let descriptors = db.compiler_options()?.descriptors(db);
    if descriptors.contains_key(root) {
        return Some(root.clone());
    }
    let root = vlie_core::path_from_logical(root);
    descriptors
        .iter()
        .find(|(_, descriptor)| {
            descriptor.parent() == Some(root.as_path())
                || **descriptor == root.join(".vlie/project.json")
        })
        .map(|(module, _)| module.clone())
}

#[cfg(test)]
mod tests {
    use salsa::Setter;
    use vlie_salsa::{ClasspathCompleteness, ClasspathInput, ModuleAssignments, TestDb};

    use super::*;

    #[test]
    fn root_counts_follow_membership_and_completeness() {
        let mut fixture = TestDb::new();
        let (_, first) = fixture.add_file_at("/one/A.java", "class A {}", Language::Java);
        let (_, second) = fixture.add_file_at("/two/B.java", "class B {}", Language::Java);
        fixture.seal_workspace();
        let db = fixture.db_mut();
        let modules = ModuleAssignments::new(db, Default::default(), Default::default());
        modules
            .set_workspace_roots(db)
            .to(BTreeSet::from(["/one".into(), "/two".into()]));
        db.set_module_assignments(modules);
        let completeness = ClasspathCompleteness::new(db, BTreeSet::from([first, second]));
        db.set_classpath_completeness(completeness);
        let classpath = ClasspathInput::new(db, Vec::new().into());
        db.set_classpath(classpath);
        let found = configuration_diagnostics(db);
        assert_eq!(found.len(), 3);
        assert_eq!(found[0].diagnostic.args[0], "/one");
        assert_eq!(found[1].diagnostic.args[0], "/two");
        assert_eq!(
            found[2].diagnostic.kind,
            DiagnosticKind::MissingPlatformLibrary
        );
        let off = vlie_salsa::DiagnosticsConfig::new(
            db,
            BTreeSet::from(["J33061".to_owned()]),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        );
        let on = vlie_salsa::DiagnosticsConfig::new(
            db,
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        );
        db.set_diagnostics_configs(vec![("/one".into(), off), ("/two".into(), on)]);
        let found = configuration_diagnostics(db);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].diagnostic.args[0], "/two");
        completeness.set_incomplete(db).to(BTreeSet::from([second]));
        let found = configuration_diagnostics(db);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].diagnostic.args[0], "/two");
    }

    /// Each root's advisory is shown on the descriptor of its own module. On
    /// Windows a root is a logical path with a verbatim prefix, and its
    /// descriptor a native one.
    #[test]
    fn a_root_advisory_names_the_module_of_its_descriptor() {
        let base = if cfg!(windows) { r"\\?\C:" } else { "" };
        let [one, two, off] = ["one", "two", "off"].map(|root| format!("{base}/ws/{root}"));
        let mut fixture = TestDb::new();
        let mut files = BTreeSet::new();
        for root in [&one, &two, &off] {
            for (name, text, language) in [
                ("src/A.java", "class A {}", Language::Java),
                ("src/B.kt", "class B", Language::Kotlin),
            ] {
                files.insert(
                    fixture
                        .add_file_at(&format!("{root}/{name}"), text, language)
                        .1,
                );
            }
        }
        fixture.seal_workspace();
        let db = fixture.db_mut();
        let modules = ModuleAssignments::new(db, Default::default(), Default::default());
        modules
            .set_workspace_roots(db)
            .to([&one, &two, &off].into_iter().map(SmolStr::new).collect());
        db.set_module_assignments(modules);
        let completeness = ClasspathCompleteness::new(db, files);
        db.set_classpath_completeness(completeness);
        let classpath = ClasspathInput::new(db, Vec::new().into());
        db.set_classpath(classpath);
        let descriptor = |root: &str, file: &str| {
            vlie_core::path_from_logical(root).join(vlie_core::path_from_logical(file))
        };
        let options = vlie_salsa::CompilerOptions::new(
            db,
            BTreeMap::new(),
            BTreeMap::new(),
            Default::default(),
            BTreeMap::from([
                ("maven".into(), descriptor(&one, "pom.xml")),
                ("nested".into(), descriptor(&one, "nested/pom.xml")),
                ("synced".into(), descriptor(&two, ".vlie/project.json")),
                ("quiet".into(), descriptor(&off, "pom.xml")),
            ]),
            Default::default(),
        );
        db.set_compiler_options(options);
        let config = |db: &vlie_salsa::VlieDatabase, disabled: &[&str]| {
            vlie_salsa::DiagnosticsConfig::new(
                db,
                disabled.iter().map(|code| (*code).to_owned()).collect(),
                BTreeSet::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                true,
                None,
                None,
            )
        };
        let (on, quiet) = (config(db, &[]), config(db, &["J33061"]));
        db.set_diagnostics_configs(vec![
            (one.as_str().into(), on),
            (two.as_str().into(), on),
            (off.as_str().into(), quiet),
        ]);
        let found: Vec<_> = configuration_diagnostics(db)
            .into_iter()
            .filter(|found| found.diagnostic.kind == DiagnosticKind::IncompleteClasspath)
            .map(|found| (found.module, found.diagnostic.args.to_vec()))
            .collect();
        assert_eq!(
            found,
            [
                (Some("maven".into()), vec![SmolStr::new(&one), "2".into()]),
                (Some("synced".into()), vec![SmolStr::new(&two), "2".into()]),
            ]
        );
    }

    /// A root's incomplete class path has the level of the files that lack
    /// it, and not that of a complete file beside them.
    #[test]
    fn an_incomplete_classpath_has_the_level_of_its_incomplete_files() {
        use std::sync::Arc;
        use vlie_diagnostics::{LevelTable, PathGlobs, PathLints, PathOverride};

        let kind = DiagnosticKind::IncompleteClasspath;
        let globs = |glob: &str| PathGlobs::compile(vec![glob.to_owned()]).unwrap();
        let entry = |glob: &str, level| PathOverride {
            files: globs(glob),
            levels: Arc::new(LevelTable {
                rules: BTreeMap::from([(kind.code().to_owned(), Some(level))]),
                ..LevelTable::default()
            }),
        };
        let mut fixture = TestDb::new();
        let [lacking, _, excluded] = ["/w/a/A.java", "/w/b/B.java", "/w/c/C.java"]
            .map(|path| fixture.add_file_at(path, "class A {}", Language::Java).1);
        fixture.seal_workspace();
        let db = fixture.db_mut();
        let completeness = ClasspathCompleteness::new(db, BTreeSet::from([lacking, excluded]));
        db.set_classpath_completeness(completeness);
        let classpath = ClasspathInput::new(db, Vec::new().into());
        db.set_classpath(classpath);
        let overrides = [
            entry("a/**", Severity::Hint),
            entry("b/**", Severity::Error),
        ];
        let config = vlie_salsa::DiagnosticsConfig::builder(
            BTreeSet::new(),
            BTreeSet::new(),
            BTreeMap::new(),
            BTreeMap::new(),
            true,
            None,
            None,
        )
        .path_lints(PathLints::new(
            "/w".into(),
            "".into(),
            globs("c/**"),
            overrides.into(),
        ))
        .new(db);
        db.set_diagnostics_config(config);
        let found: Vec<_> = configuration_diagnostics(db)
            .into_iter()
            .filter(|found| found.diagnostic.kind == kind)
            .map(|found| (found.diagnostic.args[1].clone(), found.severity))
            .collect();
        assert_eq!(found, [("1".into(), Severity::Hint)]);
    }

    #[test]
    fn platform_faults_follow_archives_and_workspace_membership() {
        let mut fixture = TestDb::new();
        let (_, java) = fixture.add_file_at("A.java", "class A {}", Language::Java);
        let (_, kotlin) = fixture.add_file_at("B.kt", "class B", Language::Kotlin);
        fixture.seal_workspace();
        let db = fixture.db_mut();
        let completeness = ClasspathCompleteness::new(db, BTreeSet::new());
        db.set_classpath_completeness(completeness);
        let classpath = ClasspathInput::new(db, Vec::new().into());
        db.set_classpath(classpath);
        let findings = configuration_diagnostics(db);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].diagnostic.args[1], "JDK and Kotlin stdlib");
        let compilation = CompilationId {
            module: "app".into(),
            name: "commonMain".into(),
        };
        let comp = vlie_salsa::Compilation {
            target_platform: vlie_core::TargetPlatform::Common,
            ..Default::default()
        };
        let compilation_input = vlie_salsa::FileCompilations::builder(
            BTreeMap::from([(kotlin, compilation.clone())]),
            BTreeMap::from([(compilation, comp)]),
        )
        .new(db);
        db.set_file_compilations(compilation_input);
        let workspace = db.workspace().unwrap();
        workspace.set_files(db).to(vec![kotlin].into());
        let findings = configuration_diagnostics(db);
        assert_eq!(findings.len(), 1);
        assert_eq!(findings[0].diagnostic.args[1], "Kotlin stdlib");
        workspace.set_files(db).to(vec![java].into());
        assert_eq!(configuration_diagnostics(db)[0].diagnostic.args[1], "JDK");
        classpath
            .set_jars(db)
            .to(vec![vlie_salsa::JarEntry::jdk_companion(
                "fake.jar".into(),
                [1; 16],
            )]
            .into());
        assert!(configuration_diagnostics(db).is_empty());
    }
}
