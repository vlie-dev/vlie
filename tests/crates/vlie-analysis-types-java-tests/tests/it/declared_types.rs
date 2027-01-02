// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_types_java::declared_types::DeclaredTypeAdviceCheck;
use vlie_diagnostics::DiagnosticKind::{self, *};

use crate::{assert_kinds, check_file, database, selected_text};

fn advice(kind: DiagnosticKind, declaration: &str, count: usize) {
    let source = format!("import java.util.*; {declaration}");
    let mut db = database();
    let (file, _) = db.add_java(&source);
    let found = check_file(&mut db, file, DeclaredTypeAdviceCheck, &[kind]);
    assert_kinds(&found, &vec![kind; count], &source);
}

#[test]
fn optional_field_and_parameter_advice_uses_declared_type_identity() {
    advice(
        OptionalAsFieldOrParameterType,
        "class C { Optional<C> field; C(Optional<C> arg) {} void m(Optional<C> arg) {} }",
        3,
    );
    advice(
        OptionalAsFieldOrParameterType,
        "class C { Optional<C>[] a; Optional<C> b[]; void m(Optional<C>... arg) {} Optional<C> get() { return null; } }",
        0,
    );
    advice(
        OptionalAsFieldOrParameterType,
        "class Optional<T> {} class C { Optional<C> field; }",
        0,
    );
    advice(
        OptionalAsFieldOrParameterType,
        "interface I { void m(Optional<I> o); } class C implements I { public void m(Optional<I> o) {} }",
        1,
    );
}

#[test]
fn null_return_advice_walks_only_results_of_container_returning_method() {
    for (body, count) in [
        ("return null;", 1),
        ("return (null);", 1),
        ("return (List<C>) null;", 1),
        ("return flag ? null : null;", 2),
        ("return flag ? null : value;", 1),
        ("return value;", 0),
    ] {
        advice(
            ReturnsNullInsteadOfEmpty,
            &format!("class C {{ List<C> m(boolean flag, List<C> value) {{ {body} }} }}"),
            count,
        );
    }
    advice(
        ReturnsNullInsteadOfEmpty,
        "class C { C[] m() { return null; } Map<C,C> n() { return null; } C scalar() { return null; } }",
        2,
    );
    advice(
        ReturnsNullInsteadOfEmpty,
        "@interface Nullable {} class C { @Nullable List<C> m() { return null; } }",
        0,
    );
    advice(
        ReturnsNullInsteadOfEmpty,
        "class C { List<C> m() { class Local { C f() { return null; } } return null; } }",
        1,
    );
}

#[test]
fn switch_and_yield_results_are_checked_for_null() {
    advice(
        ReturnsNullInsteadOfEmpty,
        "class C { List<C> m(int x) { return switch(x) { case 0 -> null; default -> { yield null; } }; } }",
        2,
    );
}

#[test]
fn optional_container_and_nested_optional_rules_are_independent() {
    advice(
        OptionalOfCollection,
        "class C { Optional<List<C>> a; Optional<Map<C,C>> b; Optional<C[]> c; Optional<C> d; }",
        3,
    );
    advice(
        OptionalOfCollection,
        "class C { Optional<Optional<C>> a; List<Optional<C>> b; }",
        0,
    );
    advice(
        NestedOptionalType,
        "class C { Optional<Optional<C>> a; Optional<List<C>> b; Optional<C> c; }",
        1,
    );
    advice(
        OptionalAsCollectionElement,
        "class C { List<Optional<C>> a; Map<C,Optional<C>> b; Optional<Optional<C>> c; }",
        2,
    );
    advice(
        OptionalOfCollection,
        "class C { Object m() { return Optional.<List<C>>empty(); } }",
        1,
    );
}

#[test]
fn collection_static_final_advice_distinguishes_immutable_intent_from_mutation() {
    advice(
        MutableStaticFinalCollection,
        "class C { static final List<C> VALUES = new ArrayList<>(); }",
        1,
    );
    advice(
        MutableStaticFinalCollection,
        "class C { static final List<C> VALUES = new ArrayList<>(); int size() { return VALUES.size(); } }",
        1,
    );
    advice(
        MutableStaticFinalCollection,
        "class C { static final List<C> VALUES = new ArrayList<>(); void put(C v) { VALUES.add(v); } }",
        0,
    );
    advice(
        MutableStaticFinalCollection,
        "class C { static final List<C> VALUES = new ArrayList<>(); List<C> expose() { return VALUES; } }",
        0,
    );
    advice(
        MutableStaticFinalCollection,
        "class C { static List<C> a = new ArrayList<>(); final List<C> b = new ArrayList<>(); static final List<C> c = List.of(); }",
        0,
    );
    advice(
        MutableStaticFinalCollection,
        "interface C { List<C> VALUES = new ArrayList<>(); }",
        1,
    );
}

#[test]
fn disabled_advice_does_not_run_and_enabled_findings_keep_the_type_range() {
    let source = "import java.util.*; class C { Optional<List<C>> field; }";
    let mut db = database();
    let (file, _) = db.add_java(source);
    assert_kinds(
        &check_file(&mut db, file, DeclaredTypeAdviceCheck, &[]),
        &[],
        source,
    );
    let found = check_file(
        &mut db,
        file,
        DeclaredTypeAdviceCheck,
        &[OptionalOfCollection],
    );
    assert_kinds(&found, &[OptionalOfCollection], source);
    assert_eq!(selected_text(source, &found[0]).trim(), "List<C>");
    assert_eq!(found[0].args[0], "collection");
}

#[test]
fn collection_read_only_receiver_contract_covers_every_supported_method() {
    for call in [
        "contains(null)",
        "containsAll(null)",
        "equals(null)",
        "forEach(item -> {})",
        "get(0)",
        "hashCode()",
        "indexOf(null)",
        "isEmpty()",
        "lastIndexOf(null)",
        "size()",
        "stream()",
        "toString()",
    ] {
        let source = format!(
            "class C {{ static final List<C> VALUES = new ArrayList<>(); void read() {{ VALUES.{call}; }} }}"
        );
        advice(MutableStaticFinalCollection, &source, 1);
    }
    for call in [
        "containsKey(null)",
        "containsValue(null)",
        "getOrDefault(null,null)",
    ] {
        let source = format!(
            "class C {{ static final Map<C,C> VALUES = new HashMap<>(); void read() {{ VALUES.{call}; }} }}"
        );
        advice(MutableStaticFinalCollection, &source, 1);
    }
    for call in [
        "clear()",
        "remove(null)",
        "add(null)",
        "addAll(null)",
        "iterator()",
        "listIterator()",
        "subList(0,0)",
        "sort(null)",
        "replaceAll(item -> item)",
    ] {
        let source = format!(
            "class C {{ static final List<C> VALUES = new ArrayList<>(); void mutate() {{ VALUES.{call}; }} }}"
        );
        advice(MutableStaticFinalCollection, &source, 0);
    }
}

#[test]
fn qualified_and_parenthesized_collection_iterables_are_read_only() {
    for iterable in ["VALUES", "C.VALUES", "(VALUES)", "(C.VALUES)"] {
        let source = format!(
            "class C {{ static final List<C> VALUES = new ArrayList<>(); void read() {{ for (C item : {iterable}) {{}} }} }}"
        );
        advice(MutableStaticFinalCollection, &source, 1);
    }
    advice(
        MutableStaticFinalCollection,
        "class C { static final List<C> VALUES = new ArrayList<>(); int read() { return (VALUES).size(); } }",
        1,
    );
    advice(
        MutableStaticFinalCollection,
        "class C { static final List<C> VALUES = new ArrayList<>(); void read() { for (C item : VALUES.subList(0,0)) {} } }",
        0,
    );
    advice(
        MutableStaticFinalCollection,
        "class C { static final List<C> VALUES = new ArrayList<>(); void read() { (C.VALUES).add(null); } }",
        0,
    );
}

#[test]
fn static_final_collection_advice_counts_each_declarator_separately() {
    let source = "import java.util.*; class C { static final List<C> A = new ArrayList<>(), B = new ArrayList<>(); void mutate() { B.add(null); } }";
    let mut db = database();
    let (file, _) = db.add_java(source);
    let found = check_file(
        &mut db,
        file,
        DeclaredTypeAdviceCheck,
        &[MutableStaticFinalCollection],
    );
    assert_kinds(&found, &[MutableStaticFinalCollection], source);
    assert_eq!(found[0].args[0], "A");
    assert_eq!(selected_text(source, &found[0]).trim(), "new ArrayList<>()");
    assert_eq!(
        usize::from(found[0].range.end()),
        source.find("new ArrayList<>()").unwrap() + "new ArrayList<>()".len()
    );
}

#[test]
fn collection_advice_is_conservative_about_escaping_and_anonymous_initializers() {
    advice(
        MutableStaticFinalCollection,
        "class C { static final List<C> VALUES = new ArrayList<>() {}; }",
        0,
    );
    advice(
        MutableStaticFinalCollection,
        "class C { static final List<C> VALUES = new ArrayList<>(); void m(List<C> x) {} void escape() { m(VALUES); } }",
        0,
    );
    advice(
        MutableStaticFinalCollection,
        "class C { static final List<C> VALUES = new ArrayList<>(); void escape() { List<C> VALUES = new ArrayList<>(); VALUES.add(null); } }",
        0,
    );
    advice(
        MutableStaticFinalCollection,
        "class C { static final List<C> ARRAY[] = new List[1]; }",
        0,
    );
}

#[test]
fn collection_advice_recomputes_when_a_read_becomes_a_mutation() {
    let initial = "import java.util.*; class C { static final List<C> VALUES = new ArrayList<>(); void read() { VALUES.size(); } }";
    let mut db = database();
    let (file, _) = db.add_java(initial);
    let finding = check_file(
        &mut db,
        file,
        DeclaredTypeAdviceCheck,
        &[MutableStaticFinalCollection],
    );
    assert_kinds(&finding, &[MutableStaticFinalCollection], initial);
    db.set_file_text(file, "import java.util.*; class C { static final List<C> VALUES = new ArrayList<>(); void mutate() { VALUES.clear(); } }");
    assert!(
        check_file(
            &mut db,
            file,
            DeclaredTypeAdviceCheck,
            &[MutableStaticFinalCollection]
        )
        .is_empty()
    );
    db.set_file_text(file, initial);
    assert_eq!(
        check_file(
            &mut db,
            file,
            DeclaredTypeAdviceCheck,
            &[MutableStaticFinalCollection]
        ),
        finding
    );
}

#[test]
fn nullable_return_type_annotations_and_array_suffixes_control_null_advice() {
    for annotation in ["Nullable", "CheckForNull", "NullableDecl"] {
        let source = format!(
            "@interface {annotation} {{}} class C {{ @{annotation} List<C> read() {{ return null; }} }}"
        );
        advice(ReturnsNullInsteadOfEmpty, &source, 0);
    }
    advice(
        ReturnsNullInsteadOfEmpty,
        "class C { C read()[] { return null; } }",
        1,
    );
    advice(
        ReturnsNullInsteadOfEmpty,
        "@interface Nullable {} class C { C @Nullable [] array() { return null; } }",
        0,
    );
    advice(
        ReturnsNullInsteadOfEmpty,
        "@interface Nullable {} class C { List<@Nullable C> read() { return null; } }",
        1,
    );
}

#[test]
fn unresolved_and_unrelated_collection_type_names_are_not_advised() {
    advice(
        OptionalOfCollection,
        "class List<T> {} class C { Optional<List<C>> unrelated; Optional<Missing> unresolved; }",
        0,
    );
    advice(
        ReturnsNullInsteadOfEmpty,
        "class List<T> {} class C { List<C> read() { return null; } Missing unresolved() { return null; } }",
        0,
    );
    advice(
        OptionalAsCollectionElement,
        "class Box<T> {} class C { Box<Optional<C>> value; }",
        0,
    );
    advice(
        OptionalOfCollection,
        "class Box<T> {} class C { Optional<Box<List<C>>> value; }",
        0,
    );
}

#[test]
fn collection_return_advice_preserves_a_binary_supertype_method_contract() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };

    let parent = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Parent",
        methods: &[ClassMemberSpec {
            name: "items",
            descriptor: "()Ljava/util/List;",
            access_flags: 0x0101,
            ..Default::default()
        }],
        ..Default::default()
    });
    let mut db = database();
    install_class_archive(&mut db, "library-contract", &[("p/Parent.class", &parent)]);
    let source = "import java.util.List; class Child extends p.Parent { public List<Child> items() { return null; } public List<Child> another() { return null; } }";
    let (file, _) = db.add_java(source);
    let found = check_file(
        &mut db,
        file,
        DeclaredTypeAdviceCheck,
        &[ReturnsNullInsteadOfEmpty],
    );
    assert_kinds(&found, &[ReturnsNullInsteadOfEmpty], source);
    assert_eq!(
        usize::from(found[0].range.end()),
        source.rfind("null").unwrap() + 4
    );
}

#[test]
fn optional_parameter_advice_distinguishes_declaration_owners() {
    advice(
        OptionalAsFieldOrParameterType,
        "record R(Optional<R> value) {}",
        0,
    );
    advice(
        OptionalAsFieldOrParameterType,
        "interface Task { void run(Optional<Task> item); } class C { Task task = (Optional<Task> item) -> {}; void f(){ Optional<C> local = null; } }",
        1,
    );
    advice(
        OptionalAsFieldOrParameterType,
        "class A { private void f(Optional<A> item) {} } class C extends A { void f(Optional<A> item) {} }",
        2,
    );
    advice(
        OptionalAsFieldOrParameterType,
        "class A { static void f(Optional<A> item) {} } class C extends A { static void f(Optional<A> item) {} }",
        2,
    );
}

#[test]
fn collection_return_advice_distinguishes_source_override_from_nullable_contract() {
    advice(
        ReturnsNullInsteadOfEmpty,
        "interface Parent { List<Parent> items(); } class Child implements Parent { public List<Parent> items() {return null;} }",
        1,
    );
    advice(
        ReturnsNullInsteadOfEmpty,
        "@interface Nullable {} interface Parent { List<Parent> items(); } class Child implements Parent { @Nullable public List<Parent> items() {return null;} }",
        0,
    );
    advice(
        ReturnsNullInsteadOfEmpty,
        "class C { List<C> items() { class Local { List<C> own() {return null;} } return null; } }",
        2,
    );
}

#[test]
fn optional_collection_advice_revalidates_when_collection_type_argument_changes() {
    let source = "import java.util.*; class C { Optional<List<C>> field; }";
    let mut db = database();
    let (file, _) = db.add_java(source);
    let found = check_file(
        &mut db,
        file,
        DeclaredTypeAdviceCheck,
        &[OptionalOfCollection],
    );
    assert_kinds(&found, &[OptionalOfCollection], source);
    db.set_file_text(file, "import java.util.*; class C { Optional<C> field; }");
    assert!(
        check_file(
            &mut db,
            file,
            DeclaredTypeAdviceCheck,
            &[OptionalOfCollection]
        )
        .is_empty()
    );
    db.set_file_text(file, source);
    assert_eq!(
        check_file(
            &mut db,
            file,
            DeclaredTypeAdviceCheck,
            &[OptionalOfCollection]
        ),
        found
    );
}

#[test]
fn collection_return_advice_revalidates_after_binary_method_contract_changes() {
    use vlie_test_mocks::{
        ClassFileSpec, ClassMemberSpec, class_file_bytes, install_class_archive,
    };
    let mut db = database();
    let source = "import java.util.List; class Child extends p.Parent { public List<Child> items() { return null; } }";
    let (file, _) = db.add_java(source);
    for (name, expected) in [
        ("items", &[][..]),
        ("other", &[ReturnsNullInsteadOfEmpty][..]),
        ("items", &[][..]),
    ] {
        let parent = class_file_bytes(&ClassFileSpec {
            internal_name: "p/Parent",
            methods: &[ClassMemberSpec {
                name,
                descriptor: "()Ljava/util/List;",
                access_flags: 0x0101,
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(
            &mut db,
            "return-contract-edit",
            &[("p/Parent.class", &parent)],
        );
        let found = check_file(
            &mut db,
            file,
            DeclaredTypeAdviceCheck,
            &[ReturnsNullInsteadOfEmpty],
        );
        assert_kinds(&found, expected, source);
        assert!(
            found
                .iter()
                .all(|d| usize::from(d.range.end()) == source.rfind("null").unwrap() + 4)
        );
    }
}

#[test]
fn null_return_advice_revalidates_when_nullable_moves_to_a_type_argument() {
    let source = "import java.util.List; @interface Nullable {} class C { @Nullable List<C> items() { return null; } }";
    let mut db = database();
    let (file, _) = db.add_java(source);
    assert!(
        check_file(
            &mut db,
            file,
            DeclaredTypeAdviceCheck,
            &[ReturnsNullInsteadOfEmpty]
        )
        .is_empty()
    );
    let edited = source.replace("@Nullable List<C>", "List<@Nullable C>");
    db.set_file_text(file, &edited);
    let found = check_file(
        &mut db,
        file,
        DeclaredTypeAdviceCheck,
        &[ReturnsNullInsteadOfEmpty],
    );
    assert_kinds(&found, &[ReturnsNullInsteadOfEmpty], &edited);
    assert_eq!(
        usize::from(found[0].range.end()),
        edited.rfind("null").unwrap() + 4
    );
    db.set_file_text(file, source);
    assert!(
        check_file(
            &mut db,
            file,
            DeclaredTypeAdviceCheck,
            &[ReturnsNullInsteadOfEmpty]
        )
        .is_empty()
    );
}
