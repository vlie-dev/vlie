// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! How much a declaration does as its type parameters, annotations and
//! imports grow, by how often it allocates. A binary of its own, because it
//! installs an allocator that counts.

use vlie_test_support as _;

use std::fmt::Write as _;
use std::sync::Arc;

use smol_str::format_smolstr;
use vlie_binary_declarations::kotlin_model::KotlinVisibility;
use vlie_binary_declarations::{ClassStub, KotlinClassInfo, TypeParam, TypeRef as StubRef};
use vlie_declaration_index::decl_provider::{
    KotlinApiAvailability, SinceKotlinVersion, source_property_api_availability,
};
use vlie_declaration_index::{TypeDecl, type_decl, workspace_type_index};
use vlie_item_tree::item_tree::Item;
use vlie_item_tree::queries::{file_header, item_tree};
use vlie_library_index::ClassLocation;
use vlie_salsa::{Db, DeclOrigin, TestDb};
use vlie_test_support::allocations::{CountingAllocator, allocations_in};

#[global_allocator]
static GLOBAL: CountingAllocator = CountingAllocator;

/// `class Chain<T0, T1 : T0, T2 : T1, ...>` in Kotlin source.
fn source_chain(count: usize) -> TestDb {
    let mut text = String::from("package p\nclass Chain<T0");
    for index in 1..count {
        let _ = write!(text, ", T{index} : T{}", index - 1);
    }
    text.push_str(">\n");
    let mut db = TestDb::new();
    db.add_kotlin(&text);
    db.seal_workspace();
    db
}

/// The same class in a class file. Kotlin declares it `internal`, so its
/// Java view is a declaration of its own.
fn class_file_chain(count: usize) -> TypeDecl {
    let mut stub = ClassStub::new("p.Chain".into());
    stub.type_params = (0..count)
        .map(|index| TypeParam {
            name: format_smolstr!("T{index}"),
            bounds: vec![match index.checked_sub(1) {
                Some(before) => StubRef::TypeVariable(format_smolstr!("T{before}")),
                None => StubRef::Single("java.lang.Object".into()),
            }],
        })
        .collect();
    stub.kotlin_info = Some(KotlinClassInfo {
        container: 1,
        visibility: KotlinVisibility::Internal,
        ..KotlinClassInfo::default()
    });
    let location = ClassLocation {
        jar_index: 0,
        class_path: "p/Chain.class".into(),
    };
    TypeDecl::bytecode(Arc::new(stub), DeclOrigin::Bytecode, location)
}

/// Reads the bounds of each parameter of a chain twice and gives the
/// allocations of both passes.
fn chain_work(db: &dyn Db, decl: &TypeDecl, count: usize) -> [usize; 2] {
    [(); 2].map(|()| {
        let (right, allocations) = allocations_in(|| {
            (0..count).all(|index| {
                let bounds = decl.type_param_bound_vars(db, index);
                match index.checked_sub(1) {
                    Some(before) => *bounds == [before as u16],
                    None => bounds.is_empty(),
                }
            })
        });
        assert!(right, "each parameter is bounded by the one before it");
        allocations
    })
}

/// Twice the parameters may take about twice the allocations, where a table
/// built again for each parameter takes four times as many.
fn assert_linear_and_cached([small, large]: [[usize; 2]; 2]) {
    assert!(small[0] > 0, "the first pass builds the table");
    assert!(
        large[0] <= small[0] * 5 / 2,
        "{} then {} allocations",
        small[0],
        large[0]
    );
    assert_eq!(
        (small[1], large[1]),
        (0, 0),
        "the second pass reads the table"
    );
}

#[test]
fn source_parameter_bounds_are_read_once_in_linear_work() {
    assert_linear_and_cached([64, 128].map(|count| {
        let db = source_chain(count);
        let db = db.db();
        let index = workspace_type_index(db);
        let (_, id) = index.types_in_package("p")[0];
        chain_work(db, &type_decl(db, id), count)
    }));
}

#[test]
fn class_file_parameter_bounds_are_read_once_in_linear_work() {
    let db = TestDb::new();
    assert_linear_and_cached(
        [64, 128].map(|count| chain_work(db.db(), &class_file_chain(count), count)),
    );
}

#[test]
fn the_java_view_reads_the_table_of_the_kotlin_view() {
    const COUNT: usize = 64;
    let db = TestDb::new();
    let kotlin = Arc::new(class_file_chain(COUNT));
    chain_work(db.db(), &kotlin, COUNT);
    let java = kotlin.with_jvm_view();
    assert!(!Arc::ptr_eq(&java, &kotlin), "the views differ");
    assert_eq!(chain_work(db.db(), &java, COUNT), [0, 0]);
}

/// The availability of a property behind `imports` imports and `others`
/// annotations of other classes, and the allocations of reading it.
fn availability_work(imports: usize, others: usize, own: &str) -> (KotlinApiAvailability, usize) {
    let mut text = String::from("package p\n");
    for index in 0..imports {
        let _ = writeln!(text, "import dep.pkg{index}.*");
    }
    text.push_str("import kotlin.SinceKotlin as Since\n");
    for index in 0..others {
        let _ = writeln!(text, "@Ann{index}");
    }
    let _ = writeln!(text, "{own}\nvar value: Int = 1");
    let (mut db, source) = TestDb::single_kotlin(&text);
    db.seal_workspace();
    let db = db.db();
    let file = source.file_id(db);
    assert_eq!(file_header(db, source).imports.len(), imports + 1);
    let tree = item_tree(db, source);
    let Some(Item::Property(property)) = tree.items.first() else {
        panic!("a top-level property");
    };
    allocations_in(|| {
        source_property_api_availability(db, file, &property.annotations, &property.accessors)
    })
}

#[test]
fn imports_are_read_once_whatever_the_number_of_annotations() {
    const ALL: &str = "@Since(\"2.1\") @get:Since(\"2.2\") @set:Since(\"2.3\")";
    let expected = KotlinApiAvailability {
        property: Some(SinceKotlinVersion::new(2, 1, 0)),
        getter: Some(SinceKotlinVersion::new(2, 2, 0)),
        setter: Some(SinceKotlinVersion::new(2, 3, 0)),
        hidden_since: None,
    };
    let (one, once) = availability_work(40, 0, ALL);
    let (many, same) = availability_work(40, 32, ALL);
    assert_eq!((one, many), (expected, expected));
    assert_eq!(once, same, "an annotation reads no import again");

    // The count does see the imports, each of which allocates its package.
    let (_, more) = availability_work(80, 0, ALL);
    assert!(more >= once + 40, "{once} then {more} allocations");
    assert!(more <= once * 5 / 2, "{once} then {more} allocations");
}

#[test]
fn a_qualified_annotation_reads_no_import() {
    let (found, allocations) = availability_work(40, 0, "@kotlin.SinceKotlin(\"2.1\")");
    assert_eq!(found.property, Some(SinceKotlinVersion::new(2, 1, 0)));
    assert_eq!(allocations, 0);
}
