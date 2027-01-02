// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Private source declaration complexity probes.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use vlie_item_tree::item_tree::Item;
use vlie_item_tree::queries::{file_header, item_tree};
use vlie_test_mocks::TestDb;

use vlie_declaration_index::decl_provider::kotlin_api;
use vlie_declaration_index::decl_provider::{SinceKotlinVersion, source_property_api_availability};

#[test]
fn kotlin_api_availability_reads_header_once_for_many_annotations() {
    let header_executions = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&header_executions);
    let mut fixture = TestDb::with_event_hook(move |event| {
        if matches!(event.kind, salsa::EventKind::WillExecute { .. })
            && format!("{:?}", event.kind).contains("file_header")
        {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    });

    let mut src = String::from("package p\n");
    for i in 0..40 {
        let _ = writeln!(src, "import dep.pkg{i}.Type{i}");
    }
    src.push_str("import kotlin.SinceKotlin as Since\n");
    for i in 0..32 {
        let _ = writeln!(src, "@Ann{i}");
    }
    src.push_str("@Since(\"2.1\")\n@get:Since(\"2.2\")\nval value: Int = 1\n");

    let (source, file) = fixture.add_kotlin(&src);
    fixture.seal_workspace();
    let db = fixture.db();
    let Some(Item::Property(prop)) = item_tree(db, source).items.first() else {
        panic!("expected top-level property");
    };
    let expected_imports = file_header(db, source).imports.len();

    header_executions.store(0, Ordering::Relaxed);
    kotlin_api::reset_import_visits();
    let avail = source_property_api_availability(db, file, &prop.annotations, &prop.accessors);
    assert_eq!(avail.property, Some(SinceKotlinVersion::new(2, 1, 0)));
    assert_eq!(avail.getter, Some(SinceKotlinVersion::new(2, 2, 0)));
    assert_eq!(
        header_executions.load(Ordering::Relaxed),
        0,
        "file_header is already memoized; availability must not force re-execution"
    );
    assert_eq!(
        kotlin_api::import_visits(),
        expected_imports,
        "availability must inspect each import item exactly once across all annotations"
    );

    // Qualified-only annotations never even load file_header or scan imports.
    let qualified_executions = Arc::new(AtomicUsize::new(0));
    let q_counter = Arc::clone(&qualified_executions);
    let mut q_fixture = TestDb::with_event_hook(move |event| {
        if matches!(event.kind, salsa::EventKind::WillExecute { .. })
            && format!("{:?}", event.kind).contains("file_header")
        {
            q_counter.fetch_add(1, Ordering::Relaxed);
        }
    });
    let (q_source, q_file) =
        q_fixture.add_kotlin("@kotlin.SinceKotlin(\"2.1\")\nval qualified: Int = 1\n");
    q_fixture.seal_workspace();
    let q_db = q_fixture.db();
    let Some(Item::Property(q_prop)) = item_tree(q_db, q_source).items.first() else {
        panic!("expected qualified property");
    };
    qualified_executions.store(0, Ordering::Relaxed);
    kotlin_api::reset_import_visits();
    let q_avail =
        source_property_api_availability(q_db, q_file, &q_prop.annotations, &q_prop.accessors);
    assert_eq!(q_avail.property, Some(SinceKotlinVersion::new(2, 1, 0)));
    assert_eq!(qualified_executions.load(Ordering::Relaxed), 0);
    assert_eq!(kotlin_api::import_visits(), 0);
}

#[test]
fn source_type_param_bound_vars_is_linear_and_cached() {
    const P: usize = 64;
    let mut src = String::from("package p\nclass Chain<");
    for i in 0..P {
        if i > 0 {
            src.push_str(", ");
        }
        let _ = write!(src, "T{i}");
        if i > 0 {
            let _ = write!(src, " : T{}", i - 1);
        }
    }
    src.push_str(">\n");

    let mut fixture = TestDb::new();
    fixture.add_kotlin(&src);
    fixture.seal_workspace();
    let db = fixture.db();
    let decl = decl_for_in(db, "p", "Chain");

    vlie_declaration_index::decl_provider::reset_bound_var_work();
    for i in 0..P {
        let vars = decl.type_param_bound_vars(db, i);
        if i == 0 {
            assert!(vars.is_empty());
        } else {
            assert_eq!(&*vars, &[(i - 1) as u16]);
        }
    }
    let first_pass = vlie_declaration_index::decl_provider::bound_var_work();
    assert!(
        first_pass > 0 && first_pass <= 4 * P,
        "expected linear O(P + B) work <= {}, got {first_pass}",
        4 * P
    );

    vlie_declaration_index::decl_provider::reset_bound_var_work();
    for i in 0..P {
        let vars = decl.type_param_bound_vars(db, i);
        if i == 0 {
            assert!(vars.is_empty());
        } else {
            assert_eq!(&*vars, &[(i - 1) as u16]);
        }
    }
    assert_eq!(
        vlie_declaration_index::decl_provider::bound_var_work(),
        0,
        "second pass must hit the cached table with zero work"
    );
}

/// Looks up the `TypeDecl` for the top-level class named `name` in
/// `package` via the workspace type index.
fn decl_for_in(
    db: &dyn vlie_salsa::Db,
    package: &str,
    name: &str,
) -> Arc<vlie_declaration_index::TypeDecl> {
    let index = vlie_declaration_index::workspace_type_index(db);
    let hits = index.types_in_package(package);
    let (_, type_id) = hits
        .iter()
        .find(|(n, _)| n.as_str() == name)
        .unwrap_or_else(|| panic!("type '{name}' not found in package '{package}'"));
    vlie_declaration_index::type_decl(db, *type_id)
}
