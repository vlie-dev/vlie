// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_documentation_java::doc_comment::DocReferenceCheck;
use vlie_analysis_semantic_context::semantic::SemanticCheck;
use vlie_diagnostics::DiagnosticKind as K;
use vlie_salsa::Language;
use vlie_test_mocks::{
    ClassFileSpec, ClassMemberSpec, TestDb, class_file_bytes, install_class_archive,
};

use super::{at, check, enable, findings, fixture, kinds};

#[test]
fn primitive_references_and_unmatched_members_are_reported() {
    let source = "interface A { /** {@link int} {@link #good(int)} {@link #absent} */ int x = 0; void good(int n); }";
    let mut found = findings(source, DocReferenceCheck);
    found.sort_by_key(|diagnostic| diagnostic.range.start());
    assert_eq!(
        kinds(&found),
        [K::UnresolvedDocReference, K::UnresolvedDocReference]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["int", "#absent"]
    );
}

#[test]
fn a_missing_member_becomes_valid_after_editing_an_imported_declaration() {
    let mut db = TestDb::new();
    let (other, _) = db.add_java("package p; public interface B { void f(long a, long b); }");
    let source = "import p.B; /** {@link B#f(int)} */ interface A {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference]);
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "B#f(int)");
    db.set_file_text(other, "package p; public interface B { void f(int a); }");
    assert!(check(&db, file, DocReferenceCheck).is_empty());
}

#[test]
fn markdown_links_share_the_reference_rules_and_definitions_are_exempt() {
    let source = "/// [A] [int] [site]\n///\n/// [site]: https://example.com\ninterface A {}";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "int");
}

#[test]
fn anonymous_class_documentation_links_resolve_only_members_and_inherited_members() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object { public int hashCode(){return 0;} }");
    let source = "class C { Object field=new Object() { void take(int x) {} void m(){int local=0;} /** {@link #take(int)} {@link #take(long)} {@link #local} {@link #hashCode()} {@link #field2} */ int field2; class Nested { void onlyNested() {} /** {@link #onlyNested()} {@link #take(int)} {@link #absentNested} */ int innerField; } }; }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference]);
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|diagnostic| diagnostic.range.start());
    assert_eq!(kinds(&found), [K::UnresolvedDocReference; 3]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["#take(long)", "#local", "#absentNested"]
    );
}

#[test]
fn type_variable_documentation_links_follow_each_bound_without_hiding_missing_members() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("interface First { void first(); } interface Second { void second(); }");
    let source = "class C { /** {@link T#first()} {@link T#second()} {@link T#absent()} */ <T extends U,U extends Object & First & Second> void m() {} }";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference]);
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "T#absent()");
}

#[test]
fn cyclic_type_variable_bounds_leave_member_reference_unknown() {
    let source =
        "interface A { /** {@link T#missing()} {@link T} */ <T extends U,U extends T> void m(); }";
    assert!(findings(source, DocReferenceCheck).is_empty());
}

#[test]
fn markdown_code_blocks_do_not_define_reference_labels() {
    let source = "/// ```\n/// [Fenced]: https://example.com\n/// ```\n///\n/// [Fenced] [Real]\n///\n/// [Real]: https://example.com\ninterface A {}";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "Fenced");
}

#[test]
fn binary_documentation_references_resolve_members_constants_and_constructor_signatures() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let source = "import api.Base; /** {@link Base#take(int)} {@link Base#take(long)} {@link Base#Base(int)} {@link Base#Base(long)} {@value Base#GOOD} {@value Base#BAD} */ class C {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference, K::DocValueTagInvalid]);
    let base = class_file_bytes(&ClassFileSpec {
        internal_name: "api/Base",
        methods: &[
            ClassMemberSpec {
                name: "<init>",
                descriptor: "(I)V",
                access_flags: 1,
                ..Default::default()
            },
            ClassMemberSpec {
                name: "take",
                descriptor: "(I)V",
                access_flags: 1,
                ..Default::default()
            },
        ],
        fields: &[
            ClassMemberSpec {
                name: "GOOD",
                descriptor: "I",
                access_flags: 0x0019,
                constant_int: Some(42),
                ..Default::default()
            },
            ClassMemberSpec {
                name: "BAD",
                descriptor: "I",
                access_flags: 9,
                ..Default::default()
            },
        ],
        ..Default::default()
    });
    install_class_archive(&mut db, "base", &[("api/Base.class", &base)]);
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found),
        [
            K::UnresolvedDocReference,
            K::UnresolvedDocReference,
            K::DocValueTagInvalid
        ]
    );
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["Base#take(long)", "Base#Base(long)", "{"]
    );
}

#[test]
fn doc_reference_to_a_method_overload_checks_array_parameter_dimensions() {
    let source = "/** {@link #take(int[])} {@link #take(int[][])} {@link #take(int)} */ class A { void take(int[] items) {} }";
    let mut found = findings(source, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::UnresolvedDocReference; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["#take(int[][])", "#take(int)"]
    );
}

#[test]
fn doc_reference_distinguishes_method_and_constructor_names_with_the_same_parameters() {
    let source = "/** {@link #A(int)} {@link #A(long)} {@link #make(long)} {@link #make(int)} {@link #make(double)} */ class A { A(int value) {} void make(long value) {} }";
    let mut found = findings(source, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::UnresolvedDocReference; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["#A(long)", "#make(double)"]
    );
}

#[test]
fn see_tags_distinguish_plain_links_quoted_text_and_reference_names() {
    let source = "/** Type.\n * @see A\n * @see int\n * @see \"plain text\"\n * @see <a href=\"https://example.com\">Site</a>\n * @see Missing\n */ interface A {}";
    let mut found = findings(source, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::UnresolvedDocReference; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["int", "Missing"]
    );
}

#[test]
fn imported_member_types_and_package_links_resolve_in_the_documented_file_scope() {
    let source = "import static p.Outer.Inner; /** {@link p} {@link Inner} {@link Inner#present()} {@link Inner#missing()} */ class A {}";
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java(
        "package p; public class Outer { public static class Inner { public void present() {} } }",
    );
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference]);
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "Inner#missing()");
}

#[test]
fn doc_reference_varargs_and_array_signatures_denote_the_same_method() {
    let source = "/** {@link #take(int...)} {@link #take(int[])} {@link #take(int)} {@link #A(int...)} {@link #A(int[])} */ class A { A(int... values) {} void take(int... values) {} }";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "#take(int)");
}

#[test]
fn doc_reference_edit_between_scalar_and_array_overloads_revalidates_links() {
    let mut db = TestDb::new();
    let (target, _) = db.add_java(
        "package p; public class Target { public Target(int n) {} public void take(int[] ns) {} }",
    );
    let source =
        "import p.Target; /** {@link Target#Target(int)} {@link Target#take(int[])} */ class A {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference]);
    assert!(check(&db, file, DocReferenceCheck).is_empty());
    db.set_file_text(
        target,
        "package p; public class Target { public Target(int[] ns) {} public void take(int n) {} }",
    );
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::UnresolvedDocReference; 2]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["Target#Target(int)", "Target#take(int[])"]
    );
}

#[test]
fn serial_field_references_accept_primitive_and_resolved_class_types() {
    let source = "class C { /** @serialField n int Number.\n * @serialField item C Class.\n * @serialField missing Unknown Missing.\n */ int[] fields; }";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "Unknown");
}

#[test]
fn explicit_inherit_doc_references_follow_the_named_supertype() {
    let source = "interface Parent { void f(); } class C implements Parent { /** {@inheritDoc Parent} {@inheritDoc Missing} */ public void f() {} }";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "Missing");
}

#[test]
fn nested_member_links_distinguish_qualified_parameter_types_and_overloads() {
    let source = "class Outer { static class Item {} static class Inner { void take(Item item) {} void take(int n) {} } } /** {@link Outer.Inner#take(Outer.Item)} {@link Outer.Inner#take(int)} {@link Outer.Inner#take(long)} */ class C {}";
    let found = findings(source, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "Outer.Inner#take(long)");
}

#[test]
fn enum_documentation_links_resolve_implicit_and_shadowed_string_overloads() {
    let source = "/** {@link #valueOf(java.lang.String)} {@link #valueOf(E.String)} {@link #values()} {@link #valueOf(long)} */ enum E { ONE; static class String {} static E valueOf(String x){return ONE;} }";
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public abstract class Enum<E> {}");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference]);
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "#valueOf(long)");
}

#[test]
fn enum_links_distinguish_absolute_platform_type_from_shadowed_qualified_parameter() {
    let source = "enum E { ONE; static class java { static class lang { static class String {} } } static E valueOf(java.lang.String x){return ONE;} } /** {@link E#valueOf(java.lang.String)} {@link E#valueOf(E.java.lang.String)} {@link E#valueOf(long)} */ class C {}";
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    db.add_java("package java.lang; public class String {}");
    db.add_java("package java.lang; public abstract class Enum<E> {}");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference]);
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "E#valueOf(long)");
}

#[test]
fn doc_reference_inherited_method_link_revalidates_when_superclass_signature_changes() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object {}");
    let (base, _) = db.add_java("class Base { void f(int n) {} }");
    let source = "/** {@link #f(int)} */ class C extends Base {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference]);
    assert!(check(&db, file, DocReferenceCheck).is_empty());
    db.set_file_text(base, "class Base { void f(boolean n) {} }");
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "#f(int)");
}

#[test]
fn documentation_reference_revalidates_when_a_nested_type_is_renamed() {
    let source = "/** {@link p.Outer.Inner} */ class C {}";
    let mut db = TestDb::new();
    let (outer, _) = db.add_java("package p; public class Outer { public static class Inner {} }");
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference]);
    assert!(check(&db, file, DocReferenceCheck).is_empty());
    db.set_file_text(
        outer,
        "package p; public class Outer { public static class Other {} }",
    );
    let found = check(&db, file, DocReferenceCheck);
    assert_eq!(kinds(&found), [K::UnresolvedDocReference]);
    assert_eq!(at(source, &found[0]), "p.Outer.Inner");
    db.set_file_text(
        outer,
        "package p; public class Outer { public static class Inner {} }",
    );
    assert!(check(&db, file, DocReferenceCheck).is_empty());
}

#[test]
fn documentation_binary_method_link_revalidates_when_parameter_descriptor_changes() {
    let source = "/** {@link p.API#call(int[])} {@link p.API#call(int...)} */ class C {}";
    let (mut db, file) = fixture(source);
    db.add_java("package java.lang; public class Object {}");
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference]);
    for (descriptor, expected) in [
        ("([I)V", vec![]),
        ("(I)V", vec![K::UnresolvedDocReference; 2]),
        ("([I)V", vec![]),
    ] {
        let bytes = class_file_bytes(&ClassFileSpec {
            internal_name: "p/API",
            methods: &[ClassMemberSpec {
                name: "call",
                descriptor,
                access_flags: 0x0001,
                ..Default::default()
            }],
            ..Default::default()
        });
        install_class_archive(&mut db, "doc-method-edit", &[("p/API.class", &bytes)]);
        let mut found = check(&db, file, DocReferenceCheck);
        found.sort_by_key(|d| d.range.start());
        assert_eq!(kinds(&found), expected, "{descriptor}: {found:?}");
        if !found.is_empty() {
            assert_eq!(
                found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
                ["p.API#call(int[])", "p.API#call(int...)"]
            );
        }
    }
}

#[test]
fn linkplain_default_constructors_interface_object_members_and_parameter_widening_follow_doclint() {
    let mut db = TestDb::new();
    db.add_java("package java.lang; public class Object { public int hashCode() { return 0; } }");
    db.add_java("class Super {} class Sub extends Super {}");
    let source = "/**\n * {@linkplain Plain#Plain()}\n * {@linkplain Plain#Plain(int)}\n * {@linkplain Plain#hashCode()}\n * {@linkplain Contract#hashCode()}\n * {@linkplain Plain#acceptObject(Sub)}\n * {@linkplain Plain#acceptGeneric(Object)}\n */\nclass Plain<T extends Sub> {\n    void acceptObject(Super s) {}\n    void acceptGeneric(T item) {}\n}\ninterface Contract {}";
    let (file, _) = db.add_java(source);
    db.seal_workspace();
    enable(&mut db, &[K::UnresolvedDocReference]);
    let mut found = check(&db, file, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::UnresolvedDocReference; 3]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        [
            "Plain#Plain(int)",
            "Contract#hashCode()",
            "Plain#acceptGeneric(Object)",
        ]
    );
}

#[test]
fn markdown_reference_variants_ignore_inline_urls_code_spans_escaped_brackets_and_indented_blocks()
{
    let source = "/// [Valid] [Valid][] [custom label][Valid] [#step(int\\[\\])]\n\
                  /// [inline url](https://example.com) `[InCodeSpan]` \\[Escaped]\n\
                  ///\n\
                  ///     [IndentedDef]: https://example.com\n\
                  ///\n\
                  /// Paragraph text before\n\
                  /// [MidParagraph]: https://example.com\n\
                  ///\n\
                  /// > [QuotedDef]: https://example.com\n\
                  ///\n\
                  /// [QuotedDef] [IndentedDef] [BrokenTarget][MissingTarget]\n\
                  interface Valid { void step(int[] values); }";
    let mut found = findings(source, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(kinds(&found), [K::UnresolvedDocReference; 3]);
    assert_eq!(
        found.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        ["MidParagraph", "IndentedDef", "MissingTarget"]
    );
}

#[test]
fn module_prefixed_references_check_visibility_and_compiler_version_simple_name_scope() {
    use std::collections::BTreeMap;

    let mut db = TestDb::new();
    let (_, m_mod) = db.add_file_at(
        "m/module-info.java",
        "module mod.api { exports api; }",
        Language::Java,
    );
    let (_, m_exp) = db.add_file_at(
        "m/api/Exported.java",
        "package api; public class Exported { public void open() {} }",
        Language::Java,
    );
    let (_, o_mod) = db.add_file_at(
        "other/module-info.java",
        "module mod.other { exports foreign; }",
        Language::Java,
    );
    let (_, o_alien) = db.add_file_at(
        "other/foreign/Alien.java",
        "package foreign; public class Alien {}",
        Language::Java,
    );
    let (_, c_mod) = db.add_file_at(
        "client/module-info.java",
        "module mod.client { requires mod.api; requires mod.other; }",
        Language::Java,
    );
    let source = "package app; import api.Exported;\n\
                  /**\n * {@link mod.api/}\n * {@link mod.api/api}\n * {@link mod.api/api.Exported#open()}\n * {@link mod.api/Exported}\n * {@link mod.other/Exported}\n * {@link mod.api/unknown.Missing}\n * {@link absent.mod/api.Exported}\n */\n\
                  public class Client {}";
    let (client, c_id) = db.add_file_at("client/app/Client.java", source, Language::Java);
    db.seal_workspace();
    let assignments = vlie_salsa::ModuleAssignments::new(
        db.db(),
        BTreeMap::from([
            (m_mod, ":api".into()),
            (m_exp, ":api".into()),
            (o_mod, ":other".into()),
            (o_alien, ":other".into()),
            (c_mod, ":client".into()),
            (c_id, ":client".into()),
        ]),
        BTreeMap::from([
            (":api".into(), Vec::new()),
            (":other".into(), Vec::new()),
            (":client".into(), vec![":api".into(), ":other".into()]),
        ]),
    );
    db.db_mut().set_module_assignments(assignments);
    enable(&mut db, DocReferenceCheck.codes());

    // Under default javac 27, `mod.api/Exported` resolves in comment scope when `mod.api` holds `Exported`.
    let mut found_27 = check(&db, client, DocReferenceCheck);
    found_27.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found_27),
        [
            K::UnresolvedDocReference,
            K::UnresolvedDocReference,
            K::DocRefInMissingModule,
        ]
    );
    assert_eq!(
        found_27.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        [
            "mod.other/Exported",
            "mod.api/unknown.Missing",
            "absent.mod/api.Exported",
        ]
    );

    // Under javac 26, simple imported names after `module/` do not resolve.
    let v26 = vlie_core::TargetVersions {
        java: vlie_core::JavaVersion(25),
        java_compiler: vlie_core::JavaVersion(26),
        ..Default::default()
    };
    let versions = vlie_salsa::LanguageVersions::new(db.db(), Default::default(), v26);
    db.db_mut().set_language_versions(versions);
    let mut found_26 = check(&db, client, DocReferenceCheck);
    found_26.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found_26),
        [
            K::UnresolvedDocReference,
            K::UnresolvedDocReference,
            K::UnresolvedDocReference,
            K::DocRefInMissingModule,
        ]
    );
    assert_eq!(
        found_26.iter().map(|d| at(source, d)).collect::<Vec<_>>(),
        [
            "mod.api/Exported",
            "mod.other/Exported",
            "mod.api/unknown.Missing",
            "absent.mod/api.Exported",
        ]
    );
}

#[test]
fn inline_links_inside_html_attributes_and_serial_field_missing_modules_are_checked() {
    let source = "class HtmlCarrier {\n\
                  /** <a title=\"{@link HtmlCarrier} and {@link MissingInAttr}\">docs</a>\n\
                   * @serialField ext absent.mod/p.Data Externalized.\n\
                   */\n\
                  int[] serialPersistentFields;\n\
                  }";
    let mut found = findings(source, DocReferenceCheck);
    found.sort_by_key(|d| d.range.start());
    assert_eq!(
        kinds(&found),
        [K::UnresolvedDocReference, K::DocRefInMissingModule]
    );
    assert_eq!(at(source, &found[0]), "MissingInAttr");
    assert_eq!(found[1].args[0], "absent.mod");
}
