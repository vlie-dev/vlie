// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use vlie_analysis_types_java::auxiliary::AuxiliaryClassUseCheck;
use vlie_diagnostics::DiagnosticKind::AuxiliaryClassUse;
use vlie_salsa::Language;

use crate::{assert_kinds, check_file, database, selected_text};

#[test]
fn auxiliary_class_use_reports_its_declaration_file() {
    let mut db = database();
    db.add_file_at(
        "p/Owner.java",
        "package p; class Owner {} class Helper {}",
        Language::Java,
    );
    let source = "package p; class Use { Helper helper; Owner owner; }";
    let (file, _) = db.add_file_at("p/Use.java", source, Language::Java);
    let found = check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]);
    assert_kinds(&found, &[AuxiliaryClassUse], source);
    assert_eq!(selected_text(source, &found[0]), "Helper");
    assert_eq!(found[0].args[0], "Helper");
    assert_eq!(found[0].args[1], "Owner.java");
}

#[test]
fn auxiliary_classes_are_not_warned_within_their_file_or_when_shadowed() {
    let mut db = database();
    let source = "package p; class Owner { Helper h; } class Helper {}";
    let (file, _) = db.add_file_at("p/Owner.java", source, Language::Java);
    let found = check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]);
    assert_kinds(&found, &[], source);
    let source = "package p; class Use<Helper> { Helper h; Missing other; }";
    let (file, _) = db.add_file_at("p/Use.java", source, Language::Java);
    let found = check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]);
    assert_kinds(&found, &[], source);
}

#[test]
fn auxiliary_lint_follows_the_enablement_gate() {
    let mut db = database();
    db.add_file_at(
        "p/Owner.java",
        "package p; class Owner {} class Helper {}",
        Language::Java,
    );
    let source = "package p; class Use { Helper h; }";
    let (file, _) = db.add_file_at("p/Use.java", source, Language::Java);
    assert_kinds(
        &check_file(&mut db, file, AuxiliaryClassUseCheck, &[]),
        &[],
        source,
    );
    assert_kinds(
        &check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]),
        &[AuxiliaryClassUse],
        source,
    );
}

#[test]
fn first_header_is_conservative_but_later_header_after_use_warns() {
    let mut db = database();
    db.add_file_at(
        "p/Owner.java",
        "package p; class Owner {} class Helper {}",
        Language::Java,
    );
    let source = "package p; class First extends Helper {} class Later extends Helper {}";
    let (file, _) = db.add_file_at("p/Use.java", source, Language::Java);
    let found = check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]);
    assert_kinds(&found, &[AuxiliaryClassUse], source);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.rfind("Helper").unwrap()
    );
}

#[test]
fn earlier_class_pulled_into_same_round_does_not_make_a_header_warning_certain() {
    let mut db = database();
    db.add_file_at(
        "p/Owner.java",
        "package p; class Owner {} class Helper {}",
        Language::Java,
    );
    let source =
        "package p; class First extends Later { Helper used; } class Later extends Helper {}";
    let (file, _) = db.add_file_at("p/Use.java", source, Language::Java);
    let found = check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]);
    assert_kinds(&found, &[AuxiliaryClassUse], source);
    assert_eq!(
        usize::from(found[0].range.start()),
        source.find("Helper used").unwrap()
    );
}

#[test]
fn auxiliary_qualifier_reports_the_auxiliary_segment_and_not_its_member() {
    let mut db = database();
    db.add_file_at(
        "p/Owner.java",
        "package p; class Owner {} class Helper { static class Member {} }",
        Language::Java,
    );
    let source = "package p; class Use { p.Helper.Member qualified; Helper.Member unqualified; }";
    let (file, _) = db.add_file_at("p/Use.java", source, Language::Java);
    let found = check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]);
    assert_kinds(&found, &[AuxiliaryClassUse, AuxiliaryClassUse], source);
    assert_eq!(selected_text(source, &found[0]), ".Helper");
    assert_eq!(selected_text(source, &found[1]), "Helper");
    assert!(found.iter().all(|finding| finding.args[0] == "Helper"));
}

#[test]
fn same_compilation_import_stays_silent_and_other_compilation_import_warns() {
    use std::collections::BTreeMap;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations};

    let mut db = database();
    let (owner, owner_id) = db.add_file_at(
        "p/Owner.java",
        "package p; class Owner {} class Helper { static class Member {} }",
        Language::Java,
    );
    let source = "package p; import p.Helper.Member; class Use { Member m; }";
    let (file, file_id) = db.add_file_at("p/Use.java", source, Language::Java);
    assert!(check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]).is_empty());
    let library = CompilationId {
        module: ":lib".into(),
        name: "main".into(),
    };
    let app = CompilationId {
        module: ":app".into(),
        name: "main".into(),
    };
    let compilations = FileCompilations::new(
        db.db(),
        BTreeMap::from([(owner_id, library.clone()), (file_id, app.clone())]),
        BTreeMap::from([
            (library.clone(), Compilation::default()),
            (
                app,
                Compilation {
                    depends_on: vec![library],
                    ..Default::default()
                },
            ),
        ]),
    );
    db.db_mut().set_file_compilations(compilations);
    let found = check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]);
    assert_kinds(&found, &[AuxiliaryClassUse], source);
    assert_eq!(selected_text(source, &found[0]), ".Helper");
    assert_eq!(found[0].args[1], "Owner.java");
    db.set_file_text(owner, "package p; class Owner { static class Member {} }");
    assert!(check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]).is_empty());
}

#[test]
fn auxiliary_annotation_reports_the_annotation_name_and_declaring_file() {
    let mut db = database();
    db.add_file_at(
        "p/Owner.java",
        "package p; class Owner {} @interface Mark {}",
        Language::Java,
    );
    let source = "package p; class Use { @p.Mark int field; }";
    let (file, _) = db.add_file_at("p/Use.java", source, Language::Java);
    let found = check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]);
    assert_kinds(&found, &[AuxiliaryClassUse], source);
    assert_eq!(selected_text(source, &found[0]), ".Mark");
    assert_eq!(found[0].args[0], "Mark");
}

#[test]
fn auxiliary_class_use_revalidates_when_the_class_gets_its_own_source_file() {
    let mut db = database();
    let (owner, _) = db.add_file_at(
        "p/Owner.java",
        "package p; class Owner {} class Helper {}",
        Language::Java,
    );
    let source = "package p; class Use { Helper h; }";
    let (file, _) = db.add_file_at("p/Use.java", source, Language::Java);
    let initial = check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]);
    assert_kinds(&initial, &[AuxiliaryClassUse], source);
    assert_eq!(selected_text(source, &initial[0]), "Helper");
    db.set_file_text(owner, "package p; class Owner {}");
    db.add_file_at(
        "p/Helper.java",
        "package p; class Helper {}",
        Language::Java,
    );
    assert!(check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]).is_empty());
}

#[test]
fn package_annotation_reports_auxiliary_type_while_package_name_stays_silent() {
    let mut db = database();
    db.add_file_at(
        "p/Owner.java",
        "package p; public class Owner {} public @interface Mark {}",
        Language::Java,
    );
    let pkg_source = "@p.Mark package q;";
    let (pkg_file, _) = db.add_file_at("q/package-info.java", pkg_source, Language::Java);
    let found = check_file(
        &mut db,
        pkg_file,
        AuxiliaryClassUseCheck,
        &[AuxiliaryClassUse],
    );
    assert_kinds(&found, &[AuxiliaryClassUse], pkg_source);
    assert_eq!(selected_text(pkg_source, &found[0]), ".Mark");
    assert_eq!(found[0].args[0], "Mark");
    assert_eq!(found[0].args[1], "Owner.java");

    db.add_file_at(
        "Owner.java",
        "class Owner {} class Helper {}",
        Language::Java,
    );
    let named_like_aux = "package Helper; class Clean {}";
    let (clean_file, _) = db.add_file_at("Helper/Clean.java", named_like_aux, Language::Java);
    assert!(
        check_file(
            &mut db,
            clean_file,
            AuxiliaryClassUseCheck,
            &[AuxiliaryClassUse]
        )
        .is_empty()
    );
}

#[test]
fn unread_permits_clause_neither_reports_nor_certifies_later_headers() {
    use vlie_core::{JavaVersion, TargetVersions};
    use vlie_salsa::LanguageVersions;

    let mut db = database();
    db.add_file_at(
        "p/Owner.java",
        "package p; class Owner {} class Helper extends First {}",
        Language::Java,
    );
    let source = "package p; sealed class First permits Helper {} class Later extends Helper {}";
    let (file, _) = db.add_file_at("p/Use.java", source, Language::Java);

    for (release, compiler, expected_count) in [(14, 14, 0), (17, 25, 2)] {
        let versions = LanguageVersions::new(
            db.db(),
            Default::default(),
            TargetVersions {
                java: JavaVersion(release),
                java_compiler: JavaVersion(compiler),
                ..Default::default()
            },
        );
        db.db_mut().set_language_versions(versions);
        let found = check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]);
        assert_kinds(&found, &vec![AuxiliaryClassUse; expected_count], source);
    }
}

#[test]
fn qualified_earlier_signatures_and_annotations_govern_header_round_certainty() {
    let mut db = database();
    db.add_file_at(
        "p/Owner.java",
        "package p; class Owner {} class Helper { static class Member {} @interface Mark {} }",
        Language::Java,
    );

    let pulled = "package p; class First extends Later.Inner { Helper used; } class Later extends Helper { static class Inner {} }";
    let (pulled_file, _) = db.add_file_at("p/Pulled.java", pulled, Language::Java);
    let found = check_file(
        &mut db,
        pulled_file,
        AuxiliaryClassUseCheck,
        &[AuxiliaryClassUse],
    );
    assert_kinds(&found, &[AuxiliaryClassUse], pulled);
    assert_eq!(
        usize::from(found[0].range.start()),
        pulled.find("Helper used").unwrap()
    );

    let certified_by_member =
        "package p; class First { Helper.Member member; } class Later extends Helper {}";
    let (member_file, _) = db.add_file_at(
        "p/MemberCertified.java",
        certified_by_member,
        Language::Java,
    );
    let found = check_file(
        &mut db,
        member_file,
        AuxiliaryClassUseCheck,
        &[AuxiliaryClassUse],
    );
    assert_kinds(
        &found,
        &[AuxiliaryClassUse, AuxiliaryClassUse],
        certified_by_member,
    );
    assert_eq!(
        usize::from(found[1].range.start()),
        certified_by_member.rfind("Helper").unwrap()
    );

    let certified_by_anno =
        "package p; class First { @Helper.Mark int field; } class Later extends Helper {}";
    let (anno_file, _) = db.add_file_at("p/AnnoCertified.java", certified_by_anno, Language::Java);
    let found = check_file(
        &mut db,
        anno_file,
        AuxiliaryClassUseCheck,
        &[AuxiliaryClassUse],
    );
    assert_kinds(
        &found,
        &[AuxiliaryClassUse, AuxiliaryClassUse],
        certified_by_anno,
    );

    let header_anno_certifies_next =
        "package p; @Helper.Mark class First {} class Later extends Helper {}";
    let (header_anno_file, _) = db.add_file_at(
        "p/HeaderAnnoCertified.java",
        header_anno_certifies_next,
        Language::Java,
    );
    let found = check_file(
        &mut db,
        header_anno_file,
        AuxiliaryClassUseCheck,
        &[AuxiliaryClassUse],
    );
    assert_kinds(&found, &[AuxiliaryClassUse], header_anno_certifies_next);
    assert_eq!(
        usize::from(found[0].range.start()),
        header_anno_certifies_next.rfind("Helper").unwrap()
    );

    let body_only =
        "package p; class First { void body() { Helper local; } } class Later extends Helper {}";
    let (body_file, _) = db.add_file_at("p/BodyOnly.java", body_only, Language::Java);
    let found = check_file(
        &mut db,
        body_file,
        AuxiliaryClassUseCheck,
        &[AuxiliaryClassUse],
    );
    assert_kinds(&found, &[AuxiliaryClassUse], body_only);
    assert_eq!(
        usize::from(found[0].range.start()),
        body_only.find("Helper local").unwrap()
    );
}

#[test]
fn local_class_headers_and_generic_type_arguments_always_report_auxiliary_classes() {
    let mut db = database();
    db.add_file_at(
        "p/Owner.java",
        "package p; class Owner<T> {} class Helper {} @interface Mark {}",
        Language::Java,
    );
    let source = "package p; class First<T extends Helper> extends Owner<Helper> { void m() { @Mark class Local extends Helper {} } }";
    let (file, _) = db.add_file_at("p/Use.java", source, Language::Java);
    let found = check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]);
    assert_kinds(&found, &[AuxiliaryClassUse; 4], source);
    let names: Vec<_> = found.iter().map(|d| d.args[0].as_str()).collect();
    assert_eq!(names, ["Helper", "Helper", "Mark", "Helper"]);
}

#[test]
fn build_module_assignments_and_partial_compilations_govern_cross_unit_headers_and_imports() {
    use std::collections::BTreeMap;
    use vlie_salsa::{Compilation, CompilationId, FileCompilations, ModuleAssignments};

    let mut db = database();
    let (_, owner_id) = db.add_file_at(
        "p/Owner.java",
        "package p; public class Owner {} class Helper { static int CONST = 1; static class Member {} }",
        Language::Java,
    );
    let source =
        "package p; import p.Helper.*; import static p.Helper.CONST; class First extends Helper {}";
    let (file, file_id) = db.add_file_at("p/Use.java", source, Language::Java);

    let same_modules = ModuleAssignments::new(
        db.db(),
        BTreeMap::from([(owner_id, ":shared".into()), (file_id, ":shared".into())]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(same_modules);
    assert!(check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]).is_empty());

    let split_modules = ModuleAssignments::new(
        db.db(),
        BTreeMap::from([(owner_id, ":lib".into()), (file_id, ":app".into())]),
        BTreeMap::new(),
    );
    db.db_mut().set_module_assignments(split_modules);
    let found = check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]);
    assert_kinds(&found, &[AuxiliaryClassUse; 3], source);

    // Partial FileCompilations (only one file mapped) falls back to ModuleAssignments.
    let lib_comp = CompilationId {
        module: ":lib".into(),
        name: "main".into(),
    };
    let partial = FileCompilations::new(
        db.db(),
        BTreeMap::from([(owner_id, lib_comp.clone())]),
        BTreeMap::from([(lib_comp, Compilation::default())]),
    );
    db.db_mut().set_file_compilations(partial);
    let fallback = check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]);
    assert_kinds(&fallback, &[AuxiliaryClassUse; 3], source);
}

#[test]
fn javac_auxiliaryclass_lint_flag_and_disabled_visitor_guard_control_execution() {
    use std::sync::Arc;
    use vlie_analysis_semantic_context::semantic::SemanticCheck;
    use vlie_salsa::{CompilerOptions, JavacOptions};

    assert_eq!(AuxiliaryClassUseCheck.name(), "AuxiliaryClassUseCheck");
    assert_eq!(AuxiliaryClassUseCheck.codes(), &[AuxiliaryClassUse]);

    let mut db = database();
    db.add_file_at(
        "p/Owner.java",
        "package p; class Owner {} class Helper {}",
        Language::Java,
    );
    let source = "package p; class Use { Helper h; }";
    let (file, _) = db.add_file_at("p/Use.java", source, Language::Java);
    crate::check_disabled_visitor(&mut db, file, &AuxiliaryClassUseCheck);

    for (flag, expected) in [
        ("-Xlint:auxiliaryclass", &[AuxiliaryClassUse][..]),
        ("-Xlint:-auxiliaryclass", &[]),
    ] {
        let options = CompilerOptions::new(
            db.db(),
            Default::default(),
            Default::default(),
            Arc::new(JavacOptions::parse(&[flag.into()])),
            Default::default(),
            Arc::default(),
        );
        db.db_mut().set_compiler_options(options);
        assert_kinds(
            &check_file(&mut db, file, AuxiliaryClassUseCheck, &[]),
            expected,
            source,
        );
    }
}

#[test]
fn malformed_syntax_recovery_skips_error_nodes_without_panicking() {
    let mut db = database();
    db.add_file_at(
        "p/Owner.java",
        "package p; class Owner {} class Helper {}",
        Language::Java,
    );
    let source = "package p; import p.; class Use { void m() { a < Helper > [0]; } }";
    let (file, _) = db.add_file_at("p/Use.java", source, Language::Java);
    assert!(check_file(&mut db, file, AuxiliaryClassUseCheck, &[AuxiliaryClassUse]).is_empty());
}
