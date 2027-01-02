// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What a source declaration reads, and that it reads it once. The
//! `declaration_provider_work` target bounds the same work by allocations.

use std::fmt::Write as _;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use vlie_item_tree::item_tree::Item;
use vlie_item_tree::queries::{file_header, item_tree};
use vlie_salsa::TestDb;

use vlie_declaration_index::decl_provider::{
    KotlinApiAvailability, SinceKotlinVersion, source_property_api_availability,
};

/// The availability of the first property of `text`, and how often that read
/// computed a file header. The header is computed before it when `memoized`.
fn header_reads(text: &str, memoized: bool) -> (KotlinApiAvailability, usize) {
    let executions = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&executions);
    let mut fixture = TestDb::with_event_hook(move |event| {
        if matches!(event.kind, salsa::EventKind::WillExecute { .. })
            && format!("{:?}", event.kind).contains("file_header")
        {
            counter.fetch_add(1, Ordering::Relaxed);
        }
    });
    let (source, file) = fixture.add_kotlin(text);
    fixture.seal_workspace();
    let db = fixture.db();
    let Some(Item::Property(property)) = item_tree(db, source).items.first() else {
        panic!("expected top-level property");
    };
    if memoized {
        file_header(db, source);
    }
    let before = executions.load(Ordering::Relaxed);
    assert_eq!(
        before,
        usize::from(memoized),
        "the item tree reads no header"
    );
    let found =
        source_property_api_availability(db, file, &property.annotations, &property.accessors);
    (found, executions.load(Ordering::Relaxed) - before)
}

#[test]
fn kotlin_api_availability_reads_header_once_for_many_annotations() {
    let mut src = String::from("package p\n");
    for i in 0..40 {
        let _ = writeln!(src, "import dep.pkg{i}.Type{i}");
    }
    src.push_str("import kotlin.SinceKotlin as Since\n");
    for i in 0..32 {
        let _ = writeln!(src, "@Ann{i}");
    }
    src.push_str("@Since(\"2.1\")\n@get:Since(\"2.2\")\nval value: Int = 1\n");
    let expected = KotlinApiAvailability {
        property: Some(SinceKotlinVersion::new(2, 1, 0)),
        getter: Some(SinceKotlinVersion::new(2, 2, 0)),
        ..KotlinApiAvailability::ALWAYS
    };
    assert_eq!(header_reads(&src, true), (expected, 0));
    assert_eq!(header_reads(&src, false), (expected, 1));

    // A qualified annotation needs no import, so it reads no header.
    let since = KotlinApiAvailability {
        property: Some(SinceKotlinVersion::new(2, 1, 0)),
        ..KotlinApiAvailability::ALWAYS
    };
    let qualified = "@kotlin.SinceKotlin(\"2.1\")\nval qualified: Int = 1\n";
    assert_eq!(header_reads(qualified, false), (since, 0));
    let simple = "@SinceKotlin(\"2.1\")\nval simple: Int = 1\n";
    assert_eq!(header_reads(simple, false).0, since);
    assert!(header_reads(simple, false).1 > 0);
}

#[test]
fn source_type_param_bound_vars_are_read_from_one_table() {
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

    assert!(decl.type_param_bound_vars(db, 0).is_empty());
    for i in 1..P {
        let vars = decl.type_param_bound_vars(db, i);
        assert_eq!(&*vars, &[(i - 1) as u16]);
        assert!(Arc::ptr_eq(&vars, &decl.type_param_bound_vars(db, i)));
    }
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
