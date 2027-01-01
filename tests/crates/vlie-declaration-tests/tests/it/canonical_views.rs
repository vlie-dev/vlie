// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use std::collections::BTreeMap;
use std::sync::Arc;

use vlie_salsa::{Compilation, FileCompilations, TestDb};

use vlie_declaration_index::ClassViewKey;
use vlie_salsa::CompilationId;

/// A source-path file, of its module and of no compilation, looks names
/// up as the `main` view it reads through, so neither sees a class only
/// `test` compiles (SPC-0600).
#[test]
fn a_file_outside_every_compilation_sees_as_its_modules_main() {
    let mut fixture = TestDb::new();
    let (_, shared) = fixture.add_java("package p; public class Shared {}");
    let (_, only) = fixture.add_java("package p; public class TestOnly {}");
    let (_, path) = fixture.add_java("package p; class OnPath {}");
    fixture.seal_workspace();
    let module = |name: &str| CompilationId {
        module: "m".into(),
        name: name.into(),
    };
    let assignments = vlie_salsa::ModuleAssignments::new(
        fixture.db(),
        [shared, only, path].map(|file| (file, "m".into())).into(),
        BTreeMap::new(),
    );
    fixture.db_mut().set_module_assignments(assignments);
    let compilation = |depends_on| Compilation {
        archives: None,
        depends_on,
        platform: None,
        patches: Arc::default(),
        ..Compilation::default()
    };
    let compilations = FileCompilations::new(
        fixture.db(),
        BTreeMap::from([(shared, module("main")), (only, module("test"))]),
        BTreeMap::from([
            (module("main"), compilation(Vec::new())),
            (module("test"), compilation(vec![module("main")])),
        ]),
    );
    fixture.db_mut().set_file_compilations(compilations);
    let db = fixture.db();
    let view = ClassViewKey::of_file(db, path);
    assert_eq!(view.compilation(db), Some(&module("main")));
    let index = vlie_declaration_index::ScopedTypeIndex::new(db, path);
    for (class, visible) in [("Shared", true), ("TestOnly", false), ("OnPath", true)] {
        let from = vlie_declaration_index::resolve_type_id_from(db, path, "p", class);
        assert_eq!(from.is_some(), visible, "{class}");
        assert_eq!(
            vlie_declaration_index::resolve_type_id_in_view(db, view, "p", class),
            from,
            "{class}"
        );
        let listed = index.types_in_package("p").iter().any(|(n, _)| n == class);
        assert_eq!(listed, visible, "{class}");
    }
    for (declaring, visible) in [(shared, true), (only, false), (path, true)] {
        assert_eq!(vlie_declaration_index::compilation_sees(db, path, declaring), visible);
    }
}

/// A common compilation without `kotlin-stdlib` and a refining platform
/// compilation with it resolve builtins to different origins;
