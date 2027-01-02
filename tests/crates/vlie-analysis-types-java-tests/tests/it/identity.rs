// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_types_java::identity::RequiresIdentityTypeCheck;
use vlie_diagnostics::DiagnosticKind::ValueBasedWhereIdentityExpected;

use crate::{expect, run, selected_text};

const DECLARATIONS: &str = "@jdk.internal.ValueBased class Value {} class Ordinary {} class Ref<@jdk.internal.RequiresIdentity T> {} class Box<T> {}";

#[test]
fn identity_required_type_arguments_report_only_resolved_value_based_classes() {
    let source = format!(
        "{DECLARATIONS} class C {{ Ref<Value> value; Ref<Ordinary> ordinary; Ref<Missing> missing; Box<Value> box; }}"
    );
    let found = run(RequiresIdentityTypeCheck, &source);
    assert_eq!(found.len(), 1, "{found:?}");
    assert_eq!(found[0].kind, ValueBasedWhereIdentityExpected);
    assert_eq!(found[0].args[0], "Value");
    assert_eq!(selected_text(&source, &found[0]), "Ref<Value>");
}

#[test]
fn nested_type_arguments_and_arrays_are_walked() {
    let source = format!(
        "{DECLARATIONS} class C {{ Box<Ref<Value>> list; Ref<Value>[] array; Ref<Value[]> arrayOfValues; Ref<?> wildcard; }}"
    );
    expect(
        RequiresIdentityTypeCheck,
        &source,
        &[
            ValueBasedWhereIdentityExpected,
            ValueBasedWhereIdentityExpected,
        ],
    );
}

#[test]
fn variable_declarations_preserve_diagnostic_multiplicity() {
    let source = format!(
        "{DECLARATIONS} class C {{ Ref<Value> a,b; Ref<Value> m(Ref<Value> p) {{ Ref<Value> local = null; return null; }} }}"
    );
    expect(
        RequiresIdentityTypeCheck,
        &source,
        &[ValueBasedWhereIdentityExpected; 5],
    );
}

#[test]
fn type_parameter_bounds_and_supertypes_are_checked() {
    let source =
        format!("{DECLARATIONS} class C<T extends Ref<Value>> extends Box<Ref<Value>> {{}} ");
    expect(
        RequiresIdentityTypeCheck,
        &source,
        &[ValueBasedWhereIdentityExpected; 2],
    );
    let source = format!("{DECLARATIONS} class C<T extends Box<T>> {{}} ");
    expect(RequiresIdentityTypeCheck, &source, &[]);
}

#[test]
fn explicit_object_creation_is_checked_but_diamond_is_left_to_inference() {
    let source = format!(
        "{DECLARATIONS} class C {{ Object x = new Ref<Value>(); Object y = new Ref<>(); }}"
    );
    expect(
        RequiresIdentityTypeCheck,
        &source,
        &[ValueBasedWhereIdentityExpected],
    );
}

#[test]
fn written_cast_binding_pattern_and_enhanced_loop_types_are_checked() {
    let source = format!(
        "{DECLARATIONS} class C {{ void cast(Object o) {{ Object a = (Ref<Value>) o; if (o instanceof Ref<Value> r) {{}} }} void loop(Ref<Value>[] arr) {{ for (Ref<Value> item : arr) {{}} }} }}"
    );
    let found = run(RequiresIdentityTypeCheck, &source);
    crate::assert_kinds(&found, &[ValueBasedWhereIdentityExpected; 4], &source);
    assert!(found.iter().all(|finding| finding.args[0] == "Value"));
}

#[test]
fn record_components_and_compact_constructor_parameters_preserve_counts() {
    let source = format!(
        "{DECLARATIONS} record Plain(Ref<Value> ref) {{}} record Compact(Ref<Value> ref) {{ Compact {{}} }}"
    );
    let found = run(RequiresIdentityTypeCheck, &source);
    crate::assert_kinds(&found, &[ValueBasedWhereIdentityExpected; 3], &source);
    assert_eq!(found[1].range, found[2].range);
    assert_ne!(found[0].range, found[1].range);
}

#[test]
fn identity_warning_checks_nested_owner_type_arguments() {
    let source = format!(
        "{DECLARATIONS} class Outer<@jdk.internal.RequiresIdentity T> {{ class Inner<U> {{}} }} class C {{ Outer<Value>.Inner<Ordinary> bad; Outer<Ordinary>.Inner<Value> good; }}"
    );
    let found = run(RequiresIdentityTypeCheck, &source);
    crate::assert_kinds(&found, &[ValueBasedWhereIdentityExpected], &source);
    assert_eq!(
        selected_text(&source, &found[0]),
        "Outer<Value>.Inner<Ordinary>"
    );
}

#[test]
fn type_variable_bounds_are_followed_without_treating_the_variable_as_a_value_class() {
    let source = format!("{DECLARATIONS} class C<T extends Ref<Value>> {{ T value; }}");
    let found = run(RequiresIdentityTypeCheck, &source);
    crate::assert_kinds(&found, &[ValueBasedWhereIdentityExpected; 2], &source);
    assert_eq!(selected_text(&source, &found[0]), "T");
    assert_eq!(selected_text(&source, &found[1]), "T");
    let source = format!("{DECLARATIONS} class C<T extends Value> {{ Ref<T> t; }}");
    expect(RequiresIdentityTypeCheck, &source, &[]);
}

#[test]
fn identity_annotation_binding_can_change_without_editing_the_use_site() {
    let mut db = crate::database();
    let (value, _) = db.add_java("@jdk.internal.ValueBased class Value {} ");
    db.add_java("class Ref<@jdk.internal.RequiresIdentity T> {} ");
    let source = "class C { Ref<Value> value; }";
    let (file, _) = db.add_java(source);
    let initial = crate::check_file(
        &mut db,
        file,
        RequiresIdentityTypeCheck,
        &[ValueBasedWhereIdentityExpected],
    );
    crate::assert_kinds(&initial, &[ValueBasedWhereIdentityExpected], source);
    db.set_file_text(value, "class Value {}");
    assert!(
        crate::check_file(
            &mut db,
            file,
            RequiresIdentityTypeCheck,
            &[ValueBasedWhereIdentityExpected]
        )
        .is_empty()
    );
}

#[test]
fn identity_marker_names_that_resolve_to_user_annotations_do_not_enable_identity_rules() {
    let source = "@interface ValueBased {} @interface RequiresIdentity {} @ValueBased class Value {} class Ref<@RequiresIdentity T> {} class C { Ref<Value> value; }";
    expect(RequiresIdentityTypeCheck, source, &[]);
}

#[test]
fn binary_value_based_marker_is_read_from_classfile_annotations() {
    use vlie_test_mocks::{ClassFileSpec, class_file_bytes, install_class_archive};

    let value = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Value",
        annotations: &["Ljdk/internal/ValueBased;"],
        ..Default::default()
    });
    let ordinary = class_file_bytes(&ClassFileSpec {
        internal_name: "p/Ordinary",
        ..Default::default()
    });
    let mut db = crate::database();
    install_class_archive(
        &mut db,
        "value-based",
        &[("p/Value.class", &value), ("p/Ordinary.class", &ordinary)],
    );
    let source = "class Ref<@jdk.internal.RequiresIdentity T> {} class C { Ref<p.Value> value; Ref<p.Ordinary> ordinary; }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(
        &mut db,
        file,
        RequiresIdentityTypeCheck,
        &[ValueBasedWhereIdentityExpected],
    );
    crate::assert_kinds(&found, &[ValueBasedWhereIdentityExpected], source);
    assert_eq!(selected_text(source, &found[0]), "Ref<p.Value>");
    assert_eq!(found[0].args[0], "p.Value");
}

#[test]
fn call_constructor_and_method_reference_type_arguments_and_anonymous_creations_are_checked() {
    let source = format!(
        "{DECLARATIONS} class C {{ <U> void generic() {{}} static <U> void staticGeneric() {{}} <U> C() {{}} void test(Object o) {{ this.<Ref<Value>>generic(); Runnable r = C::<Ref<Value>>staticGeneric; Object made = new <Ref<Value>>C(); Object anon = new Ref<Value>() {{}}; boolean nonBinding = o instanceof Ref<Value>; }} }}"
    );
    let found = run(RequiresIdentityTypeCheck, &source);
    // 1 on `this.<Ref<Value>>generic()`, 1 on `C::<Ref<Value>>staticGeneric`,
    // 1 on `new <Ref<Value>>C()`, and 2 on anonymous `new Ref<Value>() {}`; 0 on bare `instanceof`.
    crate::assert_kinds(&found, &[ValueBasedWhereIdentityExpected; 5], &source);
    assert!(found.iter().all(|d| d.args[0] == "Value"));
    assert_eq!(found[3].range, found[4].range);
}

#[test]
fn wildcard_bounds_intersection_type_parameters_and_method_type_parameters_are_checked() {
    let source = format!(
        "{DECLARATIONS} interface Contract<T> {{}} class C<T extends Ordinary & Contract<Ref<Value>>> {{ Box<? extends Ref<Value>> upper; Box<? super Ref<Value>> lower; Ref<? extends Value> exemptWildcard; <M extends Ref<Value>> void method() {{}} }} "
    );
    let found = run(RequiresIdentityTypeCheck, &source);
    crate::assert_kinds(&found, &[ValueBasedWhereIdentityExpected; 4], &source);
    assert_eq!(selected_text(&source, &found[0]), "Contract<Ref<Value>>");
    assert_eq!(
        selected_text(&source, &found[1]),
        "Box<? extends Ref<Value>>"
    );
    assert_eq!(selected_text(&source, &found[2]), "Box<? super Ref<Value>>");
    assert_eq!(selected_text(&source, &found[3]), "M");
}

#[test]
fn mutual_type_variable_cycles_unbounded_variables_and_package_qualified_owners_terminate() {
    let mut db = crate::database();
    db.add_file_at(
        "p/Defs.java",
        "package p; @jdk.internal.ValueBased public class Value {} public class Ref<@jdk.internal.RequiresIdentity T> {} public interface Marker<T> {}",
        vlie_salsa::Language::Java,
    );
    let source = "class C<T extends U, U extends T, Plain, Multi extends Object & p.Marker<Object>> { T a; U b; Plain c; Multi d; p.Ref<p.Value> qualified; }";
    let (file, _) = db.add_java(source);
    let found = crate::check_file(
        &mut db,
        file,
        RequiresIdentityTypeCheck,
        &[ValueBasedWhereIdentityExpected],
    );
    crate::assert_kinds(&found, &[ValueBasedWhereIdentityExpected], source);
    assert_eq!(selected_text(source, &found[0]), "p.Ref<p.Value>");
    assert_eq!(found[0].args[0], "p.Value");
}

#[test]
fn declaration_suppression_offsets_point_to_enclosing_scope_while_expressions_use_own_range() {
    let source = format!(
        "{DECLARATIONS} class C extends Box<Ref<Value>> {{ @SuppressWarnings(\"identity\") Ref<Value> field; @SuppressWarnings(\"identity\") Ref<Value> m(@SuppressWarnings(\"identity\") Ref<Value> param) {{ @SuppressWarnings(\"identity\") Ref<Value> local = (Ref<Value>) null; return local; }} }}"
    );
    let found = run(RequiresIdentityTypeCheck, &source);
    crate::assert_kinds(&found, &[ValueBasedWhereIdentityExpected; 6], &source);
    // Supertype in class header and cast expression use their own range start.
    assert_eq!(found[0].suppression_offset(), found[0].range.start());
    assert_eq!(found[5].suppression_offset(), found[5].range.start());
    // Field, return type, parameter, and local declaration types resolve suppression in the enclosing scope.
    for (diag, marker) in [
        (
            &found[1],
            "@SuppressWarnings(\"identity\") Ref<Value> field",
        ),
        (&found[2], "@SuppressWarnings(\"identity\") Ref<Value> m("),
        (
            &found[3],
            "@SuppressWarnings(\"identity\") Ref<Value> param",
        ),
        (
            &found[4],
            "@SuppressWarnings(\"identity\") Ref<Value> local",
        ),
    ] {
        let decl_start = source.find(marker).unwrap();
        assert!(
            usize::from(diag.suppression_offset()) < decl_start,
            "expected enclosing suppression offset < {decl_start}, got {:?} for {marker}",
            diag.suppression_offset()
        );
    }
}

#[test]
fn identity_lint_flag_disabled_visitor_and_malformed_record_or_creation_recover() {
    use std::sync::Arc;
    use vlie_analysis_semantic_context::semantic::SemanticCheck;
    use vlie_salsa::{CompilerOptions, JavacOptions};

    assert_eq!(
        RequiresIdentityTypeCheck.name(),
        "RequiresIdentityTypeCheck"
    );
    assert_eq!(
        RequiresIdentityTypeCheck.codes(),
        &[ValueBasedWhereIdentityExpected]
    );

    let mut db = crate::database();
    let source = format!("{DECLARATIONS} class C {{ Ref<Value> field; }}");
    let (file, _) = db.add_java(&source);
    let disable = CompilerOptions::new(
        db.db(),
        Default::default(),
        Default::default(),
        Arc::new(JavacOptions::parse(&["-Xlint:-identity".into()])),
        Default::default(),
        Arc::default(),
    );
    db.db_mut().set_compiler_options(disable);
    crate::check_disabled_visitor(&mut db, file, &RequiresIdentityTypeCheck);
    assert!(crate::check_file(&mut db, file, RequiresIdentityTypeCheck, &[]).is_empty());

    // Malformed record without component list and creation without class type recover without panicking.
    expect(
        RequiresIdentityTypeCheck,
        &format!("{DECLARATIONS} record Broken {{}} class C {{ Object x = new (); }}"),
        &[],
    );
}
